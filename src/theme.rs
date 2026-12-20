use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Frame, Margin, Pos2, Rect, Stroke, Vec2,
};

// The Matrix (1999) P31 CRT Green Phosphor Operator Terminal palette
pub const BG_VOID: Color32 = Color32::from_rgb(3, 7, 4);
pub const BG_PANEL: Color32 = Color32::from_rgb(7, 14, 9);
pub const BG_WELL: Color32 = Color32::from_rgb(4, 10, 6);
pub const BG_MONITOR: Color32 = Color32::from_rgb(2, 5, 3);
pub const BG_BTN_IDLE: Color32 = Color32::from_rgb(10, 22, 13);

pub const BORDER_DECK: Color32 = Color32::from_rgb(22, 68, 34);
pub const BORDER_WELL: Color32 = Color32::from_rgb(14, 46, 22);

// Primary Matrix phosphor green (#00E844) & leading white-green highlight
pub const CYAN: Color32 = Color32::from_rgb(0, 232, 68);
pub const CYAN_BRIGHT: Color32 = Color32::from_rgb(176, 255, 196);
pub const CYAN_FILL: Color32 = Color32::from_rgb(8, 72, 24);
pub const CYAN_DIM_BG: Color32 = Color32::from_rgb(6, 30, 12);

// Secondary cohesive deep jade-phosphor accent
pub const VIOLET: Color32 = Color32::from_rgb(0, 196, 118);
pub const VIOLET_DIM_BG: Color32 = Color32::from_rgb(6, 34, 20);

// Active phosphor green
pub const EMERALD: Color32 = Color32::from_rgb(0, 255, 85);
pub const EMERALD_BRIGHT: Color32 = Color32::from_rgb(196, 255, 212);
pub const EMERALD_FILL: Color32 = Color32::from_rgb(8, 66, 24);
pub const EMERALD_BTN: Color32 = Color32::from_rgb(12, 124, 46);

// Acid lime-gold phosphor for markers / speed / warnings
pub const AMBER: Color32 = Color32::from_rgb(184, 255, 64);

// Alert Red / Crimson (destructive / error states only)
pub const CRIMSON: Color32 = Color32::from_rgb(255, 68, 88);
pub const CRIMSON_FILL: Color32 = Color32::from_rgb(148, 22, 42);
pub const CRIMSON_BG: Color32 = Color32::from_rgb(44, 10, 16);
pub const CRIMSON_TEXT: Color32 = Color32::from_rgb(255, 190, 200);

pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(218, 255, 226);
pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(112, 186, 132);
pub const TEXT_MUTED: Color32 = Color32::from_rgb(58, 112, 72);

pub const FONT_DISPLAY: &[u8] = include_bytes!("../assets/fonts/NotoSans-CondensedBlack.ttf");

pub fn mlg_font(size: f32) -> FontId {
    FontId::new(size, egui::FontFamily::Name("mlg_display".into()))
}

pub fn deck_frame() -> Frame {
    Frame::new()
        .fill(BG_PANEL)
        .stroke(Stroke::new(1.0_f32, BORDER_DECK))
        .corner_radius(CornerRadius::same(2))
}

pub fn well_frame() -> Frame {
    Frame::new()
        .fill(BG_WELL)
        .stroke(Stroke::new(1.0_f32, BORDER_WELL))
        .corner_radius(CornerRadius::same(2))
        .inner_margin(Margin::same(8))
}

pub fn telemetry_badge_frame() -> Frame {
    Frame::new()
        .fill(BG_MONITOR)
        .stroke(Stroke::new(1.0_f32, BORDER_DECK))
        .corner_radius(CornerRadius::same(2))
        .inner_margin(Margin::symmetric(8, 4))
}

pub fn section_heading(title: &str) -> egui::RichText {
    egui::RichText::new(title)
        .monospace()
        .strong()
        .size(11.5)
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

pub fn build_ui_font_definitions() -> egui::FontDefinitions {
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(
        "mlg_display".to_owned(),
        std::sync::Arc::new(egui::FontData::from_static(FONT_DISPLAY)),
    );
    for &(name, bytes) in MULTILINGUAL_FALLBACK_FONTS {
        fonts.font_data.insert(
            name.to_owned(),
            std::sync::Arc::new(egui::FontData::from_static(bytes)),
        );
    }
    let insert_fallbacks = |fam: &mut Vec<String>| {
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
    let mut disp_fam = vec!["mlg_display".to_owned()];
    for &(name, _) in MULTILINGUAL_FALLBACK_FONTS {
        disp_fam.push(name.to_owned());
    }
    fonts
        .families
        .insert(egui::FontFamily::Name("mlg_display".into()), disp_fam);
    fonts
}

pub fn install_ui_fallback_fonts(ctx: &egui::Context) {
    ctx.set_fonts(build_ui_font_definitions());
}

/// Apply The Matrix (1999) CRT Operator Terminal visuals to the egui context.
pub fn apply_futuristic_theme(ctx: &egui::Context) {
    install_ui_fallback_fonts(ctx);
    let mut visuals = egui::Visuals::dark();

    visuals.window_fill = BG_PANEL;
    visuals.panel_fill = BG_VOID;
    visuals.faint_bg_color = BG_WELL;
    visuals.extreme_bg_color = BG_MONITOR;
    visuals.code_bg_color = BG_MONITOR;

    visuals.window_stroke = Stroke::new(1.0_f32, CYAN);
    visuals.window_corner_radius = CornerRadius::same(2);
    visuals.menu_corner_radius = CornerRadius::same(2);

    visuals.override_text_color = None;
    visuals.hyperlink_color = CYAN_BRIGHT;
    visuals.warn_fg_color = AMBER;
    visuals.error_fg_color = CRIMSON;

    visuals.selection.bg_fill = Color32::from_rgb(10, 86, 30);
    visuals.selection.stroke = Stroke::new(1.0_f32, CYAN_BRIGHT);

    visuals.widgets.noninteractive.bg_fill = BG_PANEL;
    visuals.widgets.noninteractive.weak_bg_fill = BG_WELL;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER_WELL);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(148, 224, 168));
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(2);

    visuals.widgets.inactive.bg_fill = BG_BTN_IDLE;
    visuals.widgets.inactive.weak_bg_fill = BG_BTN_IDLE;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER_DECK);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(2);

    visuals.widgets.hovered.bg_fill = Color32::from_rgb(14, 42, 20);
    visuals.widgets.hovered.weak_bg_fill = Color32::from_rgb(14, 42, 20);
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.1_f32, CYAN);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.2_f32, Color32::WHITE);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(2);

    visuals.widgets.active.bg_fill = Color32::from_rgb(10, 68, 26);
    visuals.widgets.active.weak_bg_fill = Color32::from_rgb(10, 68, 26);
    visuals.widgets.active.bg_stroke = Stroke::new(1.2_f32, CYAN_BRIGHT);
    visuals.widgets.active.fg_stroke = Stroke::new(1.4_f32, Color32::WHITE);
    visuals.widgets.active.corner_radius = CornerRadius::same(2);

    visuals.widgets.open.bg_fill = Color32::from_rgb(10, 34, 16);
    visuals.widgets.open.weak_bg_fill = Color32::from_rgb(10, 34, 16);
    visuals.widgets.open.bg_stroke = Stroke::new(1.1_f32, CYAN);
    visuals.widgets.open.fg_stroke = Stroke::new(1.1_f32, CYAN_BRIGHT);
    visuals.widgets.open.corner_radius = CornerRadius::same(2);

    visuals.slider_trailing_fill = true;

    ctx.set_visuals(visuals);

    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = Vec2::new(7.0, 5.0);
    style.spacing.button_padding = Vec2::new(8.0, 4.0);
    ctx.set_style(style);
}

/// Ultra-subtle horizontal CRT scanlines across `rect`.
pub fn paint_crt_scanlines(painter: &egui::Painter, rect: Rect, alpha: u8) {
    let cp = painter.with_clip_rect(rect);
    let col = Color32::from_rgba_unmultiplied(0, 0, 0, alpha);
    let stroke = Stroke::new(1.0_f32, col);
    let mut y = rect.top();
    while y < rect.bottom() {
        cp.line_segment([Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)], stroke);
        y += 3.0;
    }
}

/// Clean glowing Matrix phosphor line across the top edge of a panel with soft downward bloom.
pub fn paint_top_glow_line(
    painter: &egui::Painter,
    rect: Rect,
    left_color: Color32,
    _right_color: Color32,
) {
    let y = rect.top() + 1.0;
    // Soft phosphor bloom band
    painter.rect_filled(
        Rect::from_min_size(rect.min, Vec2::new(rect.width(), 5.0)),
        CornerRadius::ZERO,
        Color32::from_rgba_unmultiplied(left_color.r(), left_color.g(), left_color.b(), 26),
    );
    // Razor-sharp glowing hairline
    painter.line_segment(
        [Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)],
        Stroke::new(1.5_f32, left_color),
    );
}

/// Sleek Matrix CRT operator header bar.
pub fn paint_matrix_header_bar(painter: &egui::Painter, rect: Rect) {
    let cp = painter.with_clip_rect(rect);
    cp.rect_filled(rect, CornerRadius::same(2), BG_PANEL);
    paint_crt_scanlines(&cp, rect, 18);

    // Subtle terminal coordinate watermark on the right background
    cp.text(
        Pos2::new(rect.right() - 16.0, rect.top() + 10.0),
        Align2::RIGHT_TOP,
        "SYS::OP-01",
        FontId::monospace(9.0),
        Color32::from_rgba_unmultiplied(0, 232, 68, 42),
    );

    cp.rect_stroke(
        rect,
        CornerRadius::same(2),
        Stroke::new(1.0_f32, BORDER_DECK),
        egui::StrokeKind::Inside,
    );
    paint_top_glow_line(&cp, rect, CYAN, CYAN);
}

/// Minimal Matrix terminal section header: vertical phosphor cursor bar + uppercase mono title + rule.
pub fn paint_matrix_section_header(ui: &mut egui::Ui, title: &str, accent: Color32) {
    let w = ui.available_width().max(80.0);
    let h = 20.0_f32;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, h), egui::Sense::hover());
    let p = ui.painter().with_clip_rect(rect);

    // Glowing vertical phosphor cursor bar
    p.rect_filled(
        Rect::from_min_size(Pos2::new(rect.left(), rect.top() + 3.0), Vec2::new(3.0, h - 6.0)),
        CornerRadius::ZERO,
        accent,
    );
    let galley = p.layout_no_wrap(title.to_string(), FontId::monospace(11.5), CYAN_BRIGHT);
    let text_w = galley.size().x;
    p.galley(
        Pos2::new(rect.left() + 9.0, rect.center().y - galley.size().y * 0.5),
        galley,
        CYAN_BRIGHT,
    );
    let line_x0 = rect.left() + 16.0 + text_w;
    if line_x0 < rect.right() - 4.0 {
        p.line_segment(
            [
                Pos2::new(line_x0, rect.center().y),
                Pos2::new(rect.right(), rect.center().y),
            ],
            Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 88)),
        );
    }
}

/// Sleek Matrix CRT lower status bar.
pub fn paint_matrix_status_bar(painter: &egui::Painter, rect: Rect) {
    let cp = painter.with_clip_rect(rect);
    cp.rect_filled(rect, CornerRadius::same(2), BG_PANEL);
    paint_crt_scanlines(&cp, rect, 16);
    cp.rect_stroke(
        rect,
        CornerRadius::same(2),
        Stroke::new(1.0_f32, BORDER_DECK),
        egui::StrokeKind::Inside,
    );
}

/// Razor-sharp glowing Matrix phosphor L-brackets framing the CRT viewport.
pub fn paint_hud_brackets(painter: &egui::Painter, rect: Rect, arm_len: f32, color: Color32) {
    let inset = 4.0;
    let r = rect.shrink(inset);
    if r.width() < arm_len * 2.5 || r.height() < arm_len * 2.5 {
        return;
    }
    let stroke = Stroke::new(1.8_f32, color);
    painter.line_segment([r.left_top(), Pos2::new(r.left() + arm_len, r.top())], stroke);
    painter.line_segment([r.left_top(), Pos2::new(r.left(), r.top() + arm_len)], stroke);
    painter.line_segment([r.right_top(), Pos2::new(r.right() - arm_len, r.top())], stroke);
    painter.line_segment([r.right_top(), Pos2::new(r.right(), r.top() + arm_len)], stroke);
    painter.line_segment([r.left_bottom(), Pos2::new(r.left() + arm_len, r.bottom())], stroke);
    painter.line_segment([r.left_bottom(), Pos2::new(r.left(), r.bottom() - arm_len)], stroke);
    painter.line_segment([r.right_bottom(), Pos2::new(r.right() - arm_len, r.bottom())], stroke);
    painter.line_segment([r.right_bottom(), Pos2::new(r.right(), r.bottom() - arm_len)], stroke);
}

const MATRIX_GLYPHS: &[char] = &[
    'ア', 'イ', 'ウ', 'エ', 'オ', 'カ', 'キ', 'ク', 'ケ', 'コ', 'サ', 'シ', 'ス', 'セ', 'ソ', 'タ',
    'チ', 'ツ', 'テ', 'ト', 'ナ', 'ニ', 'ヌ', 'ネ', 'ノ', 'ハ', 'ヒ', 'フ', 'ヘ', 'ホ', 'マ', 'ミ',
    'ム', 'メ', 'モ', 'ヤ', 'ユ', 'ヨ', 'ラ', 'リ', 'ル', 'レ', 'ロ', 'ワ', 'ン', '0', '1', '2',
    '3', '4', '5', '6', '7', '8', '9', ':', '<', '>', '+', '*', '=',
];

fn hash_u32(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^ (x >> 16)
}

/// Live animated *The Matrix* (1999) falling Katakana & digit digital rain inside the viewport,
/// overlaid with subtle CRT scanlines and a crisp dark Operator Terminal card.
pub fn paint_standby_hud(painter: &egui::Painter, rect: Rect, time_secs: f64) {
    let cp = painter.with_clip_rect(rect);
    cp.rect_filled(rect, CornerRadius::ZERO, BG_MONITOR);

    let col_step = 20.0_f32;
    let row_step = 18.0_f32;
    let n_cols = ((rect.width() / col_step).ceil() as usize).max(1);
    let n_rows = ((rect.height() / row_step).ceil() as usize).max(1);
    let total_span = (n_rows as f32) + 22.0;

    let glyph_font = FontId::monospace(14.5);
    let glyph_count = MATRIX_GLYPHS.len() as u32;

    for col in 0..n_cols {
        let seed = hash_u32((col as u32).wrapping_mul(9176).wrapping_add(1337));
        let speed_rows_per_sec = 4.5 + ((seed & 0xFF) as f32 / 255.0) * 6.5;
        let phase = (((seed >> 8) & 0xFFFF) as f32 / 65535.0) * total_span;
        let trail_len = 10 + ((seed >> 24) % 10) as i32;

        // Offset time so even t = 0 shows a lush full waterfall across the whole screen
        let head_f = ((time_secs as f32 * speed_rows_per_sec) + phase).rem_euclid(total_span);
        let head_row = head_f.floor() as i32;
        let x = rect.left() + col as f32 * col_step + col_step * 0.5;

        for k in 0..trail_len {
            let row = head_row - k;
            if row < 0 || row >= n_rows as i32 {
                continue;
            }
            let y = rect.top() + row as f32 * row_step + row_step * 0.5;
            // Flicker characters occasionally while keeping streams legible
            let tick = ((time_secs * 6.0) as u32).wrapping_add(row as u32);
            let ch_hash = hash_u32(
                (col as u32)
                    .wrapping_mul(73856093)
                    .wrapping_add((row as u32).wrapping_mul(19349663))
                    .wrapping_add((tick / 4).wrapping_mul(83492791)),
            );
            let ch = MATRIX_GLYPHS[(ch_hash % glyph_count) as usize];
            let mut s = [0u8; 4];
            let ch_str = ch.encode_utf8(&mut s);

            if k == 0 {
                // Bright glowing leading head glyph
                cp.circle_filled(
                    Pos2::new(x, y),
                    8.5,
                    Color32::from_rgba_unmultiplied(120, 255, 150, 34),
                );
                cp.text(
                    Pos2::new(x, y),
                    Align2::CENTER_CENTER,
                    ch_str,
                    glyph_font.clone(),
                    Color32::from_rgb(220, 255, 228),
                );
            } else {
                let frac = 1.0 - (k as f32 / trail_len as f32);
                let g = (42.0 + frac * 213.0).clamp(0.0, 255.0) as u8;
                let a = (28.0 + frac * 195.0).clamp(0.0, 255.0) as u8;
                let r_c = (frac * frac * 38.0).clamp(0.0, 255.0) as u8;
                let b_c = (frac * frac * 48.0).clamp(0.0, 255.0) as u8;
                cp.text(
                    Pos2::new(x, y),
                    Align2::CENTER_CENTER,
                    ch_str,
                    glyph_font.clone(),
                    Color32::from_rgba_unmultiplied(r_c, g, b_c, a),
                );
            }
        }
    }

    // Authentic subtle CRT scanlines over the rain
    paint_crt_scanlines(&cp, rect, 28);

    // Centered Operator Terminal Box
    let c = rect.center();
    let card_w = (rect.width() - 64.0).clamp(320.0, 500.0);
    let card_h = 112.0_f32;
    let card = Rect::from_center_size(c, Vec2::new(card_w, card_h));

    // Subtle green CRT outer glow
    cp.rect_stroke(
        card.expand(2.5),
        CornerRadius::same(2),
        Stroke::new(3.0_f32, Color32::from_rgba_unmultiplied(0, 232, 68, 34)),
        egui::StrokeKind::Outside,
    );
    cp.rect_filled(
        card,
        CornerRadius::same(2),
        Color32::from_rgba_unmultiplied(3, 9, 5, 232),
    );
    paint_crt_scanlines(&cp, card, 20);
    cp.rect_stroke(
        card,
        CornerRadius::same(2),
        Stroke::new(1.2_f32, CYAN),
        egui::StrokeKind::Inside,
    );
    paint_top_glow_line(&cp, card, CYAN, CYAN);

    // Title with subtle phosphor glow shadow
    cp.text(
        Pos2::new(card.center().x, card.top() + 34.0),
        Align2::CENTER_CENTER,
        "CLIPATRON9000",
        FontId::monospace(25.0),
        Color32::from_rgba_unmultiplied(0, 255, 85, 65),
    );
    cp.text(
        Pos2::new(card.center().x, card.top() + 33.0),
        Align2::CENTER_CENTER,
        "CLIPATRON9000",
        FontId::monospace(24.0),
        Color32::from_rgb(220, 255, 228),
    );

    // Blinking terminal prompt
    let cursor = if ((time_secs * 2.0) as u64) % 2 == 0 {
        "_"
    } else {
        " "
    };
    cp.text(
        Pos2::new(card.center().x, card.top() + 62.0),
        Align2::CENTER_CENTER,
        format!("> NO VIDEO LOADED{cursor}"),
        FontId::monospace(13.5),
        CYAN,
    );

    cp.text(
        Pos2::new(card.center().x, card.bottom() - 20.0),
        Align2::CENTER_CENTER,
        "Paste a video or GIF URL/path above, click Browse, or drop a file here.",
        FontId::proportional(11.5),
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
            CornerRadius::same(2),
            Color32::from_rgb(235, 255, 240),
            Stroke::new(1.2_f32, CYAN),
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
        CornerRadius::same(2),
        BG_VOID,
        Stroke::new(1.0_f32, BORDER_DECK),
        egui::StrokeKind::Inside,
    );

    let wire = Stroke::new((s * 0.068).max(1.25), CYAN);
    let wire_hi = Stroke::new((s * 0.068).max(1.25), CYAN_BRIGHT);
    let wire_lo = Stroke::new((s * 0.068).max(1.25), VIOLET);

    let r = s * 0.11;
    painter.circle_stroke(p(0.29, 0.33), r, wire_hi);
    painter.circle_stroke(p(0.29, 0.67), r, wire);
    painter.line_segment([p(0.37, 0.61), p(0.81, 0.29)], wire);
    painter.line_segment([p(0.37, 0.39), p(0.81, 0.71)], wire_lo);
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
            // Matrix digital rain sample glyphs
            'ア', 'イ', 'ウ', 'エ', 'オ', 'カ', 'キ', 'ク', 'ケ', 'コ', 'ワ', 'ン',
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
        for family in [
            egui::FontFamily::Proportional,
            egui::FontFamily::Monospace,
            egui::FontFamily::Name("mlg_display".into()),
        ] {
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
