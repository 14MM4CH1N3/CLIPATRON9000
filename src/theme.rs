use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Frame, Margin, Pos2, Rect, Stroke, Vec2,
};

// Core 2010s MLG Pro Circuit Red / Blue dark broadcast palette
pub const BG_VOID: Color32 = Color32::from_rgb(9, 11, 16);
pub const BG_PANEL: Color32 = Color32::from_rgb(17, 21, 30);
pub const BG_WELL: Color32 = Color32::from_rgb(12, 16, 24);
pub const BG_MONITOR: Color32 = Color32::from_rgb(5, 7, 11);
pub const BG_BTN_IDLE: Color32 = Color32::from_rgb(23, 30, 44);

pub const BORDER_DECK: Color32 = Color32::from_rgb(42, 56, 82);
pub const BORDER_WELL: Color32 = Color32::from_rgb(32, 44, 66);

// Team Blue (primary MLG broadcast accent)
pub const CYAN: Color32 = Color32::from_rgb(24, 144, 255);
pub const CYAN_BRIGHT: Color32 = Color32::from_rgb(102, 184, 255);
pub const CYAN_FILL: Color32 = Color32::from_rgb(0, 91, 181);
pub const CYAN_DIM_BG: Color32 = Color32::from_rgb(11, 34, 61);

// Team Red (secondary MLG broadcast accent)
pub const VIOLET: Color32 = Color32::from_rgb(229, 25, 55);
pub const VIOLET_DIM_BG: Color32 = Color32::from_rgb(56, 13, 22);

// Tactical Green (active/ready accent)
pub const EMERALD: Color32 = Color32::from_rgb(24, 212, 123);
pub const EMERALD_BRIGHT: Color32 = Color32::from_rgb(156, 245, 200);
pub const EMERALD_FILL: Color32 = Color32::from_rgb(12, 66, 40);
pub const EMERALD_BTN: Color32 = Color32::from_rgb(14, 136, 78);

// Tournament Gold (markers / warnings / speed)
pub const AMBER: Color32 = Color32::from_rgb(255, 184, 28);

// Alert Red / Crimson
pub const CRIMSON: Color32 = Color32::from_rgb(255, 46, 76);
pub const CRIMSON_FILL: Color32 = Color32::from_rgb(184, 16, 42);
pub const CRIMSON_BG: Color32 = Color32::from_rgb(54, 13, 21);
pub const CRIMSON_TEXT: Color32 = Color32::from_rgb(255, 190, 200);

pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(242, 245, 250);
pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(160, 176, 200);
pub const TEXT_MUTED: Color32 = Color32::from_rgb(99, 115, 139);

pub fn deck_frame() -> Frame {
    Frame::new()
        .fill(BG_PANEL)
        .stroke(Stroke::new(1.0_f32, BORDER_DECK))
        .corner_radius(CornerRadius::same(6))
}

pub fn well_frame() -> Frame {
    Frame::new()
        .fill(BG_WELL)
        .stroke(Stroke::new(1.0_f32, BORDER_WELL))
        .corner_radius(CornerRadius::same(5))
        .inner_margin(Margin::same(8))
}

pub fn telemetry_badge_frame() -> Frame {
    Frame::new()
        .fill(BG_WELL)
        .stroke(Stroke::new(1.0_f32, Color32::from_rgb(22, 54, 82)))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(Margin::symmetric(8, 5))
}

pub fn section_heading(title: &str) -> egui::RichText {
    egui::RichText::new(title)
        .strong()
        .size(12.0)
        .color(CYAN)
}

pub const FONT_NOTO_SANS_BOLD: &[u8] = include_bytes!("../assets/fonts/NotoSans-Bold.ttf");
pub const FONT_NOTO_SYMBOLS: &[u8] = include_bytes!("../assets/fonts/NotoSansSymbols-Regular.ttf");
pub const FONT_NOTO_SYMBOLS2: &[u8] = include_bytes!("../assets/fonts/NotoSansSymbols2-Regular.ttf");
pub const FONT_NOTO_MATH: &[u8] = include_bytes!("../assets/fonts/NotoSansMath-Regular.ttf");
pub const FONT_CJK_FALLBACK: &[u8] = include_bytes!("../assets/fonts/DroidSansFallbackFull.ttf");
pub const FONT_KOREAN_FALLBACK: &[u8] = include_bytes!("../assets/fonts/NanumGothic-Regular.ttf");
pub const FONT_NOTO_ARABIC: &[u8] = include_bytes!("../assets/fonts/NotoSansArabic-Regular.ttf");
pub const FONT_NOTO_HEBREW: &[u8] = include_bytes!("../assets/fonts/NotoSansHebrew-Regular.ttf");
pub const FONT_NOTO_DEVANAGARI: &[u8] =
    include_bytes!("../assets/fonts/NotoSansDevanagari-Regular.ttf");
pub const FONT_NOTO_BENGALI: &[u8] = include_bytes!("../assets/fonts/NotoSansBengali-Regular.ttf");
pub const FONT_NOTO_THAI: &[u8] = include_bytes!("../assets/fonts/NotoSansThai-Regular.ttf");
pub const FONT_NOTO_TAMIL: &[u8] = include_bytes!("../assets/fonts/NotoSansTamil-Regular.ttf");
pub const FONT_NOTO_TELUGU: &[u8] = include_bytes!("../assets/fonts/NotoSansTelugu-Regular.ttf");
pub const FONT_NOTO_KANNADA: &[u8] = include_bytes!("../assets/fonts/NotoSansKannada-Regular.ttf");
pub const FONT_NOTO_GUJARATI: &[u8] = include_bytes!("../assets/fonts/NotoSansGujarati-Regular.ttf");
pub const FONT_NOTO_GURMUKHI: &[u8] = include_bytes!("../assets/fonts/NotoSansGurmukhi-Regular.ttf");
pub const FONT_NOTO_ORIYA: &[u8] = include_bytes!("../assets/fonts/NotoSansOriya-Regular.ttf");
pub const FONT_NOTO_MALAYALAM: &[u8] =
    include_bytes!("../assets/fonts/NotoSansMalayalam-Regular.ttf");
pub const FONT_NOTO_SINHALA: &[u8] = include_bytes!("../assets/fonts/NotoSansSinhala-Regular.ttf");
pub const FONT_NOTO_KHMER: &[u8] = include_bytes!("../assets/fonts/NotoSansKhmer-Regular.ttf");
pub const FONT_NOTO_LAO: &[u8] = include_bytes!("../assets/fonts/NotoSansLao-Regular.ttf");
pub const FONT_PADAUK_MYANMAR: &[u8] = include_bytes!("../assets/fonts/Padauk-Regular.ttf");
pub const FONT_NOTO_GEORGIAN: &[u8] = include_bytes!("../assets/fonts/NotoSansGeorgian-Regular.ttf");
pub const FONT_NOTO_ARMENIAN: &[u8] = include_bytes!("../assets/fonts/NotoSansArmenian-Regular.ttf");
pub const FONT_NOTO_ETHIOPIC: &[u8] = include_bytes!("../assets/fonts/NotoSansEthiopic-Regular.ttf");
pub const FONT_NOTO_EMOJI: &[u8] = include_bytes!("../assets/fonts/NotoEmoji-Regular.ttf");

/// Complete ordered multilingual, symbol, math, and emoji fallback font chain shared by both
/// the egui UI and the video text/caption renderer so no character ever falls back to a tofu square.
pub const MULTILINGUAL_FALLBACK_FONTS: &[(&str, &[u8])] = &[
    ("noto_sans", FONT_NOTO_SANS_BOLD),
    ("noto_symbols", FONT_NOTO_SYMBOLS),
    ("noto_symbols2", FONT_NOTO_SYMBOLS2),
    ("noto_math", FONT_NOTO_MATH),
    ("cjk_fallback", FONT_CJK_FALLBACK),
    ("korean_fallback", FONT_KOREAN_FALLBACK),
    ("noto_arabic", FONT_NOTO_ARABIC),
    ("noto_hebrew", FONT_NOTO_HEBREW),
    ("noto_devanagari", FONT_NOTO_DEVANAGARI),
    ("noto_bengali", FONT_NOTO_BENGALI),
    ("noto_thai", FONT_NOTO_THAI),
    ("noto_tamil", FONT_NOTO_TAMIL),
    ("noto_telugu", FONT_NOTO_TELUGU),
    ("noto_kannada", FONT_NOTO_KANNADA),
    ("noto_gujarati", FONT_NOTO_GUJARATI),
    ("noto_gurmukhi", FONT_NOTO_GURMUKHI),
    ("noto_oriya", FONT_NOTO_ORIYA),
    ("noto_malayalam", FONT_NOTO_MALAYALAM),
    ("noto_sinhala", FONT_NOTO_SINHALA),
    ("noto_khmer", FONT_NOTO_KHMER),
    ("noto_lao", FONT_NOTO_LAO),
    ("padauk_myanmar", FONT_PADAUK_MYANMAR),
    ("noto_georgian", FONT_NOTO_GEORGIAN),
    ("noto_armenian", FONT_NOTO_ARMENIAN),
    ("noto_ethiopic", FONT_NOTO_ETHIOPIC),
    ("noto_emoji", FONT_NOTO_EMOJI),
];

/// Build egui `FontDefinitions` with full embedded multilingual (Latin-Ext, Cyrillic, Greek,
/// Vietnamese, CJK, Korean, Arabic, Hebrew, Indic, SE Asian, Georgian, Armenian, Ethiopic),
/// Unicode Symbol (1 + 2), Math, and Emoji fallback fonts placed right after the primary UI fonts
/// so neither UI glyphs nor international filenames/text ever render as missing-glyph squares.
pub fn build_ui_font_definitions() -> egui::FontDefinitions {
    let mut fonts = egui::FontDefinitions::default();
    for &(name, bytes) in MULTILINGUAL_FALLBACK_FONTS {
        fonts.font_data.insert(
            name.to_owned(),
            std::sync::Arc::new(egui::FontData::from_static(bytes)),
        );
    }
    let insert_fallbacks = |fam: &mut Vec<String>| {
        // Insert right before egui's subsetted NotoEmoji-Regular / emoji-icon-font so our complete
        // multilingual, symbols, math, and full Noto Emoji fonts take precedence over partial subsets.
        let pos = fam
            .iter()
            .position(|name| name == "NotoEmoji-Regular" || name == "emoji-icon-font")
            .unwrap_or(fam.len());
        for &(name, _) in MULTILINGUAL_FALLBACK_FONTS.iter().rev() {
            fam.insert(pos, name.to_owned());
        }
    };
    if let Some(fam) = fonts.families.get_mut(&egui::FontFamily::Proportional) {
        insert_fallbacks(fam);
    }
    if let Some(fam) = fonts.families.get_mut(&egui::FontFamily::Monospace) {
        insert_fallbacks(fam);
    }
    fonts
}

/// Install embedded Unicode Symbol & Emoji fallback fonts into egui so UI glyphs and emojis
/// never render as empty square boxes on any OS.
pub fn install_ui_fallback_fonts(ctx: &egui::Context) {
    ctx.set_fonts(build_ui_font_definitions());
}

/// Apply the CLIPATRON9000 cyber-deck visuals to the egui context.
pub fn apply_futuristic_theme(ctx: &egui::Context) {
    install_ui_fallback_fonts(ctx);
    let mut visuals = egui::Visuals::dark();

    visuals.window_fill = BG_PANEL;
    visuals.panel_fill = BG_VOID;
    visuals.faint_bg_color = BG_WELL;
    visuals.extreme_bg_color = BG_WELL;
    visuals.code_bg_color = BG_WELL;

    visuals.window_stroke = Stroke::new(1.0_f32, BORDER_DECK);
    visuals.window_corner_radius = CornerRadius::same(6);
    visuals.menu_corner_radius = CornerRadius::same(5);

    visuals.override_text_color = None;
    visuals.hyperlink_color = CYAN;
    visuals.warn_fg_color = AMBER;
    visuals.error_fg_color = CRIMSON;

    visuals.selection.bg_fill = Color32::from_rgb(0, 91, 181);
    visuals.selection.stroke = Stroke::new(1.0_f32, CYAN_BRIGHT);

    // Non-interactive surfaces (labels, separators, and base for muted hint/placeholder text)
    visuals.widgets.noninteractive.bg_fill = BG_PANEL;
    visuals.widgets.noninteractive.weak_bg_fill = BG_WELL;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER_WELL);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(186, 200, 222));
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(3);

    // Inactive buttons / inputs / sliders
    visuals.widgets.inactive.bg_fill = BG_BTN_IDLE;
    visuals.widgets.inactive.weak_bg_fill = BG_BTN_IDLE;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(44, 58, 86));
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(3);

    // Hovered controls get an MLG Team Blue rim
    visuals.widgets.hovered.bg_fill = Color32::from_rgb(24, 38, 64);
    visuals.widgets.hovered.weak_bg_fill = Color32::from_rgb(24, 38, 64);
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, CYAN);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.2_f32, Color32::WHITE);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(3);

    // Active / pressed controls get an MLG Team Red punch
    visuals.widgets.active.bg_fill = Color32::from_rgb(112, 18, 34);
    visuals.widgets.active.weak_bg_fill = Color32::from_rgb(112, 18, 34);
    visuals.widgets.active.bg_stroke = Stroke::new(1.2_f32, VIOLET);
    visuals.widgets.active.fg_stroke = Stroke::new(1.5_f32, Color32::WHITE);
    visuals.widgets.active.corner_radius = CornerRadius::same(3);

    // Open combo boxes / popups
    visuals.widgets.open.bg_fill = Color32::from_rgb(18, 30, 52);
    visuals.widgets.open.weak_bg_fill = Color32::from_rgb(18, 30, 52);
    visuals.widgets.open.bg_stroke = Stroke::new(1.0_f32, CYAN);
    visuals.widgets.open.fg_stroke = Stroke::new(1.0_f32, CYAN_BRIGHT);
    visuals.widgets.open.corner_radius = CornerRadius::same(3);

    visuals.slider_trailing_fill = true;

    ctx.set_visuals(visuals);

    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = Vec2::new(7.0, 5.0);
    style.spacing.button_padding = Vec2::new(8.0, 4.0);
    ctx.set_style(style);
}

/// Draw crisp sci-fi L-shaped corner targeting brackets inside `rect`.
pub fn paint_hud_brackets(painter: &egui::Painter, rect: Rect, arm_len: f32, color: Color32) {
    let inset = 4.0;
    let r = rect.shrink(inset);
    if r.width() < arm_len * 2.5 || r.height() < arm_len * 2.5 {
        return;
    }
    let stroke = Stroke::new(1.6_f32, color);
    // Top-left
    painter.line_segment([r.left_top(), Pos2::new(r.left() + arm_len, r.top())], stroke);
    painter.line_segment([r.left_top(), Pos2::new(r.left(), r.top() + arm_len)], stroke);
    // Top-right
    painter.line_segment([r.right_top(), Pos2::new(r.right() - arm_len, r.top())], stroke);
    painter.line_segment([r.right_top(), Pos2::new(r.right(), r.top() + arm_len)], stroke);
    // Bottom-left
    painter.line_segment(
        [r.left_bottom(), Pos2::new(r.left() + arm_len, r.bottom())],
        stroke,
    );
    painter.line_segment(
        [r.left_bottom(), Pos2::new(r.left(), r.bottom() - arm_len)],
        stroke,
    );
    // Bottom-right
    painter.line_segment(
        [r.right_bottom(), Pos2::new(r.right() - arm_len, r.bottom())],
        stroke,
    );
    painter.line_segment(
        [r.right_bottom(), Pos2::new(r.right(), r.bottom() - arm_len)],
        stroke,
    );
}

/// Draw a crisp 2010s MLG Pro Circuit split red/blue top bar across a panel or card.
pub fn paint_top_glow_line(painter: &egui::Painter, rect: Rect, left_color: Color32, right_color: Color32) {
    let y = rect.top() + 1.0;
    let mid_x = rect.left() + rect.width() * 0.5;
    painter.line_segment(
        [Pos2::new(rect.left() + 2.0, y), Pos2::new(mid_x - 1.0, y)],
        Stroke::new(2.5_f32, left_color),
    );
    painter.line_segment(
        [Pos2::new(mid_x + 1.0, y), Pos2::new(rect.right() - 2.0, y)],
        Stroke::new(2.5_f32, right_color),
    );
}

/// Paint a 2010s MLG red/blue pro-circuit reticle grid when no video is loaded.
pub fn paint_standby_hud(painter: &egui::Painter, rect: Rect) {
    let blue_grid = Color32::from_rgba_unmultiplied(24, 144, 255, 13);
    let red_grid = Color32::from_rgba_unmultiplied(229, 25, 55, 13);
    let step = 44.0;
    let mid_x = rect.center().x;

    let mut x = rect.left() + step;
    while x < rect.right() {
        let stroke = Stroke::new(1.0_f32, if x < mid_x { blue_grid } else { red_grid });
        painter.line_segment([Pos2::new(x, rect.top()), Pos2::new(x, rect.bottom())], stroke);
        x += step;
    }
    let mut y = rect.top() + step;
    while y < rect.bottom() {
        painter.line_segment(
            [Pos2::new(rect.left(), y), Pos2::new(mid_x, y)],
            Stroke::new(1.0_f32, blue_grid),
        );
        painter.line_segment(
            [Pos2::new(mid_x, y), Pos2::new(rect.right(), y)],
            Stroke::new(1.0_f32, red_grid),
        );
        y += step;
    }

    let c = rect.center();

    // Classic MLG hitmarker-inspired diagonal ticks & split ring framing the wordmark
    let ring_c = c + Vec2::new(0.0, 4.0);
    painter.circle_stroke(
        ring_c,
        118.0,
        Stroke::new(1.5_f32, Color32::from_rgba_unmultiplied(24, 144, 255, 42)),
    );
    painter.circle_stroke(
        ring_c,
        134.0,
        Stroke::new(1.2_f32, Color32::from_rgba_unmultiplied(229, 25, 55, 36)),
    );
    let hm_stroke = Stroke::new(2.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 44));
    for (dx, dy) in [(-1.0_f32, -1.0_f32), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
        painter.line_segment(
            [
                ring_c + Vec2::new(dx * 100.0, dy * 100.0),
                ring_c + Vec2::new(dx * 114.0, dy * 114.0),
            ],
            hm_stroke,
        );
    }

    // Core wordmark
    painter.text(
        c - Vec2::new(0.0, 28.0),
        Align2::CENTER_CENTER,
        "CLIPATRON9000",
        FontId::monospace(24.0),
        Color32::WHITE,
    );
    painter.text(
        c - Vec2::new(0.0, 2.0),
        Align2::CENTER_CENTER,
        "No Video Loaded",
        FontId::proportional(14.0),
        CYAN_BRIGHT,
    );
    painter.text(
        c + Vec2::new(0.0, 24.0),
        Align2::CENTER_CENTER,
        "Paste a video or GIF URL/path above, click Browse, or drop a file here.",
        FontId::proportional(13.0),
        TEXT_SECONDARY,
    );
}

/// Embedded PNG bytes of the CLIPATRON9000 application icon.
pub const APP_ICON_PNG: &[u8] = include_bytes!("../assets/icon.png");

/// Render the embedded app icon inside `rect` (or fall back cleanly if unavailable).
pub fn paint_app_icon_or_fallback(
    ctx: &egui::Context,
    painter: &egui::Painter,
    rect: Rect,
) {
    let tex_id = egui::Id::new("clipatron_header_app_icon_tex");
    let maybe_tex: Option<egui::TextureHandle> = ctx.data_mut(|d| d.get_temp(tex_id));
    let tex = maybe_tex.or_else(|| {
        let img = image::load_from_memory(APP_ICON_PNG).ok()?.to_rgba8();
        let size = [img.width() as usize, img.height() as usize];
        let cimg = egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw());
        let handle = ctx.load_texture("clipatron_brand_icon", cimg, egui::TextureOptions::LINEAR);
        ctx.data_mut(|d| d.insert_temp(tex_id, handle.clone()));
        Some(handle)
    });
    if let Some(tex) = tex {
        painter.rect(
            rect,
            CornerRadius::same(5),
            Color32::from_rgb(248, 248, 252),
            Stroke::new(1.5_f32, CYAN),
            egui::StrokeKind::Inside,
        );
        let inner = rect.shrink(2.0);
        painter.image(
            tex.id(),
            inner,
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );
    } else {
        paint_wireframe_scissors_icon(painter, rect);
    }
}

/// Paint a crisp mini wireframe scissors emblem matching the app icon inside `rect`.
#[allow(dead_code)]
pub fn paint_wireframe_scissors_icon(painter: &egui::Painter, rect: Rect) {
    let s = rect.width().min(rect.height());
    let o = rect.center() - Vec2::splat(s * 0.5);
    let p = |nx: f32, ny: f32| Pos2::new(o.x + nx * s, o.y + ny * s);

    painter.rect(
        rect,
        CornerRadius::same((s * 0.22).round().max(3.0) as u8),
        BG_VOID,
        Stroke::new(1.0_f32, BORDER_DECK),
        egui::StrokeKind::Inside,
    );

    let wire = Stroke::new((s * 0.068).max(1.25), CYAN);
    let wire_hi = Stroke::new((s * 0.068).max(1.25), CYAN_BRIGHT);
    let wire_lo = Stroke::new((s * 0.068).max(1.25), VIOLET);

    // Two open wireframe rings
    let r = s * 0.11;
    painter.circle_stroke(p(0.29, 0.33), r, wire_hi);
    painter.circle_stroke(p(0.29, 0.67), r, wire);

    // Crossing wireframe blades
    painter.line_segment([p(0.37, 0.61), p(0.81, 0.29)], wire);
    painter.line_segment([p(0.37, 0.39), p(0.81, 0.71)], wire_lo);

    // Crisp center pivot ring
    let piv = p(0.52, 0.50);
    painter.circle(
        piv,
        (s * 0.055).max(1.8),
        BG_VOID,
        Stroke::new(1.1_f32, CYAN_BRIGHT),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use ab_glyph::{Font, FontRef};

    #[test]
    fn all_ui_unicode_glyphs_resolve_with_outlines_in_proportional_and_monospace() {
        let defs = build_ui_font_definitions();
        let required_ui_chars = [
            // UI symbols, arrows, math & emoji
            '←', '→', '↔', '−', '▣', '▲', '▶', '▼', '◀', '♪', '✓', '✗', '✦', '°', '±', '²', '×',
            '–', '—', '•', '…', '∑', '∞', '√', '≠', '🔥', '😂',
            // European: Latin-Ext, Vietnamese, Greek, Cyrillic
            'é', 'ñ', 'ü', 'ß', 'Ł', 'ệ', 'Ω', 'π', 'Ж', 'Я',
            // East Asian: Japanese (Hiragana, Katakana, Kanji), Simplified & Traditional Chinese, Korean Hangul
            'こ', 'ん', 'カ', 'タ', '世', '界', '繁', '體', '안', '녕', '한', '글',
            // Middle East: Arabic, Hebrew
            'م', 'ر', 'ש', 'ל',
            // South & Southeast Asia: Devanagari, Bengali, Thai, Tamil, Telugu, Kannada, Gujarati, Gurmukhi, Oriya, Malayalam, Sinhala, Khmer, Lao, Myanmar
            'न', 'ব', 'ส', 'த', 'త', 'ಕ', 'ગ', 'ਪ', 'ଓ', 'മ', 'ස', 'ក', 'ສ', 'မ',
            // Caucasus & Africa: Georgian, Armenian, Ethiopic
            'ა', 'Ա', 'ሰ',
        ];
        for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
            let names = defs
                .families
                .get(&family)
                .expect("font family must exist");
            let parsed_fonts: Vec<(&str, FontRef<'_>)> = names
                .iter()
                .filter_map(|name| {
                    let data = defs.font_data.get(name)?;
                    let f = FontRef::try_from_slice(&data.font).ok()?;
                    Some((name.as_str(), f))
                })
                .collect();
            for ch in required_ui_chars {
                let resolved = parsed_fonts.iter().find_map(|(name, f)| {
                    let gid = f.glyph_id(ch);
                    if gid.0 != 0 {
                        Some((*name, f.outline_glyph(gid.with_scale(20.0)).is_some()))
                    } else {
                        None
                    }
                });
                assert!(
                    matches!(resolved, Some((_, true))),
                    "UI glyph {:?} (U+{:04X}) failed to resolve with a real outline in {:?}: {:?}",
                    ch,
                    ch as u32,
                    family,
                    resolved
                );
            }
        }
    }
}
