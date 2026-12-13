use std::collections::{HashMap, HashSet};
use std::fs;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ab_glyph::{point, Font, FontVec, GlyphId, PxScale, ScaleFont};
use image::{Rgba, RgbaImage};

const FONT_CONDENSED_BOLD: &[u8] = include_bytes!("../assets/fonts/NotoSans-CondensedBold.ttf");
const FONT_IMPACT_BLACK: &[u8] = include_bytes!("../assets/fonts/NotoSans-CondensedBlack.ttf");
const FONT_MODERN_BOLD: &[u8] = include_bytes!("../assets/fonts/NotoSans-Bold.ttf");
const FONT_CLASSIC_SERIF: &[u8] = include_bytes!("../assets/fonts/Caladea-Bold.ttf");

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CaptionMode {
    Off,
    AboveContent,
    OnContent,
}

impl CaptionMode {
    pub fn label(self) -> &'static str {
        match self {
            CaptionMode::Off => "Off",
            CaptionMode::AboveContent => "Above Video",
            CaptionMode::OnContent => "On Video",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BuiltinFont {
    CondensedBold,
    ImpactBlack,
    ModernBold,
    ClassicSerif,
}

impl BuiltinFont {
    pub const ALL: [BuiltinFont; 4] = [
        BuiltinFont::CondensedBold,
        BuiltinFont::ImpactBlack,
        BuiltinFont::ModernBold,
        BuiltinFont::ClassicSerif,
    ];

    pub fn label(self) -> &'static str {
        match self {
            BuiltinFont::CondensedBold => "Condensed Bold (Built-in)",
            BuiltinFont::ImpactBlack => "Impact Black (Built-in)",
            BuiltinFont::ModernBold => "Modern Sans Bold (Built-in)",
            BuiltinFont::ClassicSerif => "Classic Serif Bold (Built-in)",
        }
    }

    pub fn bytes(self) -> &'static [u8] {
        match self {
            BuiltinFont::CondensedBold => FONT_CONDENSED_BOLD,
            BuiltinFont::ImpactBlack => FONT_IMPACT_BLACK,
            BuiltinFont::ModernBold => FONT_MODERN_BOLD,
            BuiltinFont::ClassicSerif => FONT_CLASSIC_SERIF,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum FontChoice {
    Builtin(BuiltinFont),
    System { name: String, path: PathBuf },
}

impl FontChoice {
    pub fn label(&self) -> String {
        match self {
            FontChoice::Builtin(b) => b.label().to_string(),
            FontChoice::System { name, .. } => name.clone(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct FloatingTextItem {
    pub id: u64,
    pub text: String,
    pub pos_x: f32,        // 0.0..=1.0 normalized center X (clamped -0.25..=1.25)
    pub pos_y: f32,        // 0.0..=1.0 normalized center Y (clamped -0.25..=1.25)
    pub size_scale: f32,   // font size scale multiplier
    pub rotation_deg: f32, // clockwise degrees (-180..=180)
    pub text_color: [u8; 3],
    pub enabled: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct FloatingTextBox {
    /// `0` = primary free text (`CaptionConfig.free_text`), `> 0` = `FloatingTextItem.id`.
    pub item_id: u64,
    pub cx_norm: f32,
    pub cy_norm: f32,
    pub w_norm: f32,
    pub h_norm: f32,
    pub rotation_deg: f32,
}

#[derive(Debug, Clone)]
pub struct CaptionConfig {
    pub mode: CaptionMode,
    pub last_active_mode: CaptionMode,
    pub caption_text: String,
    pub top_text: String,
    pub bottom_text: String,
    pub free_text: String,
    pub banner_grow_height: bool,
    pub free_position: bool,
    pub pos_x: f32, // 0.0..=1.0 normalized center X on video
    pub pos_y: f32, // 0.0..=1.0 normalized center Y on video
    pub free_rotation_deg: f32,
    pub extra_free_texts: Vec<FloatingTextItem>,
    pub uppercase: bool,
    pub font: FontChoice,
    pub size_scale: f32,
    pub text_color: [u8; 3],
    pub banner_bg_color: [u8; 3],
    pub outline_enabled: bool,
    pub outline_thickness: f32,
    pub outline_color: [u8; 3],
}

impl Default for CaptionConfig {
    fn default() -> Self {
        Self {
            mode: CaptionMode::Off,
            last_active_mode: CaptionMode::AboveContent,
            caption_text: String::new(),
            top_text: String::new(),
            bottom_text: String::new(),
            free_text: String::new(),
            banner_grow_height: true,
            free_position: false,
            pos_x: 0.5,
            pos_y: 0.5,
            free_rotation_deg: 0.0,
            extra_free_texts: Vec::new(),
            uppercase: false,
            font: FontChoice::Builtin(BuiltinFont::CondensedBold),
            size_scale: 1.0,
            text_color: [16, 16, 16],
            banner_bg_color: [255, 255, 255],
            outline_enabled: false,
            outline_thickness: 1.0,
            outline_color: [0, 0, 0],
        }
    }
}

impl CaptionConfig {
    /// Apply sensible defaults when switching between AboveContent and OnContent.
    pub fn switch_mode(&mut self, new_mode: CaptionMode) {
        if self.mode == new_mode {
            return;
        }
        let prev = self.mode;
        self.mode = new_mode;

        match new_mode {
            CaptionMode::AboveContent => {
                self.last_active_mode = CaptionMode::AboveContent;
                if prev == CaptionMode::OnContent && self.caption_text.trim().is_empty() {
                    let carried = if self.free_position {
                        self.free_text.trim().to_string()
                    } else {
                        [self.top_text.trim(), self.bottom_text.trim()]
                            .into_iter()
                            .filter(|s| !s.is_empty())
                            .collect::<Vec<_>>()
                            .join("\n")
                    };
                    if !carried.is_empty() {
                        self.caption_text = carried;
                    }
                }
                self.font = FontChoice::Builtin(BuiltinFont::CondensedBold);
                self.text_color = [16, 16, 16];
                self.banner_bg_color = [255, 255, 255];
                self.outline_enabled = false;
                self.uppercase = false;
            }
            CaptionMode::OnContent => {
                self.last_active_mode = CaptionMode::OnContent;
                if prev == CaptionMode::AboveContent && !self.caption_text.trim().is_empty() {
                    if self.free_position && self.free_text.trim().is_empty() {
                        self.free_text = self.caption_text.clone();
                    } else if !self.free_position
                        && self.top_text.trim().is_empty()
                        && self.bottom_text.trim().is_empty()
                    {
                        self.top_text = self.caption_text.clone();
                    }
                }
                self.font = FontChoice::Builtin(BuiltinFont::ImpactBlack);
                self.text_color = [255, 255, 255];
                self.outline_color = [0, 0, 0];
                self.outline_enabled = true;
                self.outline_thickness = 1.0;
                self.uppercase = true;
            }
            CaptionMode::Off => {}
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.mode != CaptionMode::Off
    }

    /// Toggle text overlay ON / OFF without wiping existing text or settings.
    pub fn toggle_enabled(&mut self) {
        if self.mode == CaptionMode::Off {
            let restore = match self.last_active_mode {
                CaptionMode::Off => CaptionMode::AboveContent,
                other => other,
            };
            self.mode = restore;
        } else {
            self.last_active_mode = self.mode;
            self.mode = CaptionMode::Off;
        }
    }

    /// Toggle between Top/Bottom placement and Free Position anywhere on screen, carrying text over.
    pub fn set_free_position(&mut self, enabled: bool) {
        if self.free_position == enabled {
            return;
        }
        self.free_position = enabled;
        if enabled {
            if self.free_text.trim().is_empty() {
                let combined = [self.top_text.trim(), self.bottom_text.trim()]
                    .into_iter()
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
                    .join("\n");
                if !combined.is_empty() {
                    self.free_text = combined;
                }
            }
        } else if self.top_text.trim().is_empty()
            && self.bottom_text.trim().is_empty()
            && !self.free_text.trim().is_empty()
        {
            self.top_text = self.free_text.clone();
        }
    }

    pub fn is_active(&self) -> bool {
        match self.mode {
            CaptionMode::Off => false,
            CaptionMode::AboveContent => !self.caption_text.trim().is_empty(),
            CaptionMode::OnContent => {
                if self.free_position {
                    !self.free_text.trim().is_empty()
                        || self
                            .extra_free_texts
                            .iter()
                            .any(|it| it.enabled && !it.text.trim().is_empty())
                } else {
                    !self.top_text.trim().is_empty() || !self.bottom_text.trim().is_empty()
                }
            }
        }
    }

    /// Stable hash for dirty-checking live preview re-renders.
    pub fn render_key(&self, video_w: u32, video_h: u32) -> u64 {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.mode.hash(&mut h);
        self.caption_text.hash(&mut h);
        self.top_text.hash(&mut h);
        self.bottom_text.hash(&mut h);
        self.free_text.hash(&mut h);
        self.banner_grow_height.hash(&mut h);
        self.free_position.hash(&mut h);
        self.pos_x.to_bits().hash(&mut h);
        self.pos_y.to_bits().hash(&mut h);
        self.free_rotation_deg.to_bits().hash(&mut h);
        self.extra_free_texts.len().hash(&mut h);
        for it in &self.extra_free_texts {
            it.id.hash(&mut h);
            it.enabled.hash(&mut h);
            it.text.hash(&mut h);
            it.pos_x.to_bits().hash(&mut h);
            it.pos_y.to_bits().hash(&mut h);
            it.size_scale.to_bits().hash(&mut h);
            it.rotation_deg.to_bits().hash(&mut h);
            it.text_color.hash(&mut h);
        }
        self.uppercase.hash(&mut h);
        self.font.hash(&mut h);
        self.size_scale.to_bits().hash(&mut h);
        self.text_color.hash(&mut h);
        self.banner_bg_color.hash(&mut h);
        self.outline_enabled.hash(&mut h);
        self.outline_thickness.to_bits().hash(&mut h);
        self.outline_color.hash(&mut h);
        video_w.hash(&mut h);
        video_h.hash(&mut h);
        h.finish()
    }
}

pub struct FontCatalog {
    system_fonts: Vec<FontChoice>,
    cache: HashMap<FontChoice, Arc<FontVec>>,
}

impl FontCatalog {
    pub fn discover() -> Self {
        let system_fonts = scan_system_fonts();
        Self {
            system_fonts,
            cache: HashMap::new(),
        }
    }

    pub fn system_fonts(&self) -> &[FontChoice] {
        &self.system_fonts
    }

    pub fn resolve_font(&mut self, choice: &FontChoice) -> Arc<FontVec> {
        if let Some(cached) = self.cache.get(choice) {
            return Arc::clone(cached);
        }

        let loaded = load_font_choice(choice).unwrap_or_else(|| {
            Arc::new(
                FontVec::try_from_vec(FONT_CONDENSED_BOLD.to_vec())
                    .expect("built-in fallback font must be valid"),
            )
        });
        self.cache.insert(choice.clone(), Arc::clone(&loaded));
        loaded
    }
}

pub fn load_font_choice(choice: &FontChoice) -> Option<Arc<FontVec>> {
    match choice {
        FontChoice::Builtin(b) => FontVec::try_from_vec(b.bytes().to_vec()).ok().map(Arc::new),
        FontChoice::System { path, .. } => {
            let bytes = fs::read(path).ok()?;
            FontVec::try_from_vec(bytes).ok().map(Arc::new)
        }
    }
}

fn scan_system_fonts() -> Vec<FontChoice> {
    let mut roots = Vec::new();
    #[cfg(target_os = "linux")]
    {
        roots.push(PathBuf::from("/usr/share/fonts"));
        roots.push(PathBuf::from("/usr/local/share/fonts"));
        if let Some(home) = std::env::var_os("HOME") {
            roots.push(PathBuf::from(&home).join(".local/share/fonts"));
            roots.push(PathBuf::from(home).join(".fonts"));
        }
    }
    #[cfg(target_os = "windows")]
    {
        roots.push(PathBuf::from(r"C:\Windows\Fonts"));
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            roots.push(PathBuf::from(local).join(r"Microsoft\Windows\Fonts"));
        }
    }
    #[cfg(target_os = "macos")]
    {
        roots.push(PathBuf::from("/System/Library/Fonts"));
        roots.push(PathBuf::from("/Library/Fonts"));
        if let Some(home) = std::env::var_os("HOME") {
            roots.push(PathBuf::from(home).join("Library/Fonts"));
        }
    }

    let mut seen_names = HashSet::new();
    let mut found = Vec::new();
    for root in roots {
        collect_fonts_recursive(&root, 0, 4, &mut seen_names, &mut found);
    }
    found.sort_by_key(|f| f.label().to_ascii_lowercase());
    found
}

fn collect_fonts_recursive(
    dir: &Path,
    depth: usize,
    max_depth: usize,
    seen_names: &mut HashSet<String>,
    out: &mut Vec<FontChoice>,
) {
    if depth > max_depth || !dir.is_dir() {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_fonts_recursive(&path, depth + 1, max_depth, seen_names, out);
            continue;
        }
        let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
            continue;
        };
        if !matches!(ext.to_ascii_lowercase().as_str(), "ttf" | "otf") {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        // Skip bitmap/color emoji & symbol-only fallback fonts that don't render Latin text cleanly
        let lower = stem.to_ascii_lowercase();
        if lower.contains("emoji") || lower.contains("colrv1") || lower.contains("symbola") {
            continue;
        }
        let nice_name = stem.replace('_', " ");
        if seen_names.insert(nice_name.to_ascii_lowercase()) {
            out.push(FontChoice::System {
                name: nice_name,
                path,
            });
        }
    }
}

pub struct RenderedCaption {
    pub mode: CaptionMode,
    pub image: RgbaImage,
    pub font_px: f32,
    pub floating_boxes: Vec<FloatingTextBox>,
}

/// Compute the dynamically scaled base font pixel size for a target video resolution.
pub fn compute_dynamic_font_px(video_w: u32, video_h: u32, size_scale: f32) -> f32 {
    let w = video_w.max(64) as f32;
    let h = video_h.max(64) as f32;
    let base = (w * 0.082).min(h * 0.125).max(18.0);
    (base * size_scale.clamp(0.1, 20.0)).clamp(10.0, 1200.0)
}

/// Render the caption banner (`AboveContent`) or full-frame transparent text overlay (`OnContent`).
/// Both the live preview viewport and FFmpeg export call this exact function for 1:1 visual parity.
pub fn render_caption_image(
    config: &CaptionConfig,
    font: &FontVec,
    video_w: u32,
    video_h: u32,
) -> Option<RenderedCaption> {
    if !config.is_active() || video_w < 16 || video_h < 16 {
        return None;
    }

    let max_text_w = (video_w as f32 * 0.90).max(24.0);
    let desired_px = compute_dynamic_font_px(video_w, video_h, config.size_scale);

    match config.mode {
        CaptionMode::Off => None,
        CaptionMode::AboveContent => {
            let text = apply_case(&config.caption_text, config.uppercase);
            let (font_px, lines) = if config.banner_grow_height {
                // Grow banner height freely without auto-shrinking the chosen font size.
                let wrapped = wrap_text_break_long_words(font, desired_px, &text, max_text_w);
                (desired_px, wrapped)
            } else {
                // Keep top banner compact by auto-shrinking font to stay within ~24% of video height.
                fit_wrapped_lines(
                    font,
                    &text,
                    desired_px,
                    max_text_w,
                    Some((video_h as f32 * 0.24).max(40.0)),
                )
            };
            if lines.is_empty() {
                return None;
            }

            let stroke_px = if config.outline_enabled {
                ((font_px * 0.065 * config.outline_thickness.clamp(0.3, 2.5)).round() as i32)
                    .clamp(1, 36)
            } else {
                0
            };

            let scaled = font.as_scaled(PxScale::from(font_px));
            let ascent = scaled.ascent();
            let descent = scaled.descent();
            let line_h = (ascent - descent + scaled.line_gap()).max(font_px * 1.12);
            let pad_y = (font_px * 0.36).max(10.0) + stroke_px as f32;
            let raw_h = (pad_y * 2.0 + line_h * lines.len() as f32).ceil() as u32;
            // Ensure even height so FFmpeg yuv420p vstack never fails on odd dimensions
            let banner_h = ((raw_h + 1) & !1).max(2);

            let w = video_w as usize;
            let h = banner_h as usize;
            let mut fill_alpha = vec![0u8; w * h];

            let block_h = line_h * lines.len() as f32;
            let start_y = ((banner_h as f32 - block_h) * 0.5).max(pad_y * 0.5);

            for (idx, line) in lines.iter().enumerate() {
                let line_w = measure_line_width(font, font_px, line);
                let x = ((video_w as f32 - line_w) * 0.5).max(4.0);
                let baseline_y = start_y + idx as f32 * line_h + ascent;
                rasterize_line_into_mask(font, font_px, line, x, baseline_y, w, h, &mut fill_alpha);
            }

            let outline_alpha = if stroke_px > 0 {
                Some(dilate_alpha_disk(&fill_alpha, w, h, stroke_px))
            } else {
                None
            };

            let bg = config.banner_bg_color;
            let mut img = RgbaImage::from_pixel(video_w, banner_h, Rgba([bg[0], bg[1], bg[2], 255]));
            composite_text_onto_image(
                &mut img,
                &fill_alpha,
                outline_alpha.as_deref(),
                config.text_color,
                config.outline_color,
                true,
            );

            Some(RenderedCaption {
                mode: CaptionMode::AboveContent,
                image: img,
                font_px,
                floating_boxes: Vec::new(),
            })
        }
        CaptionMode::OnContent => {
            let w = video_w as usize;
            let h = video_h as usize;

            if config.free_position {
                let mut canvas = RgbaImage::from_pixel(video_w, video_h, Rgba([0, 0, 0, 0]));
                let mut floating_boxes = Vec::new();
                let mut primary_px = desired_px;

                // Render primary free-floating text block (id = 0)
                if !config.free_text.trim().is_empty() {
                    if let Some((fbox, px)) = render_floating_text_block(
                        &mut canvas,
                        font,
                        0,
                        &apply_case(&config.free_text, config.uppercase),
                        config.pos_x,
                        config.pos_y,
                        config.size_scale,
                        config.free_rotation_deg,
                        config.text_color,
                        config.outline_enabled,
                        config.outline_thickness,
                        config.outline_color,
                    ) {
                        primary_px = px;
                        floating_boxes.push(fbox);
                    }
                }

                // Render any additional independent free-floating text blocks
                for item in &config.extra_free_texts {
                    if !item.enabled || item.text.trim().is_empty() {
                        continue;
                    }
                    if let Some((fbox, _)) = render_floating_text_block(
                        &mut canvas,
                        font,
                        item.id,
                        &apply_case(&item.text, config.uppercase),
                        item.pos_x,
                        item.pos_y,
                        item.size_scale,
                        item.rotation_deg,
                        item.text_color,
                        config.outline_enabled,
                        config.outline_thickness,
                        config.outline_color,
                    ) {
                        floating_boxes.push(fbox);
                    }
                }

                if floating_boxes.is_empty() {
                    return None;
                }

                return Some(RenderedCaption {
                    mode: CaptionMode::OnContent,
                    image: canvas,
                    font_px: primary_px,
                    floating_boxes,
                });
            }

            let mut fill_alpha = vec![0u8; w * h];

            let top_clean = apply_case(&config.top_text, config.uppercase);
            let bottom_clean = apply_case(&config.bottom_text, config.uppercase);
            let has_top = !top_clean.trim().is_empty();
            let has_bottom = !bottom_clean.trim().is_empty();
            if !has_top && !has_bottom {
                return None;
            }

            let max_block_h = if has_top && has_bottom {
                Some(video_h as f32 * 0.43)
            } else {
                Some(video_h as f32 * 0.85)
            };

            let (top_px, top_lines) = if has_top {
                fit_wrapped_lines(font, &top_clean, desired_px, max_text_w, max_block_h)
            } else {
                (desired_px, Vec::new())
            };
            let (bottom_px, bottom_lines) = if has_bottom {
                fit_wrapped_lines(font, &bottom_clean, desired_px, max_text_w, max_block_h)
            } else {
                (desired_px, Vec::new())
            };

            let effective_px = match (has_top, has_bottom) {
                (true, true) => top_px.min(bottom_px),
                (true, false) => top_px,
                (false, true) => bottom_px,
                (false, false) => desired_px,
            };

            let stroke_px = if config.outline_enabled {
                ((effective_px * 0.075 * config.outline_thickness.clamp(0.3, 2.5)).round() as i32)
                    .clamp(1, 36)
            } else {
                0
            };

            let margin_y = (video_h as f32 * 0.035).max(8.0) + stroke_px as f32;

            if !top_lines.is_empty() {
                let scaled = font.as_scaled(PxScale::from(top_px));
                let ascent = scaled.ascent();
                let line_h = (ascent - scaled.descent() + scaled.line_gap()).max(top_px * 1.12);
                for (idx, line) in top_lines.iter().enumerate() {
                    let line_w = measure_line_width(font, top_px, line);
                    let x = ((video_w as f32 - line_w) * 0.5).max(4.0);
                    let baseline_y = margin_y + idx as f32 * line_h + ascent;
                    rasterize_line_into_mask(font, top_px, line, x, baseline_y, w, h, &mut fill_alpha);
                }
            }

            if !bottom_lines.is_empty() {
                let scaled = font.as_scaled(PxScale::from(bottom_px));
                let ascent = scaled.ascent();
                let line_h =
                    (ascent - scaled.descent() + scaled.line_gap()).max(bottom_px * 1.12);
                let block_h = line_h * bottom_lines.len() as f32;
                let start_y = (video_h as f32 - margin_y - block_h).max(margin_y);
                for (idx, line) in bottom_lines.iter().enumerate() {
                    let line_w = measure_line_width(font, bottom_px, line);
                    let x = ((video_w as f32 - line_w) * 0.5).max(4.0);
                    let baseline_y = start_y + idx as f32 * line_h + ascent;
                    rasterize_line_into_mask(
                        font,
                        bottom_px,
                        line,
                        x,
                        baseline_y,
                        w,
                        h,
                        &mut fill_alpha,
                    );
                }
            }

            let outline_alpha = if stroke_px > 0 {
                Some(dilate_alpha_disk(&fill_alpha, w, h, stroke_px))
            } else {
                None
            };

            let mut img = RgbaImage::from_pixel(video_w, video_h, Rgba([0, 0, 0, 0]));
            composite_text_onto_image(
                &mut img,
                &fill_alpha,
                outline_alpha.as_deref(),
                config.text_color,
                config.outline_color,
                false,
            );

            Some(RenderedCaption {
                mode: CaptionMode::OnContent,
                image: img,
                font_px: effective_px,
                floating_boxes: Vec::new(),
            })
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn render_floating_text_block(
    canvas: &mut RgbaImage,
    font: &FontVec,
    item_id: u64,
    text: &str,
    pos_x: f32,
    pos_y: f32,
    size_scale: f32,
    rotation_deg: f32,
    text_color: [u8; 3],
    outline_enabled: bool,
    outline_thickness: f32,
    outline_color: [u8; 3],
) -> Option<(FloatingTextBox, f32)> {
    if text.trim().is_empty() {
        return None;
    }
    let video_w = canvas.width().max(1);
    let video_h = canvas.height().max(1);
    let max_text_w = (video_w as f32 * 0.92).max(24.0);
    let desired_px = compute_dynamic_font_px(video_w, video_h, size_scale);
    let (font_px, lines) = fit_wrapped_lines(
        font,
        text,
        desired_px,
        max_text_w,
        Some(video_h as f32 * 0.92),
    );
    if lines.is_empty() {
        return None;
    }

    let stroke_px = if outline_enabled {
        ((font_px * 0.075 * outline_thickness.clamp(0.3, 2.5)).round() as i32).clamp(1, 36)
    } else {
        0
    };

    let scaled = font.as_scaled(PxScale::from(font_px));
    let ascent = scaled.ascent();
    let line_h = (ascent - scaled.descent() + scaled.line_gap()).max(font_px * 1.12);
    let block_h = line_h * lines.len() as f32;
    let max_line_w = lines
        .iter()
        .map(|l| measure_line_width(font, font_px, l))
        .fold(0.0f32, f32::max)
        .max(8.0);

    let pad = stroke_px as f32 + 6.0;
    let box_w = (max_line_w + pad * 2.0).ceil().max(8.0) as u32;
    let box_h = (block_h + pad * 2.0).ceil().max(8.0) as u32;
    let bw = box_w as usize;
    let bh = box_h as usize;

    let mut fill_alpha = vec![0u8; bw * bh];
    for (idx, line) in lines.iter().enumerate() {
        let line_w = measure_line_width(font, font_px, line);
        let x = ((box_w as f32 - line_w) * 0.5).max(0.0);
        let baseline_y = pad + idx as f32 * line_h + ascent;
        rasterize_line_into_mask(font, font_px, line, x, baseline_y, bw, bh, &mut fill_alpha);
    }

    let outline_alpha = if stroke_px > 0 {
        Some(dilate_alpha_disk(&fill_alpha, bw, bh, stroke_px))
    } else {
        None
    };

    let mut block_img = RgbaImage::from_pixel(box_w, box_h, Rgba([0, 0, 0, 0]));
    composite_text_onto_image(
        &mut block_img,
        &fill_alpha,
        outline_alpha.as_deref(),
        text_color,
        outline_color,
        false,
    );

    // True anywhere placement: map (pos_x, pos_y) directly onto canvas center coordinates
    let cx = pos_x.clamp(-0.25, 1.25) * video_w as f32;
    let cy = pos_y.clamp(-0.25, 1.25) * video_h as f32;
    let norm_rot = rotation_deg.rem_euclid(360.0);
    if norm_rot.abs() < 0.05 || (360.0 - norm_rot).abs() < 0.05 {
        let dst_x = (cx - box_w as f32 * 0.5).round() as i32;
        let dst_y = (cy - box_h as f32 * 0.5).round() as i32;
        crate::overlay::blend_rgba_over(canvas, &block_img, dst_x, dst_y, 1.0);
    } else {
        crate::overlay::blend_rgba_over_rotated(
            canvas,
            &block_img,
            cx,
            cy,
            rotation_deg.to_radians(),
            1.0,
        );
    }

    Some((
        FloatingTextBox {
            item_id,
            cx_norm: cx / video_w as f32,
            cy_norm: cy / video_h as f32,
            w_norm: box_w as f32 / video_w as f32,
            h_norm: box_h as f32 / video_h as f32,
            rotation_deg,
        },
        font_px,
    ))
}

/// Word-wrap text at a fixed `font_px` without shrinking the font, breaking extra-long words if needed.
fn wrap_text_break_long_words(
    font: &FontVec,
    font_px: f32,
    text: &str,
    max_width: f32,
) -> Vec<String> {
    let mut lines = Vec::new();

    for raw_para in text.lines() {
        let trimmed = raw_para.trim();
        if trimmed.is_empty() {
            lines.push(String::new());
            continue;
        }
        let mut current = String::new();
        for word in trimmed.split_whitespace() {
            // If a single word is wider than max_width, break it across lines by character
            if measure_line_width(font, font_px, word) > max_width {
                if !current.is_empty() {
                    lines.push(std::mem::take(&mut current));
                }
                let mut chunk = String::new();
                for ch in word.chars() {
                    let mut next = chunk.clone();
                    next.push(ch);
                    if measure_line_width(font, font_px, &next) > max_width && !chunk.is_empty() {
                        lines.push(std::mem::take(&mut chunk));
                        chunk.push(ch);
                    } else {
                        chunk = next;
                    }
                }
                if !chunk.is_empty() {
                    current = chunk;
                }
                continue;
            }

            let candidate = if current.is_empty() {
                word.to_string()
            } else {
                format!("{current} {word}")
            };
            if measure_line_width(font, font_px, &candidate) <= max_width || current.is_empty() {
                current = candidate;
            } else {
                lines.push(current);
                current = word.to_string();
            }
        }
        if !current.is_empty() {
            lines.push(current);
        }
    }

    while lines.first().is_some_and(|l| l.is_empty()) {
        lines.remove(0);
    }
    while lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop();
    }
    lines
}

fn apply_case(text: &str, uppercase: bool) -> String {
    if uppercase {
        text.to_uppercase()
    } else {
        text.to_string()
    }
}

fn measure_line_width(font: &FontVec, font_px: f32, line: &str) -> f32 {
    let scaled = font.as_scaled(PxScale::from(font_px));
    let mut width = 0.0f32;
    let mut prev: Option<GlyphId> = None;
    for ch in line.chars() {
        let gid = font.glyph_id(ch);
        if let Some(p) = prev {
            width += scaled.kern(p, gid);
        }
        width += scaled.h_advance(gid);
        prev = Some(gid);
    }
    width
}

fn wrap_text(font: &FontVec, font_px: f32, text: &str, max_width: f32) -> (Vec<String>, f32) {
    let mut lines = Vec::new();
    let mut widest = 0.0f32;

    for raw_para in text.lines() {
        let trimmed = raw_para.trim();
        if trimmed.is_empty() {
            lines.push(String::new());
            continue;
        }
        let mut current = String::new();
        for word in trimmed.split_whitespace() {
            let candidate = if current.is_empty() {
                word.to_string()
            } else {
                format!("{current} {word}")
            };
            let cand_w = measure_line_width(font, font_px, &candidate);
            if cand_w <= max_width || current.is_empty() {
                current = candidate;
            } else {
                let cur_w = measure_line_width(font, font_px, &current);
                widest = widest.max(cur_w);
                lines.push(current);
                current = word.to_string();
            }
        }
        if !current.is_empty() {
            let cur_w = measure_line_width(font, font_px, &current);
            widest = widest.max(cur_w);
            lines.push(current);
        }
    }

    // Trim leading/trailing empty lines
    while lines.first().is_some_and(|l| l.is_empty()) {
        lines.remove(0);
    }
    while lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop();
    }

    (lines, widest)
}

fn fit_wrapped_lines(
    font: &FontVec,
    text: &str,
    desired_px: f32,
    max_width: f32,
    max_height: Option<f32>,
) -> (f32, Vec<String>) {
    let mut px = desired_px;
    for _ in 0..8 {
        let (lines, widest) = wrap_text(font, px, text, max_width);
        if lines.is_empty() {
            return (px, lines);
        }
        let mut needs_shrink = false;
        let mut shrink_factor = 1.0f32;

        if widest > max_width && widest > 1.0 {
            shrink_factor = shrink_factor.min((max_width / widest) * 0.98);
            needs_shrink = true;
        }
        if let Some(max_h) = max_height {
            let scaled = font.as_scaled(PxScale::from(px));
            let line_h = (scaled.ascent() - scaled.descent() + scaled.line_gap()).max(px * 1.12);
            let total_h = line_h * lines.len() as f32;
            if total_h > max_h && total_h > 1.0 {
                shrink_factor = shrink_factor.min((max_h / total_h).sqrt().min(0.92));
                needs_shrink = true;
            }
        }

        if !needs_shrink || px <= 14.5 {
            return (px, lines);
        }
        px = (px * shrink_factor).max(14.0);
    }

    let (lines, _) = wrap_text(font, px, text, max_width);
    (px, lines)
}

#[allow(clippy::too_many_arguments)]
fn rasterize_line_into_mask(
    font: &FontVec,
    font_px: f32,
    line: &str,
    start_x: f32,
    baseline_y: f32,
    width: usize,
    height: usize,
    mask: &mut [u8],
) {
    let scaled = font.as_scaled(PxScale::from(font_px));
    let mut caret_x = start_x;
    let mut prev: Option<GlyphId> = None;

    for ch in line.chars() {
        let gid = font.glyph_id(ch);
        if let Some(p) = prev {
            caret_x += scaled.kern(p, gid);
        }
        let glyph = gid.with_scale_and_position(PxScale::from(font_px), point(caret_x, baseline_y));
        if let Some(outlined) = font.outline_glyph(glyph) {
            let bounds = outlined.px_bounds();
            let min_x = bounds.min.x.floor() as i32;
            let min_y = bounds.min.y.floor() as i32;
            outlined.draw(|gx, gy, cov| {
                let px = min_x + gx as i32;
                let py = min_y + gy as i32;
                if px >= 0 && py >= 0 && (px as usize) < width && (py as usize) < height {
                    let a = (cov.clamp(0.0, 1.0) * 255.0).round() as u8;
                    let idx = (py as usize) * width + (px as usize);
                    if a > mask[idx] {
                        mask[idx] = a;
                    }
                }
            });
        }
        caret_x += scaled.h_advance(gid);
        prev = Some(gid);
    }
}

/// Fast, smooth circular disk dilation over active mask pixels for crisp round outlines.
fn dilate_alpha_disk(src: &[u8], width: usize, height: usize, radius: i32) -> Vec<u8> {
    let mut dst = vec![0u8; src.len()];
    let r = radius.max(1);
    let r_f = r as f32;

    // Precompute circular kernel with smooth 1px antialiased rim
    let mut kernel: Vec<(i32, i32, f32)> = Vec::new();
    for dy in -r..=r {
        for dx in -r..=r {
            let dist = ((dx * dx + dy * dy) as f32).sqrt();
            if dist <= r_f + 0.5 {
                let weight = (r_f + 0.5 - dist).clamp(0.0, 1.0);
                if weight > 0.01 {
                    kernel.push((dx, dy, weight));
                }
            }
        }
    }

    let w_i = width as i32;
    let h_i = height as i32;
    for y in 0..height {
        let row_off = y * width;
        for x in 0..width {
            let val = src[row_off + x];
            if val == 0 {
                continue;
            }
            let xi = x as i32;
            let yi = y as i32;
            for &(dx, dy, weight) in &kernel {
                let nx = xi + dx;
                let ny = yi + dy;
                if nx >= 0 && ny >= 0 && nx < w_i && ny < h_i {
                    let cand = (val as f32 * weight).round() as u8;
                    let idx = (ny as usize) * width + (nx as usize);
                    if cand > dst[idx] {
                        dst[idx] = cand;
                    }
                }
            }
        }
    }

    dst
}

fn composite_text_onto_image(
    img: &mut RgbaImage,
    fill_alpha: &[u8],
    outline_alpha: Option<&[u8]>,
    text_rgb: [u8; 3],
    outline_rgb: [u8; 3],
    opaque_background: bool,
) {
    let w = img.width() as usize;
    let h = img.height() as usize;
    let raw = img.as_mut();

    for i in 0..(w * h) {
        let fa = fill_alpha[i] as f32 / 255.0;
        let oa = outline_alpha.map(|o| o[i] as f32 / 255.0).unwrap_or(0.0);
        if fa <= 0.0 && oa <= 0.0 {
            continue;
        }
        let off = i * 4;
        if opaque_background {
            let mut r = raw[off] as f32;
            let mut g = raw[off + 1] as f32;
            let mut b = raw[off + 2] as f32;
            if oa > 0.0 {
                r = outline_rgb[0] as f32 * oa + r * (1.0 - oa);
                g = outline_rgb[1] as f32 * oa + g * (1.0 - oa);
                b = outline_rgb[2] as f32 * oa + b * (1.0 - oa);
            }
            if fa > 0.0 {
                r = text_rgb[0] as f32 * fa + r * (1.0 - fa);
                g = text_rgb[1] as f32 * fa + g * (1.0 - fa);
                b = text_rgb[2] as f32 * fa + b * (1.0 - fa);
            }
            raw[off] = r.round().clamp(0.0, 255.0) as u8;
            raw[off + 1] = g.round().clamp(0.0, 255.0) as u8;
            raw[off + 2] = b.round().clamp(0.0, 255.0) as u8;
            raw[off + 3] = 255;
        } else {
            // Porter-Duff "text over outline" onto transparent canvas (straight alpha output)
            let out_a = fa + oa * (1.0 - fa);
            if out_a > 0.001 {
                let pr = text_rgb[0] as f32 * fa + outline_rgb[0] as f32 * oa * (1.0 - fa);
                let pg = text_rgb[1] as f32 * fa + outline_rgb[1] as f32 * oa * (1.0 - fa);
                let pb = text_rgb[2] as f32 * fa + outline_rgb[2] as f32 * oa * (1.0 - fa);
                raw[off] = (pr / out_a).round().clamp(0.0, 255.0) as u8;
                raw[off + 1] = (pg / out_a).round().clamp(0.0, 255.0) as u8;
                raw[off + 2] = (pb / out_a).round().clamp(0.0, 255.0) as u8;
                raw[off + 3] = (out_a * 255.0).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_above_content_banner_with_even_height_and_dynamic_scaling() {
        let mut catalog = FontCatalog::discover();
        let mut cfg = CaptionConfig::default();
        cfg.switch_mode(CaptionMode::AboveContent);
        cfg.caption_text = "When the Rust caption engine compiles on the first try".to_string();

        let font = catalog.resolve_font(&cfg.font);
        let small = render_caption_image(&cfg, &font, 480, 270).expect("small banner");
        let large = render_caption_image(&cfg, &font, 1920, 1080).expect("large banner");

        assert_eq!(small.image.width(), 480);
        assert_eq!(large.image.width(), 1920);
        assert_eq!(small.image.height() % 2, 0);
        assert_eq!(large.image.height() % 2, 0);
        assert!(large.font_px > small.font_px * 2.5);
    }

    #[test]
    fn renders_on_content_meme_with_and_without_outline() {
        let mut catalog = FontCatalog::discover();
        let mut cfg = CaptionConfig::default();
        cfg.switch_mode(CaptionMode::OnContent);
        cfg.top_text = "TOP TEXT".to_string();
        cfg.bottom_text = "BOTTOM TEXT".to_string();

        let font = catalog.resolve_font(&cfg.font);
        cfg.outline_enabled = false;
        let no_outline = render_caption_image(&cfg, &font, 640, 360).expect("no outline");
        cfg.outline_enabled = true;
        let with_outline = render_caption_image(&cfg, &font, 640, 360).expect("with outline");

        assert_eq!(with_outline.image.dimensions(), (640, 360));
        let alpha_no: usize = no_outline.image.pixels().filter(|p| p[3] > 0).count();
        let alpha_with: usize = with_outline.image.pixels().filter(|p| p[3] > 0).count();
        assert!(alpha_no > 100);
        assert!(
            alpha_with > alpha_no,
            "outline must expand opaque pixel coverage"
        );
    }

    #[test]
    fn banner_grow_toggle_and_free_position_render_distinctly() {
        let mut catalog = FontCatalog::discover();
        let mut cfg = CaptionConfig::default();
        cfg.switch_mode(CaptionMode::AboveContent);
        cfg.caption_text = "This is a much longer multi-line caption meant to test compact vs growing banner height behavior cleanly".to_string();
        cfg.size_scale = 1.4;
        let font = catalog.resolve_font(&cfg.font);

        cfg.banner_grow_height = false;
        let compact = render_caption_image(&cfg, &font, 640, 360).expect("compact banner");
        cfg.banner_grow_height = true;
        let grown = render_caption_image(&cfg, &font, 640, 360).expect("grown banner");

        assert!(
            grown.image.height() > compact.image.height(),
            "growing banner should expand taller instead of shrinking font ({} vs {})",
            grown.image.height(),
            compact.image.height()
        );
        assert!(grown.font_px > compact.font_px);

        // Free position check: placing at top-left vs bottom-right moves rendered pixels
        let mut free_cfg = CaptionConfig::default();
        free_cfg.switch_mode(CaptionMode::OnContent);
        free_cfg.set_free_position(true);
        free_cfg.free_text = "ANYWHERE".to_string();
        let free_font = catalog.resolve_font(&free_cfg.font);

        free_cfg.pos_x = 0.2;
        free_cfg.pos_y = 0.2;
        let top_left = render_caption_image(&free_cfg, &free_font, 640, 360).expect("top-left");

        free_cfg.pos_x = 0.8;
        free_cfg.pos_y = 0.8;
        let bottom_right =
            render_caption_image(&free_cfg, &free_font, 640, 360).expect("bottom-right");

        assert_ne!(top_left.image.as_raw(), bottom_right.image.as_raw());
        assert_eq!(top_left.floating_boxes.len(), 1);
        assert!((top_left.floating_boxes[0].cx_norm - 0.2).abs() < 0.02);

        // Multiple independent free-floating text blocks with distinct positions & rotation
        free_cfg.pos_x = 0.2;
        free_cfg.pos_y = 0.2;
        free_cfg.free_rotation_deg = -15.0;
        free_cfg.extra_free_texts.push(FloatingTextItem {
            id: 1,
            text: "SECOND".to_string(),
            pos_x: 0.8,
            pos_y: 0.8,
            size_scale: 1.2,
            rotation_deg: 20.0,
            text_color: [255, 220, 40],
            enabled: true,
        });
        let multi = render_caption_image(&free_cfg, &free_font, 640, 360).expect("multi floating");
        assert_eq!(multi.floating_boxes.len(), 2);
        assert_eq!(multi.floating_boxes[0].item_id, 0);
        assert_eq!(multi.floating_boxes[1].item_id, 1);
    }
}
