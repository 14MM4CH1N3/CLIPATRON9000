use super::*;

impl ClipatronApp {
    pub(in crate::app) fn render_viewport(&mut self, ctx: &egui::Context) {
        let is_kden = theme::is_kdenlive_ui();
        egui::CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(theme::bg_void())
                    .inner_margin(if is_kden {
                        Margin {
                            left: 2,
                            right: 2,
                            top: 3,
                            bottom: 2,
                        }
                    } else {
                        Margin {
                            left: 14,
                            right: 10,
                            top: 0,
                            bottom: 0,
                        }
                    }),
            )
            .show(ctx, |ui| {
                let outer_rect = if is_kden {
                    let badge = self.player.media_info().map(|i| i.summary());
                    theme::kdenlive_dock_header(ui, "Project Monitor", badge.as_deref());
                    ui.add_space(2.0);
                    let transport_h = 34.0;
                    let mon_h = (ui.available_height() - transport_h - 4.0).max(120.0);
                    let (r, _) = ui.allocate_exact_size(
                        Vec2::new(ui.available_width(), mon_h),
                        Sense::hover(),
                    );
                    r
                } else {
                    ui.available_rect_before_wrap()
                };
                let painter = ui.painter();
                painter.rect(
                    outer_rect,
                    CornerRadius::ZERO,
                    theme::bg_monitor(),
                    Stroke::new(1.0_f32, theme::border_deck()),
                    egui::StrokeKind::Inside,
                );

                if !is_kden {
                    theme::paint_hud_brackets(&painter, outer_rect, 28.0, theme::cyan());
                }

                let inner_rect = outer_rect.shrink(if is_kden { 4.0 } else { 8.0 });

                let player_tex_info = self
                    .player
                    .texture()
                    .map(|t| (t.id(), t.size_vec2()));
                if let Some((raw_tex_id, tex_size)) = player_tex_info {
                    let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));

                    // Compute content host rect (full inner_rect, or the inner window of the Demotivational poster!)
                    let (content_host_rect, poster_bg): (egui::Rect, Option<(egui::TextureId, egui::Rect)>) =
                        if let (Some(p_tex), Some((pw, ph, vx, vy, vw, vh))) = (
                            self.caption_poster_texture.as_ref(),
                            self.caption_poster_layout,
                        ) {
                            let pw_f = (pw.max(2)) as f32;
                            let ph_f = (ph.max(2)) as f32;
                            let scale = (inner_rect.width() / pw_f).min(inner_rect.height() / ph_f);
                            let poster_rect = egui::Rect::from_center_size(
                                inner_rect.center(),
                                Vec2::new(pw_f * scale, ph_f * scale),
                            );
                            let host = egui::Rect::from_min_size(
                                egui::pos2(
                                    poster_rect.left() + vx as f32 * scale,
                                    poster_rect.top() + vy as f32 * scale,
                                ),
                                Vec2::new(vw as f32 * scale, vh as f32 * scale),
                            );
                            (host, Some((p_tex.id(), poster_rect)))
                        } else {
                            (inner_rect, None)
                        };

                    // 0. Paint optional Demotivational poster matte/border/text behind the inner video
                    if let Some((p_id, p_rect)) = poster_bg {
                        painter.image(p_id, p_rect, uv, Color32::WHITE);
                    }

                    // Compute vid_rect (and optional simultaneous caption banner rect: Above / Below / Left / Right)
                    let (vid_rect, above_banner): (egui::Rect, Option<(egui::TextureId, egui::Rect)>) =
                        if let Some(cap_tex) = self.caption_banner_texture.as_ref() {
                            let cap_size = cap_tex.size_vec2();
                            let pos = self.caption.banner_position;
                            match pos {
                                crate::caption::BannerPosition::Above
                                | crate::caption::BannerPosition::Below => {
                                    let total_w = tex_size.x.max(1.0);
                                    let total_h = tex_size.y + cap_size.y;
                                    let scale = (content_host_rect.width() / total_w)
                                        .min(content_host_rect.height() / total_h);
                                    let disp_w = total_w * scale;
                                    let disp_cap_h = cap_size.y * scale;
                                    let disp_vid_h = tex_size.y * scale;
                                    let combined = egui::Rect::from_center_size(
                                        content_host_rect.center(),
                                        Vec2::new(disp_w, disp_cap_h + disp_vid_h),
                                    );
                                    if pos == crate::caption::BannerPosition::Above {
                                        let cap_rect = egui::Rect::from_min_size(
                                            combined.min,
                                            Vec2::new(disp_w, disp_cap_h),
                                        );
                                        let v_rect = egui::Rect::from_min_size(
                                            egui::pos2(combined.min.x, combined.min.y + disp_cap_h),
                                            Vec2::new(disp_w, disp_vid_h),
                                        );
                                        (v_rect, Some((cap_tex.id(), cap_rect)))
                                    } else {
                                        let v_rect = egui::Rect::from_min_size(
                                            combined.min,
                                            Vec2::new(disp_w, disp_vid_h),
                                        );
                                        let cap_rect = egui::Rect::from_min_size(
                                            egui::pos2(combined.min.x, combined.min.y + disp_vid_h),
                                            Vec2::new(disp_w, disp_cap_h),
                                        );
                                        (v_rect, Some((cap_tex.id(), cap_rect)))
                                    }
                                }
                                crate::caption::BannerPosition::Left
                                | crate::caption::BannerPosition::Right => {
                                    let total_w = tex_size.x + cap_size.x;
                                    let total_h = tex_size.y.max(1.0);
                                    let scale = (content_host_rect.width() / total_w)
                                        .min(content_host_rect.height() / total_h);
                                    let disp_cap_w = cap_size.x * scale;
                                    let disp_vid_w = tex_size.x * scale;
                                    let disp_h = total_h * scale;
                                    let combined = egui::Rect::from_center_size(
                                        content_host_rect.center(),
                                        Vec2::new(disp_cap_w + disp_vid_w, disp_h),
                                    );
                                    if pos == crate::caption::BannerPosition::Left {
                                        let cap_rect = egui::Rect::from_min_size(
                                            combined.min,
                                            Vec2::new(disp_cap_w, disp_h),
                                        );
                                        let v_rect = egui::Rect::from_min_size(
                                            egui::pos2(combined.min.x + disp_cap_w, combined.min.y),
                                            Vec2::new(disp_vid_w, disp_h),
                                        );
                                        (v_rect, Some((cap_tex.id(), cap_rect)))
                                    } else {
                                        let v_rect = egui::Rect::from_min_size(
                                            combined.min,
                                            Vec2::new(disp_vid_w, disp_h),
                                        );
                                        let cap_rect = egui::Rect::from_min_size(
                                            egui::pos2(combined.min.x + disp_vid_w, combined.min.y),
                                            Vec2::new(disp_cap_w, disp_h),
                                        );
                                        (v_rect, Some((cap_tex.id(), cap_rect)))
                                    }
                                }
                            }
                        } else {
                            let scale = (content_host_rect.width() / tex_size.x)
                                .min(content_host_rect.height() / tex_size.y);
                            let display_size = tex_size * scale;
                            let v_rect = egui::Rect::from_center_size(
                                content_host_rect.center(),
                                display_size,
                            );
                            (v_rect, None)
                        };

                    // 1. Paint optional top caption banner
                    if let Some((cap_id, cap_rect)) = above_banner {
                        painter.image(cap_id, cap_rect, uv, Color32::WHITE);
                    }

                    // 2. Paint video frame with live Video Effects preview (Zoom / Shake / Flash / Fade / Vignette / Invert / Grayscale / Blur / RGB Split)
                    let viewport_time = if self.scrubbing {
                        self.scrub_value
                    } else {
                        self.player.position_secs()
                    };
                    let fx_eval = evaluate_effects_preview_with_beats(
                        &self.effects,
                        viewport_time,
                        self.phonk_beat_envelope.as_deref(),
                    );
                    let active_video_tex_id = if fx_eval.has_pixel_fx() {
                        if let Some((frame, frame_seq)) = self.player.displayed_frame() {
                            let mut hasher = std::collections::hash_map::DefaultHasher::new();
                            frame_seq.hash(&mut hasher);
                            fx_eval.pixel_fx_hash().hash(&mut hasher);
                            let key = hasher.finish();
                            if self.fx_preview_key != Some(key) || self.fx_preview_texture.is_none()
                            {
                                let filtered = apply_pixel_effects_preview(
                                    &frame.rgba,
                                    frame.width,
                                    frame.height,
                                    &fx_eval,
                                );
                                let cimg = ColorImage::from_rgba_unmultiplied(
                                    [frame.width, frame.height],
                                    &filtered,
                                );
                                match &mut self.fx_preview_texture {
                                    Some(tex) => tex.set(cimg, TextureOptions::LINEAR),
                                    None => {
                                        self.fx_preview_texture = Some(ctx.load_texture(
                                            "video_fx_preview_frame",
                                            cimg,
                                            TextureOptions::LINEAR,
                                        ));
                                    }
                                }
                                self.fx_preview_key = Some(key);
                            }
                            self.fx_preview_texture
                                .as_ref()
                                .map(|t| t.id())
                                .unwrap_or(raw_tex_id)
                        } else {
                            raw_tex_id
                        }
                    } else {
                        raw_tex_id
                    };
                    let picking_viewport_target = self.viewport_focus_pick_effect_id.is_some()
                        || self.viewport_zone_select_effect_id.is_some();
                    let vid_uv = if !picking_viewport_target
                        && (fx_eval.zoom_factor > 1.005
                            || fx_eval.shake_offset_norm.0.abs() > 1e-4
                            || fx_eval.shake_offset_norm.1.abs() > 1e-4)
                    {
                        let z = fx_eval.zoom_factor.clamp(1.0, 5.0);
                        let span = 1.0 / z;
                        let u0 = ((fx_eval.focus_x * (1.0 - span)) + fx_eval.shake_offset_norm.0)
                            .clamp(0.0, 1.0 - span);
                        let v0 = ((fx_eval.focus_y * (1.0 - span)) + fx_eval.shake_offset_norm.1)
                            .clamp(0.0, 1.0 - span);
                        egui::Rect::from_min_max(
                            egui::pos2(u0, v0),
                            egui::pos2(u0 + span, v0 + span),
                        )
                    } else {
                        uv
                    };
                    painter.image(active_video_tex_id, vid_rect, vid_uv, Color32::WHITE);

                    // Pre-composite color wash & soft feathered vignette (only when `main_clip_only == true`)
                    if !fx_eval.color_wash_post_composite {
                        if let Some((col, alpha)) = fx_eval.color_wash {
                            let a = (alpha.clamp(0.0, 1.0) * 255.0).round() as u8;
                            painter.rect_filled(
                                vid_rect,
                                CornerRadius::ZERO,
                                Color32::from_rgba_unmultiplied(col[0], col[1], col[2], a),
                            );
                        }
                    }
                    if !fx_eval.vignette_post_composite && fx_eval.vignette_alpha > 0.01 {
                        let min_dim = vid_rect.width().min(vid_rect.height());
                        for step in 0..6 {
                            let frac = 1.0 - (step as f32 / 6.0);
                            let inset = min_dim * 0.022 * step as f32;
                            let r_step = vid_rect.shrink(inset);
                            if r_step.width() > 4.0 && r_step.height() > 4.0 {
                                let a = (fx_eval.vignette_alpha * 34.0 * frac * frac)
                                    .round()
                                    .clamp(0.0, 210.0) as u8;
                                if a > 0 {
                                    painter.rect_stroke(
                                        r_step,
                                        CornerRadius::same((min_dim * 0.06) as u8),
                                        Stroke::new(
                                            (min_dim * 0.032).max(4.0),
                                            Color32::from_rgba_unmultiplied(0, 0, 0, a),
                                        ),
                                        egui::StrokeKind::Inside,
                                    );
                                }
                            }
                        }
                    }
                    if !fx_eval.active_badges.is_empty() {
                        let badge_text = format!("FX: {}", fx_eval.active_badges.join(" + "));
                        paint_transform_hud_badge(
                            &painter,
                            egui::pos2(vid_rect.left() + 8.0, vid_rect.top() + 8.0),
                            &badge_text,
                        );
                    }
                    // Show active playback speed HUD badge whenever global speed != 1x or inside a Timed Speed Region
                    let eff_spd = crate::export::effective_speed_at(
                        viewport_time,
                        self.parsed_speed().unwrap_or(1.0),
                        &self.speed_regions,
                    );
                    if (eff_spd - 1.0).abs() > 0.01 {
                        paint_transform_hud_badge(
                            &painter,
                            egui::pos2(vid_rect.right() - 88.0, vid_rect.top() + 8.0),
                            &format!("SPD {eff_spd:.2}×"),
                        );
                    }

                    // 3. Paint all enabled image overlays visible at the current playhead time
                    let clip_end = self.trim_end_secs;
                    let hover_pos = ctx.input(|i| i.pointer.hover_pos());
                    let ctrl_held = ctx.input(|i| i.modifiers.ctrl || i.modifiers.command);
                    // Cover the entire viewport frame so corners extending beyond vid_rect stay draggable
                    let interact_rect = outer_rect;

                    // Determine hover target: check selected overlay handles first, then overlay bodies
                    enum ViewportHover {
                        None,
                        RotateHandle(u64),
                        ResizeCorner(u64, Vec2),
                        Body(u64),
                    }
                    let mut viewport_hover = ViewportHover::None;
                    if self.images_enabled && !self.is_exporting() {
                        if let Some(hp) = hover_pos {
                            // 1) Check selected overlay's rotate & corner resize handles first (when on Images tab)
                            if self.side_tab == SideTab::Images {
                                if let Some(sel_id) = self.selected_overlay_id {
                                    if let Some(ov) = self.overlays.iter().find(|o| {
                                        o.id == sel_id
                                            && o.is_visible_at_in_clip(viewport_time, clip_end)
                                    }) {
                                        let pose = ov.evaluate_pose_at(
                                            viewport_time,
                                            self.trim_start_secs,
                                            clip_end,
                                        );
                                        let (lx, ty, dw, dh) = ov.rect_in_canvas_for_pose(
                                            vid_rect.width(),
                                            vid_rect.height(),
                                            pose,
                                        );
                                        let r = egui::Rect::from_min_size(
                                            egui::pos2(vid_rect.left() + lx, vid_rect.top() + ty),
                                            Vec2::new(dw, dh),
                                        );
                                        let rot_pos =
                                            overlay_rotate_handle_pos(r, pose.rotation_deg, 22.0);
                                        if hp.distance(rot_pos) <= 12.0 {
                                            viewport_hover = ViewportHover::RotateHandle(ov.id);
                                        } else {
                                            let corners =
                                                overlay_rotated_corners(r, pose.rotation_deg);
                                            for c in corners {
                                                if hp.distance(c) <= 12.0 {
                                                    viewport_hover = ViewportHover::ResizeCorner(
                                                        ov.id,
                                                        c - r.center(),
                                                    );
                                                    break;
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                            // 2) Otherwise hit-test visible overlay bodies front-to-back (even outside vid_rect)
                            if matches!(viewport_hover, ViewportHover::None)
                                && outer_rect.contains(hp)
                            {
                                for ov in self.overlays.iter().rev() {
                                    if !ov.is_visible_at_in_clip(viewport_time, clip_end) {
                                        continue;
                                    }
                                    let pose = ov.evaluate_pose_at(
                                        viewport_time,
                                        self.trim_start_secs,
                                        clip_end,
                                    );
                                    let (lx, ty, dw, dh) = ov.rect_in_canvas_for_pose(
                                        vid_rect.width(),
                                        vid_rect.height(),
                                        pose,
                                    );
                                    let r = egui::Rect::from_min_size(
                                        egui::pos2(vid_rect.left() + lx, vid_rect.top() + ty),
                                        Vec2::new(dw, dh),
                                    );
                                    if point_in_rotated_rect(hp, r, pose.rotation_deg) {
                                        viewport_hover = ViewportHover::Body(ov.id);
                                        break;
                                    }
                                }
                            }
                        }
                    }

                    let hovered_overlay_id = match viewport_hover {
                        ViewportHover::RotateHandle(id)
                        | ViewportHover::ResizeCorner(id, _)
                        | ViewportHover::Body(id) => Some(id),
                        ViewportHover::None => None,
                    };

                    if self.images_enabled {
                        // Sync animated GIF/WebP/APNG/video overlay textures AND apply BOTH per-overlay
                        // `ov.item_effects` and global post-composite FX (`ColorShift`, `Nightmare`,
                        // `Heaven`, `LostMedia`) so live preview matches export!
                        let global_post_fx = fx_eval.post_composite_subset();
                        let global_post_hash = if global_post_fx.has_pixel_fx() {
                            global_post_fx.pixel_fx_hash()
                        } else {
                            0u64
                        };
                        for ov in &self.overlays {
                            if !ov.is_visible_at_in_clip(viewport_time, clip_end) {
                                continue;
                            }
                            let frame_idx = if ov.is_animated() {
                                ov.frame_index_at(viewport_time, self.trim_start_secs)
                            } else {
                                0usize
                            };
                            let item_fx_eval = if ov.item_effects.is_empty() {
                                None
                            } else {
                                let ev = evaluate_effects_preview_with_beats(
                                    &ov.item_effects,
                                    viewport_time,
                                    self.phonk_beat_envelope.as_deref(),
                                );
                                if ev.has_pixel_fx() { Some(ev) } else { None }
                            };
                            let item_fx_hash = item_fx_eval
                                .as_ref()
                                .map(|e| e.pixel_fx_hash())
                                .unwrap_or(0u64);
                            let mut kh = std::collections::hash_map::DefaultHasher::new();
                            frame_idx.hash(&mut kh);
                            item_fx_hash.hash(&mut kh);
                            global_post_hash.hash(&mut kh);
                            let combined_key = kh.finish();

                            // Failsafe: ensure any newly duplicated/restored overlay has an uploaded texture
                            if !self.overlay_textures.contains_key(&ov.id) {
                                let cimg = ColorImage::from_rgba_unmultiplied(
                                    [ov.image.width() as usize, ov.image.height() as usize],
                                    ov.image.as_raw(),
                                );
                                let tex = ctx.load_texture(
                                    format!("image_overlay_{}", ov.id),
                                    cimg,
                                    TextureOptions::LINEAR,
                                );
                                self.overlay_textures.insert(ov.id, tex);
                            }
                            if self.overlay_fx_keys.get(&ov.id) != Some(&combined_key) {
                                if let Some(ov_tex) = self.overlay_textures.get_mut(&ov.id) {
                                    let frame_img = if ov.is_animated() {
                                        &ov.anim_frames[frame_idx].image
                                    } else {
                                        &ov.image
                                    };
                                    let w = frame_img.width() as usize;
                                    let h = frame_img.height() as usize;
                                    let mut raw = frame_img.as_raw().clone();
                                    if let Some(ref ifx) = item_fx_eval {
                                        raw = apply_pixel_effects_preview(&raw, w, h, ifx);
                                    }
                                    if global_post_fx.has_pixel_fx() {
                                        raw = apply_pixel_effects_preview(&raw, w, h, &global_post_fx);
                                    }
                                    let cimg = ColorImage::from_rgba_unmultiplied([w, h], &raw);
                                    ov_tex.set(cimg, TextureOptions::LINEAR);
                                    self.overlay_fx_keys.insert(ov.id, combined_key);
                                }
                            }
                        }

                        // Paint subtle 30% ghost of the selected overlay in the letterbox margin
                        // outside `vid_rect` so items dragged past the video border stay visible & grabbable!
                        let outer_painter = painter.with_clip_rect(outer_rect);
                        if let Some(sel_id) = self.selected_overlay_id.or(self.dragging_overlay_id) {
                            if let Some(ov) = self.overlays.iter().find(|o| {
                                o.id == sel_id && o.is_visible_at_in_clip(viewport_time, clip_end)
                            }) {
                                if let Some(ov_tex) = self.overlay_textures.get(&ov.id) {
                                    let pose = ov.evaluate_pose_at(
                                        viewport_time,
                                        self.trim_start_secs,
                                        clip_end,
                                    );
                                    if pose.opacity > 0.005 {
                                        let (lx, ty, dw, dh) = ov.rect_in_canvas_for_pose(
                                            vid_rect.width(),
                                            vid_rect.height(),
                                            pose,
                                        );
                                        let r = egui::Rect::from_min_size(
                                            egui::pos2(vid_rect.left() + lx, vid_rect.top() + ty),
                                            Vec2::new(dw, dh),
                                        );
                                        if !vid_rect.contains_rect(r) {
                                            let ghost_a =
                                                (pose.opacity.clamp(0.0, 1.0) * 80.0).round() as u8;
                                            paint_rotated_image(
                                                &outer_painter,
                                                ov_tex.id(),
                                                r,
                                                pose.rotation_deg,
                                                Color32::from_white_alpha(ghost_a),
                                            );
                                        }
                                    }
                                }
                            }
                        }

                        let has_post_xf = !picking_viewport_target
                            && (fx_eval.post_zoom_factor > 1.005
                                || fx_eval.post_shake_offset_norm.0.abs() > 1e-4
                                || fx_eval.post_shake_offset_norm.1.abs() > 1e-4);
                        let (post_z, post_u0, post_v0, post_span) = if has_post_xf {
                            let z = fx_eval.post_zoom_factor.clamp(1.0, 5.0);
                            let sp = 1.0 / z;
                            let u0 = ((fx_eval.post_focus_x * (1.0 - sp)) + fx_eval.post_shake_offset_norm.0)
                                .clamp(0.0, 1.0 - sp);
                            let v0 = ((fx_eval.post_focus_y * (1.0 - sp)) + fx_eval.post_shake_offset_norm.1)
                                .clamp(0.0, 1.0 - sp);
                            (z, u0, v0, sp)
                        } else {
                            (1.0, 0.0, 0.0, 1.0)
                        };

                        let clipped_painter = painter.with_clip_rect(vid_rect);
                        for ov in &self.overlays {
                            if !ov.is_visible_at_in_clip(viewport_time, clip_end) {
                                continue;
                            }
                            if let Some(ov_tex) = self.overlay_textures.get(&ov.id) {
                                let mut pose = ov.evaluate_pose_at(
                                    viewport_time,
                                    self.trim_start_secs,
                                    clip_end,
                                );
                                let ov_item_fx = if !ov.item_effects.is_empty() {
                                    Some(evaluate_effects_preview_with_beats(
                                        &ov.item_effects,
                                        viewport_time,
                                        self.phonk_beat_envelope.as_deref(),
                                    ))
                                } else {
                                    None
                                };
                                if let Some(ref ifx) = ov_item_fx {
                                    pose.scale *= ifx.zoom_factor.clamp(1.0, 5.0);
                                    pose.pos_x += ifx.shake_offset_norm.0;
                                    pose.pos_y += ifx.shake_offset_norm.1;
                                }
                                if has_post_xf {
                                    pose.pos_x = (pose.pos_x - post_u0) / post_span;
                                    pose.pos_y = (pose.pos_y - post_v0) / post_span;
                                    pose.scale *= post_z;
                                }
                                if pose.opacity <= 0.005 {
                                    continue;
                                }
                                let (lx, ty, dw, dh) = ov.rect_in_canvas_for_pose(
                                    vid_rect.width(),
                                    vid_rect.height(),
                                    pose,
                                );
                                let r = egui::Rect::from_min_size(
                                    egui::pos2(vid_rect.left() + lx, vid_rect.top() + ty),
                                    Vec2::new(dw, dh),
                                );
                                let alpha = (pose.opacity.clamp(0.0, 1.0) * 255.0).round() as u8;
                                paint_rotated_image(
                                    &clipped_painter,
                                    ov_tex.id(),
                                    r,
                                    pose.rotation_deg,
                                    Color32::from_white_alpha(alpha),
                                );
                                if let Some(ref ifx) = ov_item_fx {
                                    if let Some((c, wa)) = ifx.color_wash {
                                        let ca = (wa.clamp(0.0, 1.0) * pose.opacity * 255.0).round() as u8;
                                        clipped_painter.rect_filled(
                                            r,
                                            CornerRadius::ZERO,
                                            Color32::from_rgba_unmultiplied(c[0], c[1], c[2], ca),
                                        );
                                    }
                                }
                            }
                        }
                    }

                    // 4. Paint OnContent / Free Floating text overlay above image overlays
                    //    (transformed by global Zoom / Shake / Bounce when `Main clip only` is OFF!)
                    if let Some(cap_tex) = self.caption_preview_texture.as_ref() {
                        let cap_uv = if !picking_viewport_target
                            && (fx_eval.post_zoom_factor > 1.005
                                || fx_eval.post_shake_offset_norm.0.abs() > 1e-4
                                || fx_eval.post_shake_offset_norm.1.abs() > 1e-4)
                        {
                            let z = fx_eval.post_zoom_factor.clamp(1.0, 5.0);
                            let span = 1.0 / z;
                            let u0 = ((fx_eval.post_focus_x * (1.0 - span)) + fx_eval.post_shake_offset_norm.0)
                                .clamp(0.0, 1.0 - span);
                            let v0 = ((fx_eval.post_focus_y * (1.0 - span)) + fx_eval.post_shake_offset_norm.1)
                                .clamp(0.0, 1.0 - span);
                            egui::Rect::from_min_max(
                                egui::pos2(u0, v0),
                                egui::pos2(u0 + span, v0 + span),
                            )
                        } else {
                            uv
                        };
                        painter.image(cap_tex.id(), vid_rect, cap_uv, Color32::WHITE);
                    }

                    // 4a. Post-composite color wash & soft feathered vignette (drawn over overlays & text when `!main_clip_only`)
                    if fx_eval.color_wash_post_composite {
                        if let Some((col, alpha)) = fx_eval.color_wash {
                            let a = (alpha.clamp(0.0, 1.0) * 255.0).round() as u8;
                            painter.rect_filled(
                                vid_rect,
                                CornerRadius::ZERO,
                                Color32::from_rgba_unmultiplied(col[0], col[1], col[2], a),
                            );
                        }
                    }
                    if fx_eval.vignette_post_composite && fx_eval.vignette_alpha > 0.01 {
                        let min_dim = vid_rect.width().min(vid_rect.height());
                        for step in 0..6 {
                            let frac = 1.0 - (step as f32 / 6.0);
                            let inset = min_dim * 0.022 * step as f32;
                            let r_step = vid_rect.shrink(inset);
                            if r_step.width() > 4.0 && r_step.height() > 4.0 {
                                let a = (fx_eval.vignette_alpha * 34.0 * frac * frac)
                                    .round()
                                    .clamp(0.0, 210.0) as u8;
                                if a > 0 {
                                    painter.rect_stroke(
                                        r_step,
                                        CornerRadius::same((min_dim * 0.06) as u8),
                                        Stroke::new(
                                            (min_dim * 0.032).max(4.0),
                                            Color32::from_rgba_unmultiplied(0, 0, 0, a),
                                        ),
                                        egui::StrokeKind::Inside,
                                    );
                                }
                            }
                        }
                    }

                    // 4b. Paint overlay & free-floating text selection outlines and interactive transform gizmos on top
                    let has_free_text = self.caption.is_free_enabled()
                        && !self.caption_floating_boxes.is_empty();
                    let free_box_rect = |fb: &FloatingTextBox| -> egui::Rect {
                        egui::Rect::from_center_size(
                            egui::pos2(
                                vid_rect.left() + fb.cx_norm * vid_rect.width(),
                                vid_rect.top() + fb.cy_norm * vid_rect.height(),
                            ),
                            Vec2::new(
                                (fb.w_norm * vid_rect.width()).max(22.0),
                                (fb.h_norm * vid_rect.height()).max(18.0),
                            ),
                        )
                    };

                    enum FreeTextHover {
                        None,
                        RotateHandle(u64),
                        ResizeCorner(u64, Vec2),
                        Body(u64),
                    }
                    let mut free_text_hover = FreeTextHover::None;
                    if has_free_text && !self.is_exporting() {
                        if let Some(hp) = hover_pos {
                            // 1) Check selected floating text block's rotate & corner resize handles first
                            if let Some(fb) = self
                                .caption_floating_boxes
                                .iter()
                                .find(|b| b.item_id == self.selected_free_text_id)
                            {
                                let r = free_box_rect(fb);
                                let rot_pos = overlay_rotate_handle_pos(r, fb.rotation_deg, 22.0);
                                if hp.distance(rot_pos) <= 11.0 {
                                    free_text_hover = FreeTextHover::RotateHandle(fb.item_id);
                                } else {
                                    for c in overlay_rotated_corners(r, fb.rotation_deg) {
                                        if hp.distance(c) <= 10.0 {
                                            free_text_hover = FreeTextHover::ResizeCorner(
                                                fb.item_id,
                                                c - r.center(),
                                            );
                                            break;
                                        }
                                    }
                                }
                            }
                            // 2) Otherwise hit-test floating text bodies front-to-back
                            if matches!(free_text_hover, FreeTextHover::None) {
                                for fb in self.caption_floating_boxes.iter().rev() {
                                    let r = free_box_rect(fb);
                                    if point_in_rotated_rect(hp, r, fb.rotation_deg) {
                                        free_text_hover = FreeTextHover::Body(fb.item_id);
                                        break;
                                    }
                                }
                            }
                        }
                    }
                    let hovered_free_text_id = match free_text_hover {
                        FreeTextHover::RotateHandle(id)
                        | FreeTextHover::ResizeCorner(id, _)
                        | FreeTextHover::Body(id) => Some(id),
                        FreeTextHover::None => None,
                    };

                    if self.images_enabled && !self.is_exporting() {
                        for ov in &self.overlays {
                            if !ov.is_visible_at_in_clip(viewport_time, clip_end) {
                                continue;
                            }
                            // Only keep overlay highlighted when on the Images tab or actively dragging/clicking it
                            let is_selected = self.dragging_overlay_id == Some(ov.id)
                                || (self.side_tab == SideTab::Images
                                    && self.selected_overlay_id == Some(ov.id));
                            let is_hovered = hovered_overlay_id == Some(ov.id)
                                && (self.side_tab == SideTab::Images || ctrl_held);
                            if !is_selected && !is_hovered {
                                continue;
                            }
                            let pose = ov.evaluate_pose_at(
                                viewport_time,
                                self.trim_start_secs,
                                clip_end,
                            );
                            let (lx, ty, dw, dh) = ov.rect_in_canvas_for_pose(
                                vid_rect.width(),
                                vid_rect.height(),
                                pose,
                            );
                            let r = egui::Rect::from_min_size(
                                egui::pos2(vid_rect.left() + lx, vid_rect.top() + ty),
                                Vec2::new(dw, dh),
                            );
                            let stroke_col = if is_selected {
                                theme::cyan()
                            } else {
                                Color32::from_rgba_unmultiplied(142, 240, 255, 175)
                            };
                            paint_overlay_transform_gizmo(
                                &painter,
                                r,
                                pose.rotation_deg,
                                is_selected,
                                stroke_col,
                                22.0,
                                5.0,
                                5.5,
                            );
                        }
                    }

                    if has_free_text && !self.is_exporting() {
                        for fb in &self.caption_floating_boxes {
                            let is_selected = self.dragging_free_text_id == Some(fb.item_id)
                                || (self.side_tab == SideTab::Text
                                    && self.selected_free_text_id == fb.item_id);
                            let is_hovered = hovered_free_text_id == Some(fb.item_id);
                            if !is_selected && !is_hovered {
                                continue;
                            }
                            let r = free_box_rect(fb);
                            let stroke_col = if is_selected {
                                theme::violet()
                            } else {
                                Color32::from_rgba_unmultiplied(196, 156, 255, 185)
                            };
                            paint_overlay_transform_gizmo(
                                &painter,
                                r,
                                fb.rotation_deg,
                                is_selected,
                                stroke_col,
                                22.0,
                                5.0,
                                5.5,
                            );
                        }
                    }

                    // 4c. Edge-pinned grab pills for any visible overlay or free-floating text that
                    //     has left the main video frame (`vid_rect`), so you can ALWAYS click & drag it back!
                    let mut off_frame_ov_pills: Vec<(u64, egui::Rect)> = Vec::new();
                    let mut off_frame_ft_pills: Vec<(u64, egui::Rect)> = Vec::new();
                    if !self.is_exporting() {
                        if self.images_enabled {
                            for ov in &self.overlays {
                                if !ov.is_visible_at_in_clip(viewport_time, clip_end) {
                                    continue;
                                }
                                let pose = ov.evaluate_pose_at(
                                    viewport_time,
                                    self.trim_start_secs,
                                    clip_end,
                                );
                                let (lx, ty, dw, dh) = ov.rect_in_canvas_for_pose(
                                    vid_rect.width(),
                                    vid_rect.height(),
                                    pose,
                                );
                                let r = egui::Rect::from_min_size(
                                    egui::pos2(vid_rect.left() + lx, vid_rect.top() + ty),
                                    Vec2::new(dw, dh),
                                );
                                if !vid_rect.contains(r.center()) || !vid_rect.intersects(r) {
                                    let pill_lbl =
                                        format!("↔ {}", truncate_middle(&ov.name, 12));
                                    let pill_r = paint_offscreen_edge_pill(
                                        &painter,
                                        r.center(),
                                        inner_rect,
                                        &pill_lbl,
                                        theme::cyan(),
                                    );
                                    off_frame_ov_pills.push((ov.id, pill_r));
                                }
                            }
                        }
                        if has_free_text {
                            for fb in &self.caption_floating_boxes {
                                let r = free_box_rect(fb);
                                if !vid_rect.contains(r.center()) || !vid_rect.intersects(r) {
                                    let pill_lbl = if fb.item_id == 0 {
                                        "↔ Text #1".to_string()
                                    } else {
                                        format!("↔ Text #{}", fb.item_id + 1)
                                    };
                                    let pill_r = paint_offscreen_edge_pill(
                                        &painter,
                                        r.center(),
                                        inner_rect,
                                        &pill_lbl,
                                        theme::violet(),
                                    );
                                    off_frame_ft_pills.push((fb.item_id, pill_r));
                                }
                            }
                        }
                    }

                    // 4d. Draw active FX Targeted Area zone box or Zoom Focus crosshair on viewport
                    //     and handle interactive "Select Zone" drag / "Pick Focus" click directly on video!
                    let zone_pick_active = self.viewport_zone_select_effect_id.is_some();
                    let focus_pick_active = self.viewport_focus_pick_effect_id.is_some();
                    if self.side_tab == SideTab::Effects || zone_pick_active || focus_pick_active {
                        if let Some(fx_id) = self
                            .viewport_zone_select_effect_id
                            .or(self.viewport_focus_pick_effect_id)
                            .or(self.selected_effect_id)
                        {
                            if let Some(fx) = self.effects.iter().find(|e| e.id == fx_id) {
                                if let Some([rx, ry, rw, rh]) = fx.region {
                                    let zr = egui::Rect::from_min_size(
                                        egui::pos2(
                                            vid_rect.left() + rx * vid_rect.width(),
                                            vid_rect.top() + ry * vid_rect.height(),
                                        ),
                                        Vec2::new(
                                            (rw * vid_rect.width()).max(6.0),
                                            (rh * vid_rect.height()).max(6.0),
                                        ),
                                    );
                                    painter.rect_filled(
                                        zr,
                                        CornerRadius::ZERO,
                                        theme::with_alpha(theme::cyan(), 28),
                                    );
                                    painter.rect_stroke(
                                        zr,
                                        CornerRadius::ZERO,
                                        Stroke::new(2.0_f32, theme::cyan()),
                                        egui::StrokeKind::Inside,
                                    );
                                    paint_transform_hud_badge(
                                        &painter,
                                        egui::pos2(zr.left() + 4.0, (zr.top() - 20.0).max(vid_rect.top() + 4.0)),
                                        &format!(
                                            "{} Zone ({:.0}%×{:.0}%)",
                                            fx.kind.label(),
                                            rw * 100.0,
                                            rh * 100.0
                                        ),
                                    );
                                }
                                if fx.kind.uses_focus_point() {
                                    let fc = egui::pos2(
                                        vid_rect.left() + fx.center_x * vid_rect.width(),
                                        vid_rect.top() + fx.center_y * vid_rect.height(),
                                    );
                                    painter.circle_stroke(fc, 12.0, Stroke::new(1.8_f32, theme::cyan()));
                                    painter.line_segment(
                                        [fc - Vec2::new(18.0, 0.0), fc + Vec2::new(18.0, 0.0)],
                                        Stroke::new(1.5_f32, theme::cyan_bright()),
                                    );
                                    painter.line_segment(
                                        [fc - Vec2::new(0.0, 18.0), fc + Vec2::new(0.0, 18.0)],
                                        Stroke::new(1.5_f32, theme::cyan_bright()),
                                    );
                                }
                            }
                        }
                    }

                    if !self.is_exporting() && (zone_pick_active || focus_pick_active) {
                        let pick_resp = ui.interact(
                            vid_rect,
                            Id::new("video_fx_zone_pick_area"),
                            Sense::click_and_drag(),
                        );
                        if pick_resp.hovered() || pick_resp.dragged() {
                            ctx.set_cursor_icon(egui::CursorIcon::Crosshair);
                        }
                        if let Some(fx_id) = self.viewport_focus_pick_effect_id {
                            if let Some(hp) = pick_resp.hover_pos() {
                                if vid_rect.contains(hp) {
                                    let hnx = ((hp.x - vid_rect.left()) / vid_rect.width().max(1.0))
                                        .clamp(0.0, 1.0);
                                    let hny = ((hp.y - vid_rect.top()) / vid_rect.height().max(1.0))
                                        .clamp(0.0, 1.0);
                                    painter.circle_stroke(hp, 10.0, Stroke::new(1.6_f32, theme::amber()));
                                    painter.line_segment(
                                        [hp - Vec2::new(16.0, 0.0), hp + Vec2::new(16.0, 0.0)],
                                        Stroke::new(1.4_f32, theme::amber()),
                                    );
                                    painter.line_segment(
                                        [hp - Vec2::new(0.0, 16.0), hp + Vec2::new(0.0, 16.0)],
                                        Stroke::new(1.4_f32, theme::amber()),
                                    );
                                    paint_transform_hud_badge(
                                        &painter,
                                        hp + Vec2::new(14.0, -22.0),
                                        &format!("Focus ({:.0}%, {:.0}%)", hnx * 100.0, hny * 100.0),
                                    );
                                }
                            }
                            paint_transform_hud_badge(
                                &painter,
                                egui::pos2(vid_rect.left() + 8.0, vid_rect.bottom() - 28.0),
                                "Click on video to set Zoom Focus Point (Esc to cancel)",
                            );
                            let picked_pos = if pick_resp.clicked() || pick_resp.drag_started() {
                                pick_resp.interact_pointer_pos().or_else(|| {
                                    ctx.input(|i| i.pointer.press_origin().or_else(|| i.pointer.interact_pos()))
                                })
                            } else if ctx.input(|i| i.pointer.primary_pressed()) {
                                ctx.input(|i| i.pointer.interact_pos()).filter(|p| vid_rect.contains(*p))
                            } else {
                                None
                            };
                            if let Some(p) = picked_pos {
                                let nx = ((p.x - vid_rect.left()) / vid_rect.width().max(1.0))
                                    .clamp(0.0, 1.0);
                                let ny = ((p.y - vid_rect.top()) / vid_rect.height().max(1.0))
                                    .clamp(0.0, 1.0);
                                if let Some(fx) = self.effects.iter_mut().find(|e| e.id == fx_id)
                                {
                                    fx.center_x = nx;
                                    fx.center_y = ny;
                                }
                                self.viewport_focus_pick_effect_id = None;
                            }
                        } else if let Some(fx_id) = self.viewport_zone_select_effect_id {
                            paint_transform_hud_badge(
                                &painter,
                                egui::pos2(vid_rect.left() + 8.0, vid_rect.bottom() - 28.0),
                                "Click & drag on video to select Targeted Area (Esc to cancel)",
                            );
                            if pick_resp.drag_started() {
                                if let Some(p) = ctx.input(|i| {
                                    i.pointer.press_origin().or_else(|| i.pointer.interact_pos())
                                }) {
                                    let nx = ((p.x - vid_rect.left()) / vid_rect.width().max(1.0))
                                        .clamp(0.0, 1.0);
                                    let ny = ((p.y - vid_rect.top()) / vid_rect.height().max(1.0))
                                        .clamp(0.0, 1.0);
                                    self.viewport_zone_drag_start = Some([nx, ny]);
                                }
                            }
                            if pick_resp.dragged() {
                                if let (Some([sx, sy]), Some(p)) = (
                                    self.viewport_zone_drag_start,
                                    ctx.input(|i| i.pointer.interact_pos()),
                                ) {
                                    let ex = ((p.x - vid_rect.left()) / vid_rect.width().max(1.0))
                                        .clamp(0.0, 1.0);
                                    let ey = ((p.y - vid_rect.top()) / vid_rect.height().max(1.0))
                                        .clamp(0.0, 1.0);
                                    let x0 = sx.min(ex);
                                    let y0 = sy.min(ey);
                                    let rw = (sx.max(ex) - x0).max(0.02);
                                    let rh = (sy.max(ey) - y0).max(0.02);
                                    if let Some(fx) = self.effects.iter_mut().find(|e| e.id == fx_id)
                                    {
                                        fx.region = Some([x0, y0, rw, rh]);
                                    }
                                }
                            }
                            if pick_resp.drag_stopped() {
                                self.viewport_zone_drag_start = None;
                                self.viewport_zone_select_effect_id = None;
                            }
                        }
                        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                            self.viewport_zone_select_effect_id = None;
                            self.viewport_zone_drag_start = None;
                            self.viewport_focus_pick_effect_id = None;
                        }
                    }

                    // 5. Interactive hit-test & drag-to-move/resize/rotate for image overlays and free-floating text
                    let has_visible_images = self.images_enabled
                        && self
                            .overlays
                            .iter()
                            .any(|o| o.is_visible_at_in_clip(viewport_time, clip_end));
                    let can_drag_anything = !self.is_exporting()
                        && !zone_pick_active
                        && !focus_pick_active
                        && (has_visible_images || self.caption.is_free_enabled());

                    if can_drag_anything {
                        let drag_resp = ui.interact(
                            interact_rect,
                            Id::new("video_overlay_drag_area"),
                            Sense::click_and_drag(),
                        );

                        if drag_resp.drag_started() {
                            self.dragging_overlay_id = None;
                            self.dragging_free_text_id = None;
                            if let Some(pos) = ctx.input(|i| {
                                i.pointer.press_origin().or_else(|| i.pointer.interact_pos())
                            }) {
                                let norm_x = (pos.x - vid_rect.left()) / vid_rect.width().max(1.0);
                                let norm_y = (pos.y - vid_rect.top()) / vid_rect.height().max(1.0);

                                // Helper closure to hit-test floating text blocks (handles first, then bodies)
                                let hit_test_free_text = |pos: egui::Pos2| -> Option<(u64, OverlayDragMode)> {
                                    if !has_free_text {
                                        return None;
                                    }
                                    let get_block_props = |id: u64| -> Option<(f32, f32, f32, f32)> {
                                        if id == 0 {
                                            let p = self.caption.evaluate_free_primary_pose_at(
                                                viewport_time,
                                                self.trim_start_secs,
                                                clip_end,
                                            );
                                            Some((p.pos_x, p.pos_y, p.scale, p.rotation_deg))
                                        } else {
                                            self.caption
                                                .extra_free_texts
                                                .iter()
                                                .find(|it| it.id == id)
                                                .map(|it| {
                                                    let p = it.evaluate_pose_at(
                                                        viewport_time,
                                                        self.trim_start_secs,
                                                        clip_end,
                                                    );
                                                    (p.pos_x, p.pos_y, p.scale, p.rotation_deg)
                                                })
                                        }
                                    };
                                    // 1) Selected block handles
                                    if let Some(fb) = self
                                        .caption_floating_boxes
                                        .iter()
                                        .find(|b| b.item_id == self.selected_free_text_id)
                                    {
                                        if let Some((_, _, orig_scale, orig_rot)) =
                                            get_block_props(fb.item_id)
                                        {
                                            let r = free_box_rect(fb);
                                            let center = r.center();
                                            let rot_pos = overlay_rotate_handle_pos(
                                                r,
                                                fb.rotation_deg,
                                                22.0,
                                            );
                                            if pos.distance(rot_pos) <= 11.0 {
                                                return Some((
                                                    fb.item_id,
                                                    OverlayDragMode::Rotate {
                                                        orig_rot_deg: orig_rot,
                                                        start_angle_rad: (pos - center).angle(),
                                                    },
                                                ));
                                            }
                                            if overlay_rotated_corners(r, fb.rotation_deg)
                                                .iter()
                                                .any(|c| pos.distance(*c) <= 10.0)
                                            {
                                                return Some((
                                                    fb.item_id,
                                                    OverlayDragMode::Resize {
                                                        orig_scale,
                                                        orig_dist_px: (pos - center)
                                                            .length()
                                                            .max(4.0),
                                                    },
                                                ));
                                            }
                                        }
                                    }
                                    // 2) Any floating text block body front-to-back
                                    for fb in self.caption_floating_boxes.iter().rev() {
                                        let r = free_box_rect(fb);
                                        if point_in_rotated_rect(pos, r, fb.rotation_deg) {
                                            if let Some((px, py, orig_scale, _)) =
                                                get_block_props(fb.item_id)
                                            {
                                                if ctrl_held {
                                                    let center = r.center();
                                                    return Some((
                                                        fb.item_id,
                                                        OverlayDragMode::Resize {
                                                            orig_scale,
                                                            orig_dist_px: (pos - center)
                                                                .length()
                                                                .max(12.0),
                                                        },
                                                    ));
                                                }
                                                return Some((
                                                    fb.item_id,
                                                    OverlayDragMode::Move {
                                                        grab_offset: (norm_x - px, norm_y - py),
                                                    },
                                                ));
                                            }
                                        }
                                    }
                                    None
                                };

                                // 0) Check off-frame edge-pinned grab pills first so items dragged outside the
                                //    video frame are ALWAYS grabbable and immediately pull back onto the cursor!
                                let pill_ft = off_frame_ft_pills
                                    .iter()
                                    .rev()
                                    .find(|(_, pr)| pr.contains(pos))
                                    .map(|(id, _)| *id);
                                let pill_ov = off_frame_ov_pills
                                    .iter()
                                    .rev()
                                    .find(|(_, pr)| pr.contains(pos))
                                    .map(|(id, _)| *id);

                                if let Some(ft_id) = pill_ft {
                                    ctx.memory_mut(|m| if let Some(fid) = m.focused() { m.surrender_focus(fid); });
                                    self.dragging_free_text_id = Some(ft_id);
                                    self.selected_free_text_id = ft_id;
                                    self.side_tab = SideTab::Text;
                                    self.free_text_drag_mode = OverlayDragMode::Move {
                                        grab_offset: (0.0, 0.0),
                                    };
                                } else if let Some(ov_id) = pill_ov {
                                    ctx.memory_mut(|m| if let Some(fid) = m.focused() { m.surrender_focus(fid); });
                                    self.dragging_overlay_id = Some(ov_id);
                                    self.selected_overlay_id = Some(ov_id);
                                    self.side_tab = SideTab::Images;
                                    self.overlay_drag_mode = OverlayDragMode::Move {
                                        grab_offset: (0.0, 0.0),
                                    };
                                } else if let Some((ft_id, mode)) = hit_test_free_text(pos) {
                                    ctx.memory_mut(|m| if let Some(fid) = m.focused() { m.surrender_focus(fid); });
                                    self.dragging_free_text_id = Some(ft_id);
                                    self.selected_free_text_id = ft_id;
                                    self.free_text_drag_mode = mode;
                                } else {
                                    let mut hit_ov: Option<(u64, OverlayDragMode)> = None;
                                    if self.images_enabled {
                                        // 1) Check selected overlay's rotate & resize handles first (when on Images tab)
                                        if self.side_tab == SideTab::Images {
                                            if let Some(sel_id) = self.selected_overlay_id {
                                                if let Some(ov) = self.overlays.iter().find(|o| {
                                                    o.id == sel_id
                                                        && o.is_visible_at_in_clip(
                                                            viewport_time,
                                                            clip_end,
                                                        )
                                                }) {
                                                    let pose = ov.evaluate_pose_at(
                                                        viewport_time,
                                                        self.trim_start_secs,
                                                        clip_end,
                                                    );
                                                    let (lx, ty, dw, dh) = ov.rect_in_canvas_for_pose(
                                                        vid_rect.width(),
                                                        vid_rect.height(),
                                                        pose,
                                                    );
                                                    let r = egui::Rect::from_min_size(
                                                        egui::pos2(
                                                            vid_rect.left() + lx,
                                                            vid_rect.top() + ty,
                                                        ),
                                                        Vec2::new(dw, dh),
                                                    );
                                                    let center = r.center();
                                                    let rot_pos = overlay_rotate_handle_pos(
                                                        r,
                                                        pose.rotation_deg,
                                                        22.0,
                                                    );
                                                    if pos.distance(rot_pos) <= 12.0 {
                                                        hit_ov = Some((
                                                            ov.id,
                                                            OverlayDragMode::Rotate {
                                                                orig_rot_deg: pose.rotation_deg,
                                                                start_angle_rad: (pos - center)
                                                                    .angle(),
                                                            },
                                                        ));
                                                    } else {
                                                        let corners = overlay_rotated_corners(
                                                            r,
                                                            pose.rotation_deg,
                                                        );
                                                        if corners
                                                            .iter()
                                                            .any(|c| pos.distance(*c) <= 12.0)
                                                        {
                                                            hit_ov = Some((
                                                                ov.id,
                                                                OverlayDragMode::Resize {
                                                                    orig_scale: pose.scale,
                                                                    orig_dist_px: (pos - center)
                                                                        .length()
                                                                        .max(4.0),
                                                                },
                                                            ));
                                                        }
                                                    }
                                                }
                                            }
                                        }

                                        // 2) Otherwise hit-test visible overlay bodies front-to-back (even outside vid_rect)
                                        if hit_ov.is_none() && outer_rect.contains(pos) {
                                            for ov in self.overlays.iter().rev() {
                                                if !ov.is_visible_at_in_clip(
                                                    viewport_time,
                                                    clip_end,
                                                ) {
                                                    continue;
                                                }
                                                let pose = ov.evaluate_pose_at(
                                                    viewport_time,
                                                    self.trim_start_secs,
                                                    clip_end,
                                                );
                                                let (lx, ty, dw, dh) = ov.rect_in_canvas_for_pose(
                                                    vid_rect.width(),
                                                    vid_rect.height(),
                                                    pose,
                                                );
                                                let r = egui::Rect::from_min_size(
                                                    egui::pos2(
                                                        vid_rect.left() + lx,
                                                        vid_rect.top() + ty,
                                                    ),
                                                    Vec2::new(dw, dh),
                                                );
                                                if point_in_rotated_rect(pos, r, pose.rotation_deg)
                                                {
                                                    if ctrl_held {
                                                        let center = r.center();
                                                        hit_ov = Some((
                                                            ov.id,
                                                            OverlayDragMode::Resize {
                                                                orig_scale: pose.scale,
                                                                orig_dist_px: (pos - center)
                                                                    .length()
                                                                    .max(12.0),
                                                            },
                                                        ));
                                                    } else {
                                                        hit_ov = Some((
                                                            ov.id,
                                                            OverlayDragMode::Move {
                                                                grab_offset: (
                                                                    norm_x - pose.pos_x,
                                                                    norm_y - pose.pos_y,
                                                                ),
                                                            },
                                                        ));
                                                    }
                                                    break;
                                                }
                                            }
                                        }
                                    }

                                    if let Some((id, mode)) = hit_ov {
                                        self.dragging_overlay_id = Some(id);
                                        self.selected_overlay_id = Some(id);
                                        self.side_tab = SideTab::Images;
                                        self.overlay_drag_mode = mode;
                                    } else if self.caption.is_free_enabled()
                                        && self.selected_free_text_id != FREE_TEXT_NONE
                                        && outer_rect.contains(pos)
                                    {
                                        // Dragging anywhere on empty viewport while in Free Floating mode repositions selected text directly
                                        self.dragging_free_text_id =
                                            Some(self.selected_free_text_id);
                                        self.free_text_drag_mode = OverlayDragMode::Move {
                                            grab_offset: (0.0, 0.0),
                                        };
                                    }
                                }
                            }
                        }

                        if drag_resp.dragged() {
                            if let Some(pos) = ctx.input(|i| i.pointer.interact_pos()) {
                                if vid_rect.width() > 1.0 && vid_rect.height() > 1.0 {
                                    let norm_x = (pos.x - vid_rect.left()) / vid_rect.width();
                                    let norm_y = (pos.y - vid_rect.top()) / vid_rect.height();
                                    let shift_held = ctx.input(|i| i.modifiers.shift);

                                    if let Some(drag_id) = self.dragging_overlay_id {
                                        if let Some(ov) =
                                            self.overlays.iter_mut().find(|o| o.id == drag_id)
                                        {
                                            let mut cur_pose = ov.evaluate_pose_at(
                                                viewport_time,
                                                self.trim_start_secs,
                                                clip_end,
                                            );
                                            let center = egui::pos2(
                                                vid_rect.left() + cur_pose.pos_x * vid_rect.width(),
                                                vid_rect.top() + cur_pose.pos_y * vid_rect.height(),
                                            );
                                            match self.overlay_drag_mode {
                                                OverlayDragMode::Move { grab_offset } => {
                                                    let nx = (norm_x - grab_offset.0)
                                                        .clamp(-0.5, 1.5);
                                                    let ny = (norm_y - grab_offset.1)
                                                        .clamp(-0.5, 1.5);
                                                    ov.pos_x = nx;
                                                    ov.pos_y = ny;
                                                    cur_pose.pos_x = nx;
                                                    cur_pose.pos_y = ny;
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
                                                    ov.scale = ns;
                                                    cur_pose.scale = ns;
                                                    ctx.set_cursor_icon(resize_cursor_for_delta(
                                                        pos - center,
                                                    ));
                                                    paint_transform_hud_badge(
                                                        &painter,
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
                                                    let mut deg =
                                                        normalize_deg_signed(orig_rot_deg + delta_deg);
                                                    if shift_held {
                                                        deg = normalize_deg_signed(
                                                            (deg / 15.0).round() * 15.0,
                                                        );
                                                    }
                                                    ov.rotation_deg = deg;
                                                    cur_pose.rotation_deg = deg;
                                                    ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
                                                    let badge = if shift_held {
                                                        format!("{:.0}° (snap)", deg)
                                                    } else {
                                                        format!("{:.1}°", deg)
                                                    };
                                                    paint_transform_hud_badge(
                                                        &painter,
                                                        pos + Vec2::new(14.0, -14.0),
                                                        &badge,
                                                    );
                                                }
                                            }
                                            if !ov.keyframes.is_empty() {
                                                ov.upsert_keyframe(OverlayKeyframe {
                                                    time_secs: viewport_time,
                                                    pos_x: cur_pose.pos_x,
                                                    pos_y: cur_pose.pos_y,
                                                    scale: cur_pose.scale,
                                                    rotation_deg: cur_pose.rotation_deg,
                                                    opacity: cur_pose.opacity,
                                                });
                                            }
                                        }
                                    } else if let Some(ft_id) = self.dragging_free_text_id {
                                        let cur_pose_opt = if ft_id == 0 {
                                            Some(self.caption.evaluate_free_primary_pose_at(
                                                viewport_time,
                                                self.trim_start_secs,
                                                clip_end,
                                            ))
                                        } else {
                                            self.caption
                                                .extra_free_texts
                                                .iter()
                                                .find(|it| it.id == ft_id)
                                                .map(|it| {
                                                    it.evaluate_pose_at(
                                                        viewport_time,
                                                        self.trim_start_secs,
                                                        clip_end,
                                                    )
                                                })
                                        };
                                        let target: Option<(
                                            &mut f32,
                                            &mut f32,
                                            &mut f32,
                                            &mut f32,
                                            bool,
                                            &mut Vec<OverlayKeyframe>,
                                        )> = if ft_id == 0 {
                                            Some((
                                                &mut self.caption.pos_x,
                                                &mut self.caption.pos_y,
                                                &mut self.caption.free_size_scale,
                                                &mut self.caption.free_rotation_deg,
                                                self.caption.free_primary_timed,
                                                &mut self.caption.free_primary_keyframes,
                                            ))
                                        } else {
                                            self.caption
                                                .extra_free_texts
                                                .iter_mut()
                                                .find(|it| it.id == ft_id)
                                                .map(|it| {
                                                    (
                                                        &mut it.pos_x,
                                                        &mut it.pos_y,
                                                        &mut it.size_scale,
                                                        &mut it.rotation_deg,
                                                        it.timed,
                                                        &mut it.keyframes,
                                                    )
                                                })
                                        };
                                        if let (
                                            Some(mut cur_pose),
                                            Some((px, py, sc, rot, is_timed, kfs)),
                                        ) = (cur_pose_opt, target)
                                        {
                                            let center = egui::pos2(
                                                vid_rect.left() + cur_pose.pos_x * vid_rect.width(),
                                                vid_rect.top() + cur_pose.pos_y * vid_rect.height(),
                                            );
                                            match self.free_text_drag_mode {
                                                OverlayDragMode::Move { grab_offset } => {
                                                    let nx = (norm_x - grab_offset.0)
                                                        .clamp(-0.5, 1.5);
                                                    let ny = (norm_y - grab_offset.1)
                                                        .clamp(-0.5, 1.5);
                                                    *px = nx;
                                                    *py = ny;
                                                    cur_pose.pos_x = nx;
                                                    cur_pose.pos_y = ny;
                                                    ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
                                                }
                                                OverlayDragMode::Resize {
                                                    orig_scale,
                                                    orig_dist_px,
                                                } => {
                                                    let cur_dist = (pos - center).length().max(2.0);
                                                    let ns = (orig_scale * (cur_dist / orig_dist_px))
                                                        .clamp(0.2, 12.0);
                                                    *sc = ns;
                                                    cur_pose.scale = ns;
                                                    ctx.set_cursor_icon(resize_cursor_for_delta(
                                                        pos - center,
                                                    ));
                                                    paint_transform_hud_badge(
                                                        &painter,
                                                        pos + Vec2::new(14.0, -14.0),
                                                        &format!("{:.2}x", ns),
                                                    );
                                                }
                                                OverlayDragMode::Rotate {
                                                    orig_rot_deg,
                                                    start_angle_rad,
                                                } => {
                                                    let cur_angle = (pos - center).angle();
                                                    let delta_deg =
                                                        (cur_angle - start_angle_rad).to_degrees();
                                                    let mut deg =
                                                        normalize_deg_signed(orig_rot_deg + delta_deg);
                                                    if shift_held {
                                                        deg = normalize_deg_signed(
                                                            (deg / 15.0).round() * 15.0,
                                                        );
                                                    }
                                                    *rot = deg;
                                                    cur_pose.rotation_deg = deg;
                                                    ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
                                                    let badge = if shift_held {
                                                        format!("{:.0}° (snap)", deg)
                                                    } else {
                                                        format!("{:.1}°", deg)
                                                    };
                                                    paint_transform_hud_badge(
                                                        &painter,
                                                        pos + Vec2::new(14.0, -14.0),
                                                        &badge,
                                                    );
                                                }
                                            }
                                            if is_timed && !kfs.is_empty() {
                                                upsert_keyframe_in(
                                                    kfs,
                                                    OverlayKeyframe {
                                                        time_secs: viewport_time,
                                                        pos_x: cur_pose.pos_x,
                                                        pos_y: cur_pose.pos_y,
                                                        scale: cur_pose.scale,
                                                        rotation_deg: cur_pose.rotation_deg,
                                                        opacity: cur_pose.opacity,
                                                    },
                                                );
                                            }
                                        }
                                    }
                                }
                            }
                        } else if drag_resp.drag_stopped() {
                            self.dragging_overlay_id = None;
                            self.dragging_free_text_id = None;
                        } else if drag_resp.clicked() {
                            ctx.memory_mut(|m| {
                                if let Some(fid) = m.focused() {
                                    m.surrender_focus(fid);
                                }
                            });
                            if let Some(ft_id) = hovered_free_text_id {
                                self.selected_free_text_id = ft_id;
                                self.side_tab = SideTab::Text;
                            } else if let Some(ov_id) = hovered_overlay_id {
                                self.selected_overlay_id = Some(ov_id);
                                self.side_tab = SideTab::Images;
                            } else if hover_pos.is_some_and(|p| vid_rect.contains(p)) {
                                self.toggle_play_pause_in_clip(ctx);
                            }
                        }

                        // Ctrl + mouse-wheel while hovering an image overlay or floating text scales freely at will
                        if ctrl_held && self.dragging_overlay_id.is_none() && self.dragging_free_text_id.is_none() {
                            let scroll_y = ctx.input(|i| i.raw_scroll_delta.y);
                            if scroll_y.abs() > 0.5 {
                                let factor = if scroll_y > 0.0 { 1.08_f32 } else { 1.0 / 1.08_f32 };
                                if let Some(ov_id) = hovered_overlay_id {
                                    if let Some(ov) = self.overlays.iter_mut().find(|o| o.id == ov_id) {
                                        let mut cur_pose = ov.evaluate_pose_at(
                                            viewport_time,
                                            self.trim_start_secs,
                                            clip_end,
                                        );
                                        let ns = (cur_pose.scale * factor).clamp(0.05, 4.0);
                                        ov.scale = ns;
                                        if !ov.keyframes.is_empty() {
                                            cur_pose.scale = ns;
                                            ov.upsert_keyframe(OverlayKeyframe {
                                                time_secs: viewport_time,
                                                pos_x: cur_pose.pos_x,
                                                pos_y: cur_pose.pos_y,
                                                scale: cur_pose.scale,
                                                rotation_deg: cur_pose.rotation_deg,
                                                opacity: cur_pose.opacity,
                                            });
                                        }
                                        self.selected_overlay_id = Some(ov_id);
                                    }
                                } else if let Some(ft_id) = hovered_free_text_id {
                                    if ft_id == 0 {
                                        let mut cur_pose = self
                                            .caption
                                            .evaluate_free_primary_pose_at(
                                                viewport_time,
                                                self.trim_start_secs,
                                                clip_end,
                                            );
                                        let ns = (cur_pose.scale * factor).clamp(0.2, 12.0);
                                        self.caption.free_size_scale = ns;
                                        if self.caption.free_primary_timed
                                            && !self.caption.free_primary_keyframes.is_empty()
                                        {
                                            cur_pose.scale = ns;
                                            upsert_keyframe_in(
                                                &mut self.caption.free_primary_keyframes,
                                                OverlayKeyframe {
                                                    time_secs: viewport_time,
                                                    pos_x: cur_pose.pos_x,
                                                    pos_y: cur_pose.pos_y,
                                                    scale: cur_pose.scale,
                                                    rotation_deg: cur_pose.rotation_deg,
                                                    opacity: cur_pose.opacity,
                                                },
                                            );
                                        }
                                    } else if let Some(it) = self.caption.extra_free_texts.iter_mut().find(|t| t.id == ft_id) {
                                        let mut cur_pose = it.evaluate_pose_at(
                                            viewport_time,
                                            self.trim_start_secs,
                                            clip_end,
                                        );
                                        let ns = (cur_pose.scale * factor).clamp(0.2, 12.0);
                                        it.size_scale = ns;
                                        if it.timed && !it.keyframes.is_empty() {
                                            cur_pose.scale = ns;
                                            upsert_keyframe_in(
                                                &mut it.keyframes,
                                                OverlayKeyframe {
                                                    time_secs: viewport_time,
                                                    pos_x: cur_pose.pos_x,
                                                    pos_y: cur_pose.pos_y,
                                                    scale: cur_pose.scale,
                                                    rotation_deg: cur_pose.rotation_deg,
                                                    opacity: cur_pose.opacity,
                                                },
                                            );
                                        }
                                    }
                                    self.selected_free_text_id = ft_id;
                                }
                            }
                            if hovered_overlay_id.is_some() || hovered_free_text_id.is_some() {
                                ctx.set_cursor_icon(egui::CursorIcon::ResizeNwSe);
                            }
                        } else if drag_resp.hovered() {
                            match free_text_hover {
                                FreeTextHover::RotateHandle(_) | FreeTextHover::Body(_) => {
                                    ctx.set_cursor_icon(egui::CursorIcon::Grab);
                                }
                                FreeTextHover::ResizeCorner(_, delta) => {
                                    ctx.set_cursor_icon(resize_cursor_for_delta(delta));
                                }
                                FreeTextHover::None => match viewport_hover {
                                    ViewportHover::RotateHandle(_) => {
                                        ctx.set_cursor_icon(egui::CursorIcon::Grab);
                                    }
                                    ViewportHover::ResizeCorner(_, delta) => {
                                        ctx.set_cursor_icon(resize_cursor_for_delta(delta));
                                    }
                                    ViewportHover::Body(_) => {
                                        ctx.set_cursor_icon(egui::CursorIcon::Grab);
                                    }
                                    ViewportHover::None => {
                                        if self.caption_preview_mode == CaptionMode::OnContent
                                            && self.caption.free_position
                                            && hover_pos.is_some_and(|p| vid_rect.contains(p))
                                        {
                                            ctx.set_cursor_icon(egui::CursorIcon::Move);
                                        }
                                    }
                                },
                            }
                        }
                    } else if !zone_pick_active && !focus_pick_active {
                        let click_resp = ui.interact(
                            outer_rect,
                            Id::new("video_viewport_click"),
                            Sense::click(),
                        );
                        if click_resp.clicked() {
                            self.toggle_play_pause_in_clip(ctx);
                        }
                    }
                } else if self.player.has_media() {
                    painter.text(
                        inner_rect.center(),
                        Align2::CENTER_CENTER,
                        "Decoding first frame...",
                        egui::FontId::proportional(15.0),
                        theme::cyan(),
                    );
                } else {
                    theme::paint_standby_hud(&painter, inner_rect);
                }

                let hovering_files = ctx.input(|i| !i.raw.hovered_files.is_empty());
                if hovering_files && !self.player.has_media() && self.segments.is_empty() {
                    painter.rect(
                        outer_rect,
                        CornerRadius::same(6),
                        theme::with_alpha(theme::cyan(), 36),
                        Stroke::new(2.0_f32, theme::cyan()),
                        egui::StrokeKind::Inside,
                    );
                    painter.text(
                        inner_rect.center(),
                        Align2::CENTER_CENTER,
                        "Drop video file to load",
                        egui::FontId::proportional(19.0),
                        theme::cyan_bright(),
                    );
                }

                // Authentic Kdenlive Project Monitor Transport Bar underneath the monitor canvas
                if is_kden {
                    ui.add_space(3.0);
                    let has_media = self.player.has_media();
                    let dur = self.player.duration_secs().max(0.0);
                    let pos = if self.scrubbing {
                        self.scrub_value
                    } else {
                        self.player.position_secs()
                    };
                    Frame::new()
                        .fill(theme::bg_panel())
                        .stroke(Stroke::new(1.0_f32, theme::border_well()))
                        .corner_radius(CornerRadius::same(2))
                        .inner_margin(Margin::symmetric(8, 3))
                        .show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 4.0;
                                ui.add_enabled_ui(has_media, |ui| {
                                    if ui
                                        .small_button("|<")
                                        .on_hover_text("Jump to Start")
                                        .clicked()
                                    {
                                        self.player.seek_to(0.0, ctx);
                                    }
                                    if ui
                                        .small_button("◀")
                                        .on_hover_text("Previous Frame (,)")
                                        .clicked()
                                    {
                                        self.player.step_frames(-1, ctx);
                                    }
                                    let play_lbl = if self.player.is_playing() {
                                        "||"
                                    } else {
                                        "▶"
                                    };
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                RichText::new(play_lbl).strong().color(Color32::WHITE),
                                            )
                                            .small()
                                            .fill(theme::cyan_fill()),
                                        )
                                        .on_hover_text("Play / Pause (Space)")
                                        .clicked()
                                    {
                                        self.toggle_play_pause_in_clip(ctx);
                                    }
                                    if ui
                                        .small_button("▶|")
                                        .on_hover_text("Next Frame (.)")
                                        .clicked()
                                    {
                                        self.player.step_frames(1, ctx);
                                    }
                                    if ui
                                        .small_button(">|")
                                        .on_hover_text("Jump to End")
                                        .clicked()
                                    {
                                        self.player.seek_to((dur - 0.02).max(0.0), ctx);
                                    }
                                    ui.separator();
                                    if ui
                                        .small_button("[")
                                        .on_hover_text("Set Zone In / Clip Start (I)")
                                        .clicked()
                                    {
                                        self.set_trim_start(pos);
                                    }
                                    if ui
                                        .small_button("]")
                                        .on_hover_text("Set Zone Out / Clip End (O)")
                                        .clicked()
                                    {
                                        self.set_trim_end(pos);
                                    }
                                });

                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    let mut vol = self.player.volume() * 100.0;
                                    ui.spacing_mut().slider_width = 64.0;
                                    if ui
                                        .add(egui::Slider::new(&mut vol, 0.0..=100.0).show_value(false))
                                        .on_hover_text(format!("Monitor Volume: {:.0}%", vol))
                                        .changed()
                                    {
                                        self.player.set_volume(vol / 100.0);
                                    }
                                    ui.label(
                                        RichText::new(format!(
                                            "{} / {}",
                                            format_timestamp(pos, true),
                                            format_timestamp(dur, true)
                                        ))
                                        .monospace()
                                        .size(11.0)
                                        .color(theme::cyan_bright()),
                                    );
                                });
                            });
                        });
                }
            });
    }

    pub(in crate::app) fn render_clip_drop_target_popup(&mut self, ctx: &egui::Context) {
        if self.is_exporting() {
            self.pending_drop_media = None;
            return;
        }
        let has_loaded_source =
            self.player.has_media() || !self.segments.is_empty() || self.active_load.is_some();
        if !has_loaded_source {
            self.pending_drop_media = None;
            return;
        }

        let screen = ctx.screen_rect();

        // Phase 2: Interactive 3-box Drop Action popup shown right after dropping media files.
        // Uses native egui hover & click (100% reliable on Wayland, X11, Windows, and macOS —
        // no OS pointer-polling bugs during Wayland/XWayland XDND grabs!).
        if let Some(pending) = self.pending_drop_media.clone() {
            enum ChosenDropAction {
                Overlay,
                AppendClip,
                InsertClip,
                Cancel,
            }
            let mut chosen: Option<ChosenDropAction> = None;

            // Keyboard shortcuts while the Drop Action popup is open
            ctx.input_mut(|i| {
                if i.consume_key(Modifiers::NONE, Key::Escape) {
                    chosen = Some(ChosenDropAction::Cancel);
                } else if i.consume_key(Modifiers::NONE, Key::Num1)
                    || i.consume_key(Modifiers::NONE, Key::Enter)
                {
                    chosen = Some(ChosenDropAction::Overlay);
                } else if i.consume_key(Modifiers::NONE, Key::Num2) {
                    chosen = Some(ChosenDropAction::AppendClip);
                } else if i.consume_key(Modifiers::NONE, Key::Num3) {
                    chosen = Some(ChosenDropAction::InsertClip);
                }
            });

            let subtitle_files = if pending.media_files.len() == 1 {
                pending.media_files[0]
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("1 media file")
                    .to_string()
            } else {
                format!("{} media files", pending.media_files.len())
            };

            egui::Area::new(egui::Id::new("clip_drop_action_modal_overlay"))
                .order(egui::Order::Foreground)
                .interactable(true)
                .fixed_pos(screen.min)
                .show(ctx, |ui| {
                    let modal_w = (screen.width() * 0.80)
                        .clamp(520.0, 940.0)
                        .min(screen.width() - 28.0);
                    let modal_h = 286.0_f32;
                    let modal_rect =
                        Rect::from_center_size(screen.center(), Vec2::new(modal_w, modal_h));

                    // Full-screen translucent scrim (click outside modal to cancel)
                    let scrim_resp = ui.allocate_rect(screen, Sense::click());
                    ui.painter().rect_filled(
                        screen,
                        CornerRadius::ZERO,
                        Color32::from_rgba_unmultiplied(6, 8, 12, 185),
                    );
                    if scrim_resp.clicked()
                        && scrim_resp
                            .interact_pointer_pos()
                            .is_some_and(|p| !modal_rect.contains(p))
                    {
                        chosen = Some(ChosenDropAction::Cancel);
                    }

                    // Modal card container
                    let painter = ui.painter();
                    painter.rect(
                        modal_rect,
                        CornerRadius::same(12),
                        theme::bg_panel(),
                        Stroke::new(2.0_f32, theme::cyan()),
                        egui::StrokeKind::Inside,
                    );
                    painter.text(
                        pos2(modal_rect.center().x, modal_rect.min.y + 26.0),
                        Align2::CENTER_CENTER,
                        "ADD DROPPED MEDIA",
                        FontId::proportional(18.0),
                        theme::cyan_bright(),
                    );
                    painter.text(
                        pos2(modal_rect.center().x, modal_rect.min.y + 49.0),
                        Align2::CENTER_CENTER,
                        format!("{subtitle_files}  •  Click an action below (or press 1 / 2 / 3)"),
                        FontId::proportional(12.0),
                        theme::text_secondary(),
                    );

                    // 3 huge truly interactive side-by-side cards
                    let pad_x = 18.0_f32;
                    let gap = 14.0_f32;
                    let cards_top = modal_rect.min.y + 70.0;
                    let cards_bottom = modal_rect.max.y - 46.0;
                    let inner_w = (modal_rect.width() - pad_x * 2.0 - gap * 2.0).max(180.0);
                    let card_w = inner_w / 3.0;

                    let overlay_card = Rect::from_min_max(
                        pos2(modal_rect.min.x + pad_x, cards_top),
                        pos2(modal_rect.min.x + pad_x + card_w, cards_bottom),
                    );
                    let add_card = Rect::from_min_max(
                        pos2(overlay_card.max.x + gap, cards_top),
                        pos2(overlay_card.max.x + gap + card_w, cards_bottom),
                    );
                    let insert_card = Rect::from_min_max(
                        pos2(add_card.max.x + gap, cards_top),
                        pos2(add_card.max.x + gap + card_w, cards_bottom),
                    );

                    let render_card = |rect: Rect,
                                           id_salt: &str,
                                           accent: Color32,
                                           hotkey: &str,
                                           title: &str,
                                           desc1: &str,
                                           desc2: &str|
                     -> bool {
                        let resp = ui.interact(rect, ui.id().with(id_salt), Sense::click());
                        let hovered = resp.hovered();
                        if hovered {
                            ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        let fill = if hovered {
                            Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 72)
                        } else {
                            theme::bg_well()
                        };
                        let stroke = Stroke::new(
                            if hovered { 3.0_f32 } else { 1.4_f32 },
                            if hovered {
                                accent
                            } else {
                                Color32::from_rgba_unmultiplied(
                                    accent.r(),
                                    accent.g(),
                                    accent.b(),
                                    125,
                                )
                            },
                        );
                        let p = ui.painter();
                        p.rect(
                            rect,
                            CornerRadius::same(10),
                            fill,
                            stroke,
                            egui::StrokeKind::Inside,
                        );
                        let cx = rect.center().x;
                        let cy = rect.center().y;
                        p.text(
                            pos2(cx, cy - 42.0),
                            Align2::CENTER_CENTER,
                            hotkey,
                            FontId::monospace(11.0),
                            if hovered { Color32::WHITE } else { accent },
                        );
                        p.text(
                            pos2(cx, cy - 12.0),
                            Align2::CENTER_CENTER,
                            title,
                            FontId::proportional(20.0),
                            if hovered {
                                Color32::WHITE
                            } else {
                                theme::text_primary()
                            },
                        );
                        p.text(
                            pos2(cx, cy + 20.0),
                            Align2::CENTER_CENTER,
                            desc1,
                            FontId::proportional(12.0),
                            if hovered {
                                Color32::from_rgb(245, 248, 252)
                            } else {
                                theme::text_secondary()
                            },
                        );
                        p.text(
                            pos2(cx, cy + 38.0),
                            Align2::CENTER_CENTER,
                            desc2,
                            FontId::proportional(11.5),
                            if hovered {
                                theme::emerald_bright()
                            } else {
                                theme::text_muted()
                            },
                        );
                        resp.clicked()
                    };

                    if render_card(
                        overlay_card,
                        "drop_card_overlay",
                        theme::cyan(),
                        "[1] LAYER",
                        "Add as Overlay",
                        "Place video, GIF, or image",
                        "on top of the current video",
                    ) {
                        chosen = Some(ChosenDropAction::Overlay);
                    }
                    if render_card(
                        add_card,
                        "drop_card_append",
                        theme::emerald(),
                        "[2] APPEND",
                        "+ Add Clip",
                        "Append after the last clip",
                        "in the timeline sequence",
                    ) {
                        chosen = Some(ChosenDropAction::AppendClip);
                    }
                    if render_card(
                        insert_card,
                        "drop_card_insert",
                        theme::amber(),
                        "[3] SPLIT & INSERT",
                        "Insert Clip",
                        "Split active clip & insert",
                        "at the current playhead",
                    ) {
                        chosen = Some(ChosenDropAction::InsertClip);
                    }

                    // Bottom cancel button
                    let cancel_rect = Rect::from_center_size(
                        pos2(modal_rect.center().x, modal_rect.max.y - 22.0),
                        Vec2::new(116.0, 26.0),
                    );
                    let cancel_resp =
                        ui.interact(cancel_rect, ui.id().with("drop_card_cancel"), Sense::click());
                    let cancel_hov = cancel_resp.hovered();
                    if cancel_hov {
                        ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    ui.painter().rect(
                        cancel_rect,
                        CornerRadius::same(5),
                        if cancel_hov {
                            theme::crimson_bg()
                        } else {
                            theme::bg_btn_idle()
                        },
                        Stroke::new(
                            1.0_f32,
                            if cancel_hov {
                                theme::crimson()
                            } else {
                                theme::border_well()
                            },
                        ),
                        egui::StrokeKind::Inside,
                    );
                    ui.painter().text(
                        cancel_rect.center(),
                        Align2::CENTER_CENTER,
                        "Cancel (Esc)",
                        FontId::proportional(11.5),
                        if cancel_hov {
                            theme::crimson_text()
                        } else {
                            theme::text_secondary()
                        },
                    );
                    if cancel_resp.clicked() {
                        chosen = Some(ChosenDropAction::Cancel);
                    }
                });

            if let Some(action) = chosen {
                self.pending_drop_media = None;
                match action {
                    ChosenDropAction::Overlay => {
                        if !pending.media_files.is_empty() {
                            self.add_image_overlay_paths(pending.media_files, ctx);
                        }
                        if !pending.audio_files.is_empty() {
                            self.add_external_audio_paths(pending.audio_files, ctx);
                        }
                    }
                    ChosenDropAction::AppendClip => {
                        if !pending.media_files.is_empty() {
                            let count = pending.media_files.len();
                            self.push_undo_now();
                            self.append_local_clip_paths(pending.media_files, ctx);
                            if !matches!(self.banner, BannerState::Error(_)) {
                                self.banner = BannerState::Success(format!(
                                    "Appended {count} clip(s) to timeline sequence."
                                ));
                            }
                        }
                        if !pending.audio_files.is_empty() {
                            self.add_external_audio_paths(pending.audio_files, ctx);
                        }
                    }
                    ChosenDropAction::InsertClip => {
                        if !pending.media_files.is_empty() {
                            self.insert_local_clip_paths_at_playhead(pending.media_files, ctx);
                        }
                        if !pending.audio_files.is_empty() {
                            self.add_external_audio_paths(pending.audio_files, ctx);
                        }
                    }
                    ChosenDropAction::Cancel => {}
                }
            }
            return;
        }

        // Phase 1: While dragging external files over the window, show a clean drop cue overlay
        let hovered_files = ctx.input(|i| i.raw.hovered_files.clone());
        if hovered_files.is_empty() {
            return;
        }
        let known_paths: Vec<&PathBuf> = hovered_files
            .iter()
            .filter_map(|f| f.path.as_ref())
            .collect();
        let audio_only = !known_paths.is_empty()
            && known_paths.iter().all(|p| {
                p.extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|ext| {
                        ["mp3", "wav", "flac", "ogg", "opus", "m4a", "aac", "wma"]
                            .iter()
                            .any(|a| a.eq_ignore_ascii_case(ext))
                    })
            });

        egui::Area::new(egui::Id::new("clip_drop_target_popup_overlay"))
            .order(egui::Order::Foreground)
            .interactable(false)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                let painter = ui.painter();
                painter.rect_filled(
                    screen,
                    CornerRadius::ZERO,
                    Color32::from_rgba_unmultiplied(6, 8, 12, 165),
                );
                let modal_w = (screen.width() * 0.62)
                    .clamp(420.0, 680.0)
                    .min(screen.width() - 32.0);
                let modal_h = 136.0_f32;
                let modal_rect =
                    Rect::from_center_size(screen.center(), Vec2::new(modal_w, modal_h));
                painter.rect(
                    modal_rect,
                    CornerRadius::same(12),
                    theme::bg_panel(),
                    Stroke::new(2.0_f32, if audio_only { theme::emerald() } else { theme::cyan() }),
                    egui::StrokeKind::Inside,
                );
                painter.text(
                    pos2(modal_rect.center().x, modal_rect.center().y - 16.0),
                    Align2::CENTER_CENTER,
                    if audio_only {
                        "DROP AUDIO TO ADD TRACK"
                    } else {
                        "DROP MEDIA HERE"
                    },
                    FontId::proportional(22.0),
                    if audio_only {
                        theme::emerald_bright()
                    } else {
                        theme::cyan_bright()
                    },
                );
                painter.text(
                    pos2(modal_rect.center().x, modal_rect.center().y + 18.0),
                    Align2::CENTER_CENTER,
                    if audio_only {
                        "Release anywhere to add as an external audio track on the timeline"
                    } else {
                        "Release anywhere to choose: Add as Overlay  •  + Add Clip  •  Insert Clip"
                    },
                    FontId::proportional(12.5),
                    theme::text_secondary(),
                );
            });
    }
}
