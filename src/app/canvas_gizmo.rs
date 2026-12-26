use super::*;

pub(super) fn paint_transparency_checkerboard(painter: &egui::Painter, rect: egui::Rect, cell: f32) {
    let cell = cell.max(2.0);
    let ctx = painter.ctx();
    let tex_id = Id::new("clipatron_checkerboard_2x2_tex");
    let tex: TextureHandle = ctx
        .data_mut(|d| d.get_temp::<TextureHandle>(tex_id))
        .unwrap_or_else(|| {
            let dark = Color32::from_rgb(20, 24, 34);
            let light = Color32::from_rgb(36, 42, 56);
            let cimg = ColorImage {
                size: [2, 2],
                pixels: vec![dark, light, light, dark],
            };
            let handle = ctx.load_texture(
                "clipatron_checkerboard_2x2",
                cimg,
                TextureOptions::NEAREST_REPEAT,
            );
            ctx.data_mut(|d| d.insert_temp(tex_id, handle.clone()));
            handle
        });
    let uv = egui::Rect::from_min_max(
        egui::pos2(0.0, 0.0),
        egui::pos2(rect.width() / (cell * 2.0), rect.height() / (cell * 2.0)),
    );
    painter.image(tex.id(), rect, uv, Color32::WHITE);
}

pub(super) fn paint_trim_crop_overlay(painter: &egui::Painter, img_rect: egui::Rect, crop: AlphaCropBox) {
    if crop.src_w == 0 || crop.src_h == 0 || !crop.is_trimmed() {
        return;
    }
    let sx = img_rect.width() / crop.src_w as f32;
    let sy = img_rect.height() / crop.src_h as f32;
    let crop_rect = egui::Rect::from_min_size(
        egui::pos2(
            img_rect.min.x + crop.x as f32 * sx,
            img_rect.min.y + crop.y as f32 * sy,
        ),
        Vec2::new(crop.w as f32 * sx, crop.h as f32 * sy),
    );
    painter.rect_stroke(
        crop_rect,
        CornerRadius::ZERO,
        Stroke::new(1.5_f32, theme::emerald_bright()),
        egui::StrokeKind::Inside,
    );
}

pub(super) fn unique_path_in_dir(dir: &Path, filename: &str) -> PathBuf {
    let base = dir.join(filename);
    if !base.exists() {
        return base;
    }
    let stem = base
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "output".to_string());
    let ext = base
        .extension()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    for n in 1..=9999 {
        let candidate = if ext.is_empty() {
            dir.join(format!("{stem}_{n}"))
        } else {
            dir.join(format!("{stem}_{n}.{ext}"))
        };
        if !candidate.exists() {
            return candidate;
        }
    }
    base
}

pub(super) fn nice_timeline_step(view_dur: f64, width_px: f32) -> f64 {
    let target_ticks = (width_px / 82.0).clamp(3.0, 20.0) as f64;
    let raw = (view_dur / target_ticks).max(0.01);
    const CANDIDATES: &[f64] = &[
        0.05, 0.1, 0.25, 0.5, 1.0, 2.0, 5.0, 10.0, 15.0, 30.0, 60.0, 120.0, 300.0, 600.0, 1200.0,
        1800.0, 3600.0,
    ];
    for &c in CANDIDATES {
        if c >= raw {
            return c;
        }
    }
    3600.0
}

pub(super) fn truncate_middle(s: &str, max_chars: usize) -> String {
    let count = s.chars().count();
    if count <= max_chars || max_chars < 6 {
        return s.to_string();
    }
    let keep_head = (max_chars - 1) / 2;
    let keep_tail = max_chars - 1 - keep_head;
    let head: String = s.chars().take(keep_head).collect();
    let tail: String = s.chars().skip(count - keep_tail).collect();
    format!("{head}…{tail}")
}

pub(super) fn run_file_dialog<T, F>(ctx: &egui::Context, f: F) -> mpsc::Receiver<T>
where
    T: Send + 'static,
    F: FnOnce() -> T + Send + 'static,
{
    let (tx, rx) = mpsc::channel();
    #[cfg(target_os = "macos")]
    {
        // AppKit file panels must run on the main thread on macOS.
        let result = f();
        let _ = tx.send(result);
        ctx.request_repaint();
    }
    #[cfg(not(target_os = "macos"))]
    {
        let ctx_clone = ctx.clone();
        thread::spawn(move || {
            let result = f();
            let _ = tx.send(result);
            ctx_clone.request_repaint();
        });
    }
    rx
}

pub(super) fn snap_to_exact_frame(secs: f64, fps: f64) -> f64 {
    let fps = if fps.is_finite() && fps > 0.1 {
        fps
    } else {
        30.0
    };
    ((secs.max(0.0) * fps).round() / fps).max(0.0)
}

pub(super) fn normalize_deg_signed(deg: f32) -> f32 {
    let mut d = ((deg + 180.0).rem_euclid(360.0)) - 180.0;
    if d <= -180.0 {
        d += 360.0;
    }
    if d.abs() < 1e-4 {
        0.0
    } else {
        d
    }
}

pub(super) fn rotate_vec2(v: Vec2, rad: f32) -> Vec2 {
    let (s, c) = rad.sin_cos();
    Vec2::new(v.x * c - v.y * s, v.x * s + v.y * c)
}

pub(super) fn overlay_rotated_corners(rect: egui::Rect, rotation_deg: f32) -> [egui::Pos2; 4] {
    let center = rect.center();
    let rad = rotation_deg.to_radians();
    let hw = rect.width() * 0.5;
    let hh = rect.height() * 0.5;
    let local = [
        Vec2::new(-hw, -hh),
        Vec2::new(hw, -hh),
        Vec2::new(hw, hh),
        Vec2::new(-hw, hh),
    ];
    [
        center + rotate_vec2(local[0], rad),
        center + rotate_vec2(local[1], rad),
        center + rotate_vec2(local[2], rad),
        center + rotate_vec2(local[3], rad),
    ]
}

pub(super) fn overlay_rotate_handle_pos(rect: egui::Rect, rotation_deg: f32, stem_px: f32) -> egui::Pos2 {
    let center = rect.center();
    let rad = rotation_deg.to_radians();
    let top_off = Vec2::new(0.0, -(rect.height() * 0.5 + stem_px));
    center + rotate_vec2(top_off, rad)
}

pub(super) fn point_in_rotated_rect(pt: egui::Pos2, rect: egui::Rect, rotation_deg: f32) -> bool {
    let local = rotate_vec2(pt - rect.center(), -rotation_deg.to_radians());
    local.x.abs() <= rect.width() * 0.5 && local.y.abs() <= rect.height() * 0.5
}

pub(super) fn paint_rotated_image(
    painter: &egui::Painter,
    tex_id: egui::TextureId,
    rect: egui::Rect,
    rotation_deg: f32,
    tint: Color32,
) {
    if rotation_deg.abs() < 0.01 {
        let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
        painter.image(tex_id, rect, uv, tint);
        return;
    }
    let corners = overlay_rotated_corners(rect, rotation_deg);
    let uvs = [
        egui::pos2(0.0, 0.0),
        egui::pos2(1.0, 0.0),
        egui::pos2(1.0, 1.0),
        egui::pos2(0.0, 1.0),
    ];
    let mut mesh = egui::Mesh::with_texture(tex_id);
    for i in 0..4 {
        mesh.vertices.push(egui::epaint::Vertex {
            pos: corners[i],
            uv: uvs[i],
            color: tint,
        });
    }
    mesh.indices.extend_from_slice(&[0, 1, 2, 0, 2, 3]);
    painter.add(egui::Shape::mesh(mesh));
}

#[allow(clippy::too_many_arguments)]
pub(super) fn paint_overlay_transform_gizmo(
    painter: &egui::Painter,
    rect: egui::Rect,
    rotation_deg: f32,
    show_handles: bool,
    stroke_col: Color32,
    stem_px: f32,
    corner_r: f32,
    rot_r: f32,
) {
    let corners = overlay_rotated_corners(rect, rotation_deg);
    let outline = Stroke::new(1.5_f32, stroke_col);
    for i in 0..4 {
        painter.line_segment([corners[i], corners[(i + 1) % 4]], outline);
    }
    if !show_handles {
        return;
    }

    // Top-center stem + rotate handle
    let top_mid = egui::pos2(
        (corners[0].x + corners[1].x) * 0.5,
        (corners[0].y + corners[1].y) * 0.5,
    );
    let rot_pos = overlay_rotate_handle_pos(rect, rotation_deg, stem_px);
    painter.line_segment([top_mid, rot_pos], Stroke::new(1.4_f32, stroke_col));
    painter.circle(
        rot_pos,
        rot_r,
        theme::bg_panel(),
        Stroke::new(1.6_f32, theme::cyan_bright()),
    );
    painter.circle_filled(rot_pos, (rot_r * 0.35).max(1.5), theme::cyan_bright());

    // 4 corner resize handles
    for c in corners {
        let hrect = egui::Rect::from_center_size(c, Vec2::splat(corner_r * 2.0));
        painter.rect(
            hrect,
            CornerRadius::same(2),
            theme::bg_panel(),
            Stroke::new(1.6_f32, stroke_col),
            egui::StrokeKind::Inside,
        );
    }
}

pub(super) fn resize_cursor_for_delta(delta: Vec2) -> egui::CursorIcon {
    let deg = delta.angle().to_degrees().rem_euclid(180.0);
    if !(22.5..157.5).contains(&deg) {
        egui::CursorIcon::ResizeHorizontal
    } else if deg < 67.5 {
        egui::CursorIcon::ResizeNwSe
    } else if deg < 112.5 {
        egui::CursorIcon::ResizeVertical
    } else {
        egui::CursorIcon::ResizeNeSw
    }
}

pub(super) fn paint_transform_hud_badge(painter: &egui::Painter, pos: egui::Pos2, text: &str) {
    let font = egui::FontId::monospace(10.5);
    let galley = painter.layout_no_wrap(text.to_string(), font, theme::cyan_bright());
    let pad = Vec2::new(6.0, 3.0);
    let bg_rect = egui::Rect::from_min_size(pos, galley.size() + pad * 2.0);
    painter.rect(
        bg_rect,
        CornerRadius::same(3),
        Color32::from_rgba_unmultiplied(9, 14, 24, 232),
        Stroke::new(1.0_f32, theme::cyan()),
        egui::StrokeKind::Inside,
    );
    painter.galley(bg_rect.min + pad, galley, theme::cyan_bright());
}

/// Paint an interactive edge-pinned grab pill inside `bounds` pointing toward an off-frame item
/// at `target_center`, returning the pill's screen rect for hover/drag hit-testing.
pub(super) fn paint_offscreen_edge_pill(
    painter: &egui::Painter,
    target_center: egui::Pos2,
    bounds: egui::Rect,
    label: &str,
    accent: Color32,
) -> egui::Rect {
    let font = egui::FontId::monospace(10.0);
    let galley = painter.layout_no_wrap(label.to_string(), font, Color32::WHITE);
    let pad = Vec2::new(7.0, 3.5);
    let size = galley.size() + pad * 2.0;
    let half = size * 0.5;
    let cx = target_center
        .x
        .clamp(bounds.left() + half.x + 2.0, bounds.right() - half.x - 2.0);
    let cy = target_center
        .y
        .clamp(bounds.top() + half.y + 2.0, bounds.bottom() - half.y - 2.0);
    let pill = egui::Rect::from_center_size(egui::pos2(cx, cy), size);
    painter.rect(
        pill,
        CornerRadius::same(10),
        Color32::from_rgba_unmultiplied(12, 18, 32, 240),
        Stroke::new(1.5_f32, accent),
        egui::StrokeKind::Inside,
    );
    painter.galley(pill.min + pad, galley, Color32::WHITE);
    pill
}
