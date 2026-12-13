use std::path::{Path, PathBuf};
use std::sync::Arc;

use image::imageops::FilterType;
use image::{Rgba, RgbaImage};

#[derive(Debug, Clone)]
pub struct ImageOverlay {
    pub id: u64,
    pub name: String,
    pub path: PathBuf,
    pub enabled: bool,
    pub pos_x: f32,              // 0.0..=1.0 normalized center X on video
    pub pos_y: f32,              // 0.0..=1.0 normalized center Y on video
    pub scale: f32,              // width as fraction of video width (0.05..=2.0)
    pub rotation_deg: f32,       // clockwise rotation in degrees around center
    pub opacity: f32,            // 0.0..=1.0
    pub start_secs: Option<f64>, // None = visible from start of clip
    pub end_secs: Option<f64>,   // None = visible until end of clip selection
    pub image: Arc<RgbaImage>,
}

impl ImageOverlay {
    pub fn load_from_path(id: u64, path: PathBuf) -> Result<Self, String> {
        let dyn_img = image::open(&path)
            .map_err(|err| format!("Could not open image '{}': {err}", path.display()))?;
        let rgba = dyn_img.to_rgba8();
        if rgba.width() == 0 || rgba.height() == 0 {
            return Err("Image has zero dimensions.".to_string());
        }
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Overlay".to_string());
        Ok(Self {
            id,
            name,
            path,
            enabled: true,
            pos_x: 0.5,
            pos_y: 0.5,
            scale: 0.30,
            rotation_deg: 0.0,
            opacity: 1.0,
            start_secs: None,
            end_secs: None,
            image: Arc::new(rgba),
        })
    }

    pub fn has_custom_timing(&self) -> bool {
        self.start_secs.is_some() || self.end_secs.is_some()
    }

    /// Whether this image overlay should be shown at video timestamp `t_secs`,
    /// where unspecified `end_secs` defaults to `clip_end_secs`.
    pub fn is_visible_at_in_clip(&self, t_secs: f64, clip_end_secs: f64) -> bool {
        if !self.enabled || self.opacity <= 0.005 {
            return false;
        }
        if let Some(s) = self.start_secs {
            if t_secs < s - 1e-4 {
                return false;
            }
        }
        let eff_end = self
            .end_secs
            .or_else(|| (clip_end_secs > 0.0).then_some(clip_end_secs));
        if let Some(e) = eff_end {
            if t_secs > e + 1e-4 {
                return false;
            }
        }
        true
    }

    /// Whether this image overlay should be shown at video timestamp `t_secs`.
    #[allow(dead_code)]
    pub fn is_visible_at(&self, t_secs: f64) -> bool {
        self.is_visible_at_in_clip(t_secs, 0.0)
    }

    pub fn aspect(&self) -> f32 {
        self.image.width().max(1) as f32 / self.image.height().max(1) as f32
    }

    /// Compute `(left, top, width, height)` inside a canvas of `(canvas_w, canvas_h)`.
    /// Shared by both the live egui viewport and the export compositor for exact 1:1 parity.
    pub fn rect_in_canvas(&self, canvas_w: f32, canvas_h: f32) -> (f32, f32, f32, f32) {
        let draw_w = (canvas_w * self.scale.clamp(0.05, 2.5)).max(8.0);
        let draw_h = (draw_w / self.aspect().max(0.05)).max(8.0);
        let cx = self.pos_x * canvas_w;
        let cy = self.pos_y * canvas_h;
        (cx - draw_w * 0.5, cy - draw_h * 0.5, draw_w, draw_h)
    }
}

/// Composite all enabled image overlays (and optional on-video text image on top)
/// into a single transparent RGBA frame of `(canvas_w, canvas_h)`.
pub fn render_combined_overlay_frame(
    overlays: &[ImageOverlay],
    on_video_text: Option<&RgbaImage>,
    canvas_w: u32,
    canvas_h: u32,
) -> Option<RgbaImage> {
    let any_img = overlays.iter().any(|o| o.enabled && o.opacity > 0.005);
    if !any_img && on_video_text.is_none() {
        return None;
    }

    let mut canvas = RgbaImage::from_pixel(canvas_w, canvas_h, Rgba([0, 0, 0, 0]));

    for ov in overlays {
        if !ov.enabled || ov.opacity <= 0.005 {
            continue;
        }
        let (left, top, draw_w, draw_h) = ov.rect_in_canvas(canvas_w as f32, canvas_h as f32);
        let target_w = draw_w.round().max(1.0) as u32;
        let target_h = draw_h.round().max(1.0) as u32;

        let resized = if target_w == ov.image.width() && target_h == ov.image.height() {
            (*ov.image).clone()
        } else {
            image::imageops::resize(&*ov.image, target_w, target_h, FilterType::Lanczos3)
        };

        let norm_rot = ov.rotation_deg.rem_euclid(360.0);
        if norm_rot.abs() < 0.05 || (360.0 - norm_rot).abs() < 0.05 {
            blend_rgba_over(
                &mut canvas,
                &resized,
                left.round() as i32,
                top.round() as i32,
                ov.opacity.clamp(0.0, 1.0),
            );
        } else {
            let cx = left + draw_w * 0.5;
            let cy = top + draw_h * 0.5;
            blend_rgba_over_rotated(
                &mut canvas,
                &resized,
                cx,
                cy,
                ov.rotation_deg.to_radians(),
                ov.opacity.clamp(0.0, 1.0),
            );
        }
    }

    if let Some(text_img) = on_video_text {
        blend_rgba_over(&mut canvas, text_img, 0, 0, 1.0);
    }

    Some(canvas)
}

/// Porter-Duff source-over straight-alpha blend of `src` onto `dst` at `(dst_x, dst_y)`.
pub fn blend_rgba_over(
    dst: &mut RgbaImage,
    src: &RgbaImage,
    dst_x: i32,
    dst_y: i32,
    opacity: f32,
) {
    let dw = dst.width() as i32;
    let dh = dst.height() as i32;
    let sw = src.width() as i32;
    let sh = src.height() as i32;

    let x0 = dst_x.max(0);
    let y0 = dst_y.max(0);
    let x1 = (dst_x + sw).min(dw);
    let y1 = (dst_y + sh).min(dh);
    if x0 >= x1 || y0 >= y1 {
        return;
    }

    let dst_raw = dst.as_mut();
    let src_raw = src.as_raw();
    let dw_u = dw as usize;
    let sw_u = sw as usize;

    for y in y0..y1 {
        let sy = (y - dst_y) as usize;
        let dy = y as usize;
        for x in x0..x1 {
            let sx = (x - dst_x) as usize;
            let dx = x as usize;
            let s_off = (sy * sw_u + sx) * 4;
            let sa = (src_raw[s_off + 3] as f32 / 255.0) * opacity;
            if sa <= 0.001 {
                continue;
            }
            let d_off = (dy * dw_u + dx) * 4;
            let da = dst_raw[d_off + 3] as f32 / 255.0;
            let out_a = sa + da * (1.0 - sa);
            if out_a <= 0.001 {
                continue;
            }

            let sr = src_raw[s_off] as f32;
            let sg = src_raw[s_off + 1] as f32;
            let sb = src_raw[s_off + 2] as f32;

            let dr = dst_raw[d_off] as f32;
            let dg = dst_raw[d_off + 1] as f32;
            let db = dst_raw[d_off + 2] as f32;

            let out_r = (sr * sa + dr * da * (1.0 - sa)) / out_a;
            let out_g = (sg * sa + dg * da * (1.0 - sa)) / out_a;
            let out_b = (sb * sa + db * da * (1.0 - sa)) / out_a;

            dst_raw[d_off] = out_r.round().clamp(0.0, 255.0) as u8;
            dst_raw[d_off + 1] = out_g.round().clamp(0.0, 255.0) as u8;
            dst_raw[d_off + 2] = out_b.round().clamp(0.0, 255.0) as u8;
            dst_raw[d_off + 3] = (out_a * 255.0).round().clamp(0.0, 255.0) as u8;
        }
    }
}

pub fn save_overlay_png(img: &RgbaImage, path: &Path) -> Result<(), String> {
    img.save(path)
        .map_err(|err| format!("Failed saving overlay PNG: {err}"))
}

/// Bilinear-sampled rotated Porter-Duff source-over blend of `src` centered at `(cx, cy)` on `dst`.
pub fn blend_rgba_over_rotated(
    dst: &mut RgbaImage,
    src: &RgbaImage,
    cx: f32,
    cy: f32,
    angle_rad: f32,
    opacity: f32,
) {
    let sw = src.width() as f32;
    let sh = src.height() as f32;
    if sw < 1.0 || sh < 1.0 || opacity <= 0.001 {
        return;
    }

    let hw = sw * 0.5;
    let hh = sh * 0.5;
    let cos_a = angle_rad.cos();
    let sin_a = angle_rad.sin();

    // Axis-aligned bounding box of the rotated rectangle on `dst`
    let ext_x = hw * cos_a.abs() + hh * sin_a.abs();
    let ext_y = hw * sin_a.abs() + hh * cos_a.abs();
    let dw = dst.width() as i32;
    let dh = dst.height() as i32;
    let x0 = ((cx - ext_x).floor() as i32 - 1).max(0);
    let y0 = ((cy - ext_y).floor() as i32 - 1).max(0);
    let x1 = ((cx + ext_x).ceil() as i32 + 1).min(dw - 1);
    let y1 = ((cy + ext_y).ceil() as i32 + 1).min(dh - 1);
    if x0 > x1 || y0 > y1 {
        return;
    }

    let sw_i = src.width() as i32;
    let sh_i = src.height() as i32;
    let sw_u = src.width() as usize;
    let dw_u = dst.width() as usize;
    let src_raw = src.as_raw();
    let dst_raw = dst.as_mut();

    let sample_rgba = |ix: i32, iy: i32| -> [f32; 4] {
        if ix < 0 || iy < 0 || ix >= sw_i || iy >= sh_i {
            return [0.0, 0.0, 0.0, 0.0];
        }
        let off = (iy as usize * sw_u + ix as usize) * 4;
        [
            src_raw[off] as f32,
            src_raw[off + 1] as f32,
            src_raw[off + 2] as f32,
            src_raw[off + 3] as f32 / 255.0,
        ]
    };

    for y in y0..=y1 {
        let dy = (y as f32 + 0.5) - cy;
        for x in x0..=x1 {
            let dx = (x as f32 + 0.5) - cx;
            // Inverse rotate back into source coordinates
            let sx = dx * cos_a + dy * sin_a + hw - 0.5;
            let sy = -dx * sin_a + dy * cos_a + hh - 0.5;
            if sx < -1.0 || sy < -1.0 || sx >= sw || sy >= sh {
                continue;
            }

            let ix = sx.floor() as i32;
            let iy = sy.floor() as i32;
            let fx = sx - ix as f32;
            let fy = sy - iy as f32;

            let p00 = sample_rgba(ix, iy);
            let p10 = sample_rgba(ix + 1, iy);
            let p01 = sample_rgba(ix, iy + 1);
            let p11 = sample_rgba(ix + 1, iy + 1);

            let w00 = (1.0 - fx) * (1.0 - fy);
            let w10 = fx * (1.0 - fy);
            let w01 = (1.0 - fx) * fy;
            let w11 = fx * fy;

            // Premultiplied bilinear interpolation prevents dark fringe artifacts on transparent edges
            let sa_raw = p00[3] * w00 + p10[3] * w10 + p01[3] * w01 + p11[3] * w11;
            let sa = sa_raw * opacity;
            if sa <= 0.001 {
                continue;
            }

            let pr = p00[0] * p00[3] * w00
                + p10[0] * p10[3] * w10
                + p01[0] * p01[3] * w01
                + p11[0] * p11[3] * w11;
            let pg = p00[1] * p00[3] * w00
                + p10[1] * p10[3] * w10
                + p01[1] * p01[3] * w01
                + p11[1] * p11[3] * w11;
            let pb = p00[2] * p00[3] * w00
                + p10[2] * p10[3] * w10
                + p01[2] * p01[3] * w01
                + p11[2] * p11[3] * w11;

            let inv_a = if sa_raw > 1e-5 { 1.0 / sa_raw } else { 0.0 };
            let sr = pr * inv_a;
            let sg = pg * inv_a;
            let sb = pb * inv_a;

            let d_off = (y as usize * dw_u + x as usize) * 4;
            let da = dst_raw[d_off + 3] as f32 / 255.0;
            let out_a = sa + da * (1.0 - sa);
            if out_a <= 0.001 {
                continue;
            }

            let dr = dst_raw[d_off] as f32;
            let dg = dst_raw[d_off + 1] as f32;
            let db = dst_raw[d_off + 2] as f32;

            dst_raw[d_off] = ((sr * sa + dr * da * (1.0 - sa)) / out_a)
                .round()
                .clamp(0.0, 255.0) as u8;
            dst_raw[d_off + 1] = ((sg * sa + dg * da * (1.0 - sa)) / out_a)
                .round()
                .clamp(0.0, 255.0) as u8;
            dst_raw[d_off + 2] = ((sb * sa + db * da * (1.0 - sa)) / out_a)
                .round()
                .clamp(0.0, 255.0) as u8;
            dst_raw[d_off + 3] = (out_a * 255.0).round().clamp(0.0, 255.0) as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn composites_multiple_overlays_at_distinct_positions_and_opacity() {
        let red = RgbaImage::from_pixel(40, 40, Rgba([255, 0, 0, 255]));
        let blue = RgbaImage::from_pixel(40, 40, Rgba([0, 0, 255, 255]));

        let ov1 = ImageOverlay {
            id: 1,
            name: "red.png".to_string(),
            path: PathBuf::from("red.png"),
            enabled: true,
            pos_x: 0.25,
            pos_y: 0.5,
            scale: 0.25,
            rotation_deg: 0.0,
            opacity: 1.0,
            start_secs: None,
            end_secs: None,
            image: Arc::new(red),
        };
        let ov2 = ImageOverlay {
            id: 2,
            name: "blue.png".to_string(),
            path: PathBuf::from("blue.png"),
            enabled: true,
            pos_x: 0.75,
            pos_y: 0.5,
            scale: 0.25,
            rotation_deg: 0.0,
            opacity: 0.5,
            start_secs: Some(1.0),
            end_secs: Some(3.0),
            image: Arc::new(blue),
        };
        assert!(ov1.is_visible_at(0.0));
        assert!(ov1.is_visible_at_in_clip(4.0, 5.0));
        assert!(!ov1.is_visible_at_in_clip(6.0, 5.0));
        assert!(ov1.is_visible_at_in_clip(6.0, 8.0));
        assert!(!ov2.is_visible_at(0.5));
        assert!(ov2.is_visible_at(1.5));
        assert!(!ov2.is_visible_at(3.5));

        // Verify 90-degree rotation transforms horizontal 60x10 bar into vertical 10x60 bar
        let bar = RgbaImage::from_pixel(60, 10, Rgba([0, 255, 0, 255]));
        let rot_ov = ImageOverlay {
            id: 3,
            name: "bar.png".to_string(),
            path: PathBuf::from("bar.png"),
            enabled: true,
            pos_x: 0.5,
            pos_y: 0.5,
            scale: 0.6,
            rotation_deg: 90.0,
            opacity: 1.0,
            start_secs: None,
            end_secs: None,
            image: Arc::new(bar),
        };
        let rot_frame = render_combined_overlay_frame(&[rot_ov], None, 100, 100).expect("rot");
        assert!(rot_frame.get_pixel(50, 28)[1] > 200, "top of rotated vertical bar should be green");
        assert_eq!(rot_frame.get_pixel(28, 50)[3], 0, "left side outside rotated bar should be transparent");

        let combined =
            render_combined_overlay_frame(&[ov1, ov2], None, 200, 100).expect("combined frame");
        assert_eq!(combined.dimensions(), (200, 100));

        // Left region has solid red
        let p_left = combined.get_pixel(50, 50);
        assert_eq!(p_left[0], 255);
        assert_eq!(p_left[3], 255);

        // Right region has semi-transparent blue
        let p_right = combined.get_pixel(150, 50);
        assert_eq!(p_right[2], 255);
        assert!(p_right[3] > 110 && p_right[3] < 145);

        // Center gap remains transparent
        assert_eq!(combined.get_pixel(100, 50)[3], 0);
    }
}
