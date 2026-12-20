use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Frame, Margin, Pos2, Rect, Stroke, Vec2,
};

// Core 2010s MLG Pro Circuit Brushed-Steel / Red / Blue broadcast palette
pub const BG_VOID: Color32 = Color32::from_rgb(7, 9, 13);
pub const BG_PANEL: Color32 = Color32::from_rgb(21, 26, 36);
pub const BG_WELL: Color32 = Color32::from_rgb(11, 14, 20);
pub const BG_MONITOR: Color32 = Color32::from_rgb(4, 6, 10);
pub const BG_BTN_IDLE: Color32 = Color32::from_rgb(32, 40, 56);

pub const BORDER_DECK: Color32 = Color32::from_rgb(74, 90, 118);
pub const BORDER_WELL: Color32 = Color32::from_rgb(46, 58, 82);

// Machined Chrome / Bevel accents (2010s Aero/esports steel)
pub const CHROME_HI: Color32 = Color32::from_rgb(176, 196, 224);
pub const CHROME_MID: Color32 = Color32::from_rgb(104, 120, 148);
pub const CHROME_LO: Color32 = Color32::from_rgb(5, 7, 11);

// Team Blue (primary MLG broadcast accent)
pub const CYAN: Color32 = Color32::from_rgb(24, 144, 255);
pub const CYAN_BRIGHT: Color32 = Color32::from_rgb(122, 198, 255);
pub const CYAN_FILL: Color32 = Color32::from_rgb(0, 88, 184);
pub const CYAN_DIM_BG: Color32 = Color32::from_rgb(11, 36, 68);
pub const MLG_BLUE_DARK: Color32 = Color32::from_rgb(0, 62, 138);

// Team Red (secondary MLG broadcast accent)
pub const VIOLET: Color32 = Color32::from_rgb(229, 25, 55);
pub const VIOLET_DIM_BG: Color32 = Color32::from_rgb(64, 12, 22);
pub const MLG_RED_DARK: Color32 = Color32::from_rgb(164, 12, 34);

// Tactical Green (active/ready accent)
pub const EMERALD: Color32 = Color32::from_rgb(24, 212, 123);
pub const EMERALD_BRIGHT: Color32 = Color32::from_rgb(156, 245, 200);
pub const EMERALD_FILL: Color32 = Color32::from_rgb(12, 66, 40);
pub const EMERALD_BTN: Color32 = Color32::from_rgb(14, 136, 78);

// Tournament Gold (markers / warnings / speed / PRO badge)
pub const AMBER: Color32 = Color32::from_rgb(255, 192, 28);

// Alert Red / Crimson
pub const CRIMSON: Color32 = Color32::from_rgb(255, 46, 76);
pub const CRIMSON_FILL: Color32 = Color32::from_rgb(184, 16, 42);
pub const CRIMSON_BG: Color32 = Color32::from_rgb(54, 13, 21);
pub const CRIMSON_TEXT: Color32 = Color32::from_rgb(255, 190, 200);

pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(244, 247, 252);
pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(174, 188, 212);
pub const TEXT_MUTED: Color32 = Color32::from_rgb(108, 124, 150);

/// Bold condensed 2010s esports broadcast display typeface.
pub const FONT_MLG_DISPLAY: &[u8] = include_bytes!("../assets/fonts/NotoSans-CondensedBlack.ttf");

pub fn mlg_font(size: f32) -> FontId {
    FontId::new(size, egui::FontFamily::Name("mlg_display".into()))
}

pub fn deck_frame() -> Frame {
    Frame::new()
        .fill(BG_PANEL)
        .stroke(Stroke::new(1.2_f32, BORDER_DECK))
        .corner_radius(CornerRadius::ZERO)
}

pub fn well_frame() -> Frame {
    Frame::new()
        .fill(BG_WELL)
        .stroke(Stroke::new(1.0_f32, BORDER_WELL))
        .corner_radius(CornerRadius::ZERO)
        .inner_margin(Margin::same(8))
}

pub fn telemetry_badge_frame() -> Frame {
    Frame::new()
        .fill(BG_MONITOR)
        .stroke(Stroke::new(1.2_f32, CHROME_MID))
        .corner_radius(CornerRadius::ZERO)
        .inner_margin(Margin::symmetric(8, 4))
}

pub fn section_heading(title: &str) -> egui::RichText {
    egui::RichText::new(title)
        .font(mlg_font(12.5))
        .color(Color32::WHITE)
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
    fonts.font_data.insert(
        "mlg_display".to_owned(),
        std::sync::Arc::new(egui::FontData::from_static(FONT_MLG_DISPLAY)),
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
    let mut mlg_fam = vec!["mlg_display".to_owned()];
    for &(name, _) in MULTILINGUAL_FALLBACK_FONTS {
        mlg_fam.push(name.to_owned());
    }
    fonts
        .families
        .insert(egui::FontFamily::Name("mlg_display".into()), mlg_fam);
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

    visuals.window_stroke = Stroke::new(1.5_f32, CHROME_MID);
    visuals.window_corner_radius = CornerRadius::ZERO;
    visuals.menu_corner_radius = CornerRadius::ZERO;

    visuals.override_text_color = None;
    visuals.hyperlink_color = CYAN_BRIGHT;
    visuals.warn_fg_color = AMBER;
    visuals.error_fg_color = CRIMSON;

    visuals.selection.bg_fill = MLG_BLUE_DARK;
    visuals.selection.stroke = Stroke::new(1.2_f32, Color32::WHITE);

    // Non-interactive surfaces (labels, separators, and base for muted hint/placeholder text)
    visuals.widgets.noninteractive.bg_fill = BG_PANEL;
    visuals.widgets.noninteractive.weak_bg_fill = BG_WELL;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER_WELL);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(196, 210, 232));
    visuals.widgets.noninteractive.corner_radius = CornerRadius::ZERO;

    // Sharp machined-steel inactive buttons / inputs / sliders
    visuals.widgets.inactive.bg_fill = BG_BTN_IDLE;
    visuals.widgets.inactive.weak_bg_fill = BG_BTN_IDLE;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.2_f32, CHROME_MID);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.1_f32, TEXT_PRIMARY);
    visuals.widgets.inactive.corner_radius = CornerRadius::ZERO;

    // Hovered controls get an electric MLG Team Blue rim + brighter steel fill
    visuals.widgets.hovered.bg_fill = Color32::from_rgb(28, 48, 82);
    visuals.widgets.hovered.weak_bg_fill = Color32::from_rgb(28, 48, 82);
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.4_f32, CYAN_BRIGHT);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.3_f32, Color32::WHITE);
    visuals.widgets.hovered.corner_radius = CornerRadius::ZERO;

    // Active / pressed controls get an MLG Team Red punch with white border
    visuals.widgets.active.bg_fill = MLG_RED_DARK;
    visuals.widgets.active.weak_bg_fill = MLG_RED_DARK;
    visuals.widgets.active.bg_stroke = Stroke::new(1.4_f32, Color32::WHITE);
    visuals.widgets.active.fg_stroke = Stroke::new(1.5_f32, Color32::WHITE);
    visuals.widgets.active.corner_radius = CornerRadius::ZERO;

    // Open combo boxes / popups
    visuals.widgets.open.bg_fill = Color32::from_rgb(18, 34, 62);
    visuals.widgets.open.weak_bg_fill = Color32::from_rgb(18, 34, 62);
    visuals.widgets.open.bg_stroke = Stroke::new(1.3_f32, CYAN);
    visuals.widgets.open.fg_stroke = Stroke::new(1.2_f32, Color32::WHITE);
    visuals.widgets.open.corner_radius = CornerRadius::ZERO;

    visuals.slider_trailing_fill = true;

    ctx.set_visuals(visuals);

    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = Vec2::new(7.0, 5.0);
    style.spacing.button_padding = Vec2::new(8.0, 4.0);
    ctx.set_style(style);
}

/// Paint subtle 45-degree diagonal brushed-carbon / hazard stripes clipped to `rect`.
pub fn paint_diagonal_carbon_stripes(
    painter: &egui::Painter,
    rect: Rect,
    step: f32,
    stroke_w: f32,
    color: Color32,
) {
    let cp = painter.with_clip_rect(rect);
    let h = rect.height().max(1.0);
    let stroke = Stroke::new(stroke_w, color);
    let mut x = rect.left() - h;
    while x < rect.right() + h {
        cp.line_segment(
            [Pos2::new(x, rect.bottom()), Pos2::new(x + h, rect.top())],
            stroke,
        );
        x += step.max(4.0);
    }
}

/// Paint classic 2010s Aero/esports glossy upper-half specular sheen + bright top chrome bevel
/// and dark bottom shadow bevel across `rect`.
pub fn paint_gloss_sheen(painter: &egui::Painter, rect: Rect, alpha: u8) {
    let sheen_h = (rect.height() * 0.44).max(2.0);
    let sheen_rect = Rect::from_min_size(rect.min, Vec2::new(rect.width(), sheen_h));
    painter.rect_filled(
        sheen_rect,
        CornerRadius::ZERO,
        Color32::from_rgba_unmultiplied(255, 255, 255, alpha),
    );
    // Top specular chrome bevel
    painter.line_segment(
        [
            Pos2::new(rect.left() + 1.0, rect.top() + 0.5),
            Pos2::new(rect.right() - 1.0, rect.top() + 0.5),
        ],
        Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(CHROME_HI.r(), CHROME_HI.g(), CHROME_HI.b(), 150)),
    );
    // Bottom recessed shadow bevel
    painter.line_segment(
        [
            Pos2::new(rect.left() + 1.0, rect.bottom() - 0.5),
            Pos2::new(rect.right() - 1.0, rect.bottom() - 0.5),
        ],
        Stroke::new(1.2_f32, CHROME_LO),
    );
}

/// Draw slanted 2010s MLG broadcast chevrons (`///`).
pub fn paint_mlg_slashes(
    painter: &egui::Painter,
    origin_left: f32,
    top: f32,
    height: f32,
    count: usize,
    slant: f32,
    width: f32,
    gap: f32,
    color: Color32,
) {
    let mut x = origin_left;
    for _ in 0..count {
        let pts = vec![
            Pos2::new(x + slant, top),
            Pos2::new(x + slant + width, top),
            Pos2::new(x + width, top + height),
            Pos2::new(x, top + height),
        ];
        painter.add(egui::Shape::convex_polygon(pts, color, Stroke::NONE));
        x += width + gap;
    }
}

/// Paint the unmistakable 2010s MLG Pro Circuit Top Scoreboard Banner behind the header bar:
/// diagonal carbon hatch, angled Team Blue left wing, metallic steel center bay, angled Team Red
/// right wing, crisp slanted white broadcast slashes, glossy sheen, and machined chrome bevel.
pub fn paint_mlg_scoreboard_header(painter: &egui::Painter, rect: Rect) {
    let cp = painter.with_clip_rect(rect);
    let w = rect.width().max(1.0);
    let h = rect.height().max(1.0);
    let slant = (h * 0.34).clamp(14.0, 28.0);

    // Base dark steel plate + carbon fiber hatch
    cp.rect_filled(rect, CornerRadius::ZERO, Color32::from_rgb(16, 20, 29));
    paint_diagonal_carbon_stripes(
        &cp,
        rect,
        12.0,
        2.0,
        Color32::from_rgba_unmultiplied(255, 255, 255, 7),
    );

    // Left angled Team Blue wing
    let blue_end_top = rect.left() + (w * 0.25).max(195.0);
    let blue_pts = vec![
        rect.left_top(),
        Pos2::new(blue_end_top + slant, rect.top()),
        Pos2::new(blue_end_top, rect.bottom()),
        rect.left_bottom(),
    ];
    cp.add(egui::Shape::convex_polygon(
        blue_pts,
        Color32::from_rgba_unmultiplied(0, 74, 158, 175),
        Stroke::NONE,
    ));

    // Right angled Team Red wing
    let red_start_top = rect.right() - (w * 0.23).max(205.0);
    let red_pts = vec![
        Pos2::new(red_start_top, rect.top()),
        rect.right_top(),
        rect.right_bottom(),
        Pos2::new(red_start_top - slant, rect.bottom()),
    ];
    cp.add(egui::Shape::convex_polygon(
        red_pts,
        Color32::from_rgba_unmultiplied(166, 14, 38, 170),
        Stroke::NONE,
    ));

    // Slanted white/chrome `///` broadcast divider slashes flanking the center bay
    paint_mlg_slashes(
        &cp,
        blue_end_top + 4.0,
        rect.top(),
        h,
        3,
        slant,
        5.0,
        5.0,
        Color32::from_rgba_unmultiplied(230, 240, 255, 115),
    );
    paint_mlg_slashes(
        &cp,
        red_start_top - slant - 28.0,
        rect.top(),
        h,
        3,
        slant,
        5.0,
        5.0,
        Color32::from_rgba_unmultiplied(230, 240, 255, 115),
    );

    // Classic 2010s glossy top-half reflection + chrome bevel
    paint_gloss_sheen(&cp, rect, 18);

    // Outer metallic frame
    cp.rect_stroke(
        rect,
        CornerRadius::ZERO,
        Stroke::new(1.5_f32, CHROME_MID),
        egui::StrokeKind::Inside,
    );
    paint_top_glow_line(&cp, rect, CYAN, VIOLET);
}

/// Chunky recessed metallic 2010s MLG broadcast section ribbon with an angled Team Blue/Red tab.
pub fn paint_mlg_section_banner(ui: &mut egui::Ui, title: &str, accent: Color32) {
    let w = ui.available_width().max(100.0);
    let h = 21.0_f32;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, h), egui::Sense::hover());
    let p = ui.painter().with_clip_rect(rect);

    p.rect_filled(rect, CornerRadius::ZERO, Color32::from_rgb(13, 17, 25));
    paint_diagonal_carbon_stripes(
        &p,
        rect,
        10.0,
        1.5,
        Color32::from_rgba_unmultiplied(255, 255, 255, 8),
    );
    // Slanted colored accent tab on the left
    let slant = 7.0_f32;
    p.add(egui::Shape::convex_polygon(
        vec![
            rect.left_top(),
            Pos2::new(rect.left() + 14.0 + slant, rect.top()),
            Pos2::new(rect.left() + 14.0, rect.bottom()),
            rect.left_bottom(),
        ],
        accent,
        Stroke::NONE,
    ));
    paint_mlg_slashes(
        &p,
        rect.left() + 19.0,
        rect.top(),
        h,
        2,
        slant,
        2.5,
        2.5,
        Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 170),
    );
    paint_gloss_sheen(&p, rect, 16);
    p.rect_stroke(
        rect,
        CornerRadius::ZERO,
        Stroke::new(1.0_f32, BORDER_DECK),
        egui::StrokeKind::Inside,
    );
    p.line_segment(
        [
            Pos2::new(rect.left(), rect.bottom() - 1.0),
            Pos2::new(rect.right(), rect.bottom() - 1.0),
        ],
        Stroke::new(1.6_f32, accent),
    );
    p.text(
        Pos2::new(rect.left() + 38.0, rect.center().y),
        Align2::LEFT_CENTER,
        title,
        mlg_font(12.0),
        Color32::WHITE,
    );
}

/// Paint the bottom broadcast lower-third ticker channel with angled Blue/Red wings.
pub fn paint_mlg_ticker_bar(painter: &egui::Painter, rect: Rect) {
    let cp = painter.with_clip_rect(rect);
    let h = rect.height().max(1.0);
    let slant = (h * 0.42).clamp(8.0, 14.0);

    cp.rect_filled(rect, CornerRadius::ZERO, Color32::from_rgb(13, 17, 25));
    paint_diagonal_carbon_stripes(
        &cp,
        rect,
        12.0,
        1.5,
        Color32::from_rgba_unmultiplied(255, 255, 255, 6),
    );
    // Left Team Blue angled live-tag wing
    cp.add(egui::Shape::convex_polygon(
        vec![
            rect.left_top(),
            Pos2::new(rect.left() + 10.0 + slant, rect.top()),
            Pos2::new(rect.left() + 10.0, rect.bottom()),
            rect.left_bottom(),
        ],
        CYAN,
        Stroke::NONE,
    ));
    // Right Team Red angled slashes
    paint_mlg_slashes(
        &cp,
        rect.right() - 28.0,
        rect.top(),
        h,
        3,
        slant,
        4.0,
        3.5,
        Color32::from_rgba_unmultiplied(VIOLET.r(), VIOLET.g(), VIOLET.b(), 190),
    );
    paint_gloss_sheen(&cp, rect, 14);
    cp.rect_stroke(
        rect,
        CornerRadius::ZERO,
        Stroke::new(1.2_f32, CHROME_MID),
        egui::StrokeKind::Inside,
    );
}

/// Draw a heavy 2010s MLG Broadcast Monitor Bezel with Team Blue left armor, Team Red right armor,
/// chrome inner rim, and slanted `///` accent ticks along top/bottom edges.
pub fn paint_hud_brackets(painter: &egui::Painter, rect: Rect, arm_len: f32, _color: Color32) {
    let inset = 2.0;
    let r = rect.shrink(inset);
    if r.width() < arm_len * 2.5 || r.height() < arm_len * 2.5 {
        return;
    }

    // Gunmetal outer bezel + chrome inner rim
    painter.rect_stroke(
        rect,
        CornerRadius::ZERO,
        Stroke::new(2.0_f32, CHROME_MID),
        egui::StrokeKind::Inside,
    );
    painter.rect_stroke(
        r.shrink(2.0),
        CornerRadius::ZERO,
        Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(CHROME_HI.r(), CHROME_HI.g(), CHROME_HI.b(), 100)),
        egui::StrokeKind::Inside,
    );

    let blue_stroke = Stroke::new(3.2_f32, CYAN);
    let red_stroke = Stroke::new(3.2_f32, VIOLET);
    let white_tick = Stroke::new(1.4_f32, Color32::from_rgba_unmultiplied(245, 248, 255, 210));
    let arm = arm_len.max(22.0);

    // Team Blue heavy left corners
    painter.line_segment([r.left_top(), Pos2::new(r.left() + arm, r.top())], blue_stroke);
    painter.line_segment([r.left_top(), Pos2::new(r.left(), r.top() + arm)], blue_stroke);
    painter.line_segment([r.left_bottom(), Pos2::new(r.left() + arm, r.bottom())], blue_stroke);
    painter.line_segment([r.left_bottom(), Pos2::new(r.left(), r.bottom() - arm)], blue_stroke);

    // Team Red heavy right corners
    painter.line_segment([r.right_top(), Pos2::new(r.right() - arm, r.top())], red_stroke);
    painter.line_segment([r.right_top(), Pos2::new(r.right(), r.top() + arm)], red_stroke);
    painter.line_segment([r.right_bottom(), Pos2::new(r.right() - arm, r.bottom())], red_stroke);
    painter.line_segment([r.right_bottom(), Pos2::new(r.right(), r.bottom() - arm)], red_stroke);

    // Diagonal `///` bezel rivets next to top-left & top-right corners
    paint_mlg_slashes(
        painter,
        r.left() + arm + 8.0,
        r.top() + 1.0,
        5.0,
        3,
        4.0,
        4.0,
        3.0,
        Color32::from_rgba_unmultiplied(CYAN_BRIGHT.r(), CYAN_BRIGHT.g(), CYAN_BRIGHT.b(), 190),
    );
    paint_mlg_slashes(
        painter,
        r.right() - arm - 34.0,
        r.top() + 1.0,
        5.0,
        3,
        4.0,
        4.0,
        3.0,
        Color32::from_rgba_unmultiplied(VIOLET.r(), VIOLET.g(), VIOLET.b(), 190),
    );
    // Crisp white inner crosshair ticks at horizontal midpoints
    let mid_x = r.center().x;
    painter.line_segment(
        [Pos2::new(mid_x - 14.0, r.top() + 1.0), Pos2::new(mid_x + 14.0, r.top() + 1.0)],
        white_tick,
    );
    painter.line_segment(
        [Pos2::new(mid_x - 14.0, r.bottom() - 1.0), Pos2::new(mid_x + 14.0, r.bottom() - 1.0)],
        white_tick,
    );
}

/// Full 2010s MLG Pro Circuit panel chrome: metallic bevel top/bottom edge, split Team Blue /
/// slanted white center slash / Team Red lightbar, and corner rivet ticks.
pub fn paint_top_glow_line(painter: &egui::Painter, rect: Rect, left_color: Color32, right_color: Color32) {
    let y = rect.top() + 2.0;
    let mid_x = rect.left() + rect.width() * 0.5;
    let slant = 6.0_f32;

    // Split Team Blue / Team Red 4px broadcast top bar with slanted white divider
    painter.add(egui::Shape::convex_polygon(
        vec![
            Pos2::new(rect.left(), rect.top()),
            Pos2::new(mid_x - 3.0 + slant * 0.5, rect.top()),
            Pos2::new(mid_x - 3.0 - slant * 0.5, rect.top() + 4.0),
            Pos2::new(rect.left(), rect.top() + 4.0),
        ],
        left_color,
        Stroke::NONE,
    ));
    painter.add(egui::Shape::convex_polygon(
        vec![
            Pos2::new(mid_x - 2.0 + slant * 0.5, rect.top()),
            Pos2::new(mid_x + 4.0 + slant * 0.5, rect.top()),
            Pos2::new(mid_x + 4.0 - slant * 0.5, rect.top() + 4.0),
            Pos2::new(mid_x - 2.0 - slant * 0.5, rect.top() + 4.0),
        ],
        Color32::from_rgba_unmultiplied(244, 248, 255, 220),
        Stroke::NONE,
    ));
    painter.add(egui::Shape::convex_polygon(
        vec![
            Pos2::new(mid_x + 5.0 + slant * 0.5, rect.top()),
            Pos2::new(rect.right(), rect.top()),
            Pos2::new(rect.right(), rect.top() + 4.0),
            Pos2::new(mid_x + 5.0 - slant * 0.5, rect.top() + 4.0),
        ],
        right_color,
        Stroke::NONE,
    ));

    // Machined metallic bottom shadow bevel
    let _ = y;
    painter.line_segment(
        [
            Pos2::new(rect.left(), rect.bottom() - 0.5),
            Pos2::new(rect.right(), rect.bottom() - 0.5),
        ],
        Stroke::new(1.5_f32, CHROME_LO),
    );
}

/// Paint an unmistakable 2010s MLG Pro Circuit standby screen inside the monitor viewport:
/// diagonal carbon hatch, split Team Blue / Team Red grid, bold geometric Split Shield emblem
/// with white CoD hitmarker ticks, and a glossy beveled metallic broadcast placard.
pub fn paint_standby_hud(painter: &egui::Painter, rect: Rect) {
    let cp = painter.with_clip_rect(rect);
    let mid_x = rect.center().x;

    // 1) Carbon-fiber diagonal hatch across dark monitor surface
    paint_diagonal_carbon_stripes(
        &cp,
        rect,
        16.0,
        2.0,
        Color32::from_rgba_unmultiplied(255, 255, 255, 6),
    );

    // 2) Subtle split Team Blue (left) / Team Red (right) arena floor wash
    let left_rect = Rect::from_min_max(rect.min, Pos2::new(mid_x, rect.bottom()));
    let right_rect = Rect::from_min_max(Pos2::new(mid_x, rect.top()), rect.max);
    cp.rect_filled(
        left_rect,
        CornerRadius::ZERO,
        Color32::from_rgba_unmultiplied(0, 72, 160, 16),
    );
    cp.rect_filled(
        right_rect,
        CornerRadius::ZERO,
        Color32::from_rgba_unmultiplied(180, 14, 38, 16),
    );

    // 3) Tactical broadcast grid lines
    let blue_grid = Color32::from_rgba_unmultiplied(24, 144, 255, 22);
    let red_grid = Color32::from_rgba_unmultiplied(229, 25, 55, 22);
    let step = 48.0;
    let mut x = rect.left() + step;
    while x < rect.right() {
        let stroke = Stroke::new(1.0_f32, if x < mid_x { blue_grid } else { red_grid });
        cp.line_segment([Pos2::new(x, rect.top()), Pos2::new(x, rect.bottom())], stroke);
        x += step;
    }
    let mut y = rect.top() + step;
    while y < rect.bottom() {
        cp.line_segment(
            [Pos2::new(rect.left(), y), Pos2::new(mid_x, y)],
            Stroke::new(1.0_f32, blue_grid),
        );
        cp.line_segment(
            [Pos2::new(mid_x, y), Pos2::new(rect.right(), y)],
            Stroke::new(1.0_f32, red_grid),
        );
        y += step;
    }

    // 4) Iconic diagonal arena speed stripes behind the emblem
    let c = rect.center();
    paint_mlg_slashes(
        &cp,
        c.x - 280.0,
        c.y - 170.0,
        340.0,
        4,
        120.0,
        16.0,
        14.0,
        Color32::from_rgba_unmultiplied(24, 144, 255, 16),
    );
    paint_mlg_slashes(
        &cp,
        c.x + 120.0,
        c.y - 170.0,
        340.0,
        4,
        120.0,
        16.0,
        14.0,
        Color32::from_rgba_unmultiplied(229, 25, 55, 16),
    );

    // 5) Geometric 2010s MLG Pro Circuit Split Shield Emblem
    let sc = c - Vec2::new(0.0, 62.0);
    let sw = 54.0_f32;
    let sh_top = -46.0_f32;
    let sh_mid = 16.0_f32;
    let sh_bot = 52.0_f32;

    // Classic white Call of Duty hitmarker X-ticks around the shield
    let hm_stroke = Stroke::new(3.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 210));
    for (dx, dy) in [(-1.0_f32, -1.0_f32), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
        cp.line_segment(
            [
                sc + Vec2::new(dx * 58.0, dy * 44.0),
                sc + Vec2::new(dx * 76.0, dy * 62.0),
            ],
            hm_stroke,
        );
    }

    // Left Team Blue half-shield
    cp.add(egui::Shape::convex_polygon(
        vec![
            Pos2::new(sc.x - sw, sc.y + sh_top),
            Pos2::new(sc.x, sc.y + sh_top),
            Pos2::new(sc.x, sc.y + sh_bot),
            Pos2::new(sc.x - sw * 0.72, sc.y + sh_mid),
        ],
        MLG_BLUE_DARK,
        Stroke::NONE,
    ));
    // Right Team Red half-shield
    cp.add(egui::Shape::convex_polygon(
        vec![
            Pos2::new(sc.x, sc.y + sh_top),
            Pos2::new(sc.x + sw, sc.y + sh_top),
            Pos2::new(sc.x + sw * 0.72, sc.y + sh_mid),
            Pos2::new(sc.x, sc.y + sh_bot),
        ],
        MLG_RED_DARK,
        Stroke::NONE,
    ));
    // Glossy upper specular band on shield
    cp.add(egui::Shape::convex_polygon(
        vec![
            Pos2::new(sc.x - sw + 3.0, sc.y + sh_top + 3.0),
            Pos2::new(sc.x + sw - 3.0, sc.y + sh_top + 3.0),
            Pos2::new(sc.x + sw * 0.88, sc.y - 6.0),
            Pos2::new(sc.x - sw * 0.88, sc.y - 6.0),
        ],
        Color32::from_rgba_unmultiplied(255, 255, 255, 42),
        Stroke::NONE,
    ));
    // Crisp white/chrome shield outline & center divider
    let shield_outline = vec![
        Pos2::new(sc.x - sw, sc.y + sh_top),
        Pos2::new(sc.x + sw, sc.y + sh_top),
        Pos2::new(sc.x + sw * 0.72, sc.y + sh_mid),
        Pos2::new(sc.x, sc.y + sh_bot),
        Pos2::new(sc.x - sw * 0.72, sc.y + sh_mid),
    ];
    cp.add(egui::Shape::closed_line(
        shield_outline,
        Stroke::new(2.8_f32, Color32::WHITE),
    ));
    cp.line_segment(
        [Pos2::new(sc.x, sc.y + sh_top), Pos2::new(sc.x, sc.y + sh_bot)],
        Stroke::new(2.2_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 210)),
    );
    // Bold condensed emblem letters inside shield with drop shadow
    cp.text(
        sc + Vec2::new(2.0, -2.0),
        Align2::CENTER_CENTER,
        "9000",
        mlg_font(28.0),
        Color32::from_rgba_unmultiplied(0, 0, 0, 180),
    );
    cp.text(
        sc + Vec2::new(0.0, -4.0),
        Align2::CENTER_CENTER,
        "9000",
        mlg_font(28.0),
        Color32::WHITE,
    );

    // 6) Heavy beveled metallic broadcast placard below the shield
    let card_w = (rect.width() - 64.0).clamp(320.0, 540.0);
    let card_h = 98.0_f32;
    let card = Rect::from_center_size(c + Vec2::new(0.0, 56.0), Vec2::new(card_w, card_h));

    // Drop shadow
    cp.rect_filled(
        card.translate(Vec2::new(4.0, 5.0)),
        CornerRadius::ZERO,
        Color32::from_rgba_unmultiplied(0, 0, 0, 160),
    );
    cp.rect_filled(card, CornerRadius::ZERO, Color32::from_rgb(17, 22, 31));
    paint_diagonal_carbon_stripes(
        &cp,
        card,
        10.0,
        1.5,
        Color32::from_rgba_unmultiplied(255, 255, 255, 7),
    );
    // Left Team Blue angled slashes + Right Team Red angled slashes on placard edges
    paint_mlg_slashes(&cp, card.left() + 6.0, card.top() + 4.0, card_h - 8.0, 2, 16.0, 6.0, 5.0, CYAN);
    paint_mlg_slashes(&cp, card.right() - 40.0, card.top() + 4.0, card_h - 8.0, 2, 16.0, 6.0, 5.0, VIOLET);
    paint_gloss_sheen(&cp, card, 14);
    cp.rect_stroke(
        card,
        CornerRadius::ZERO,
        Stroke::new(2.0_f32, CHROME_MID),
        egui::StrokeKind::Inside,
    );
    paint_top_glow_line(&cp, card, CYAN, VIOLET);

    // Placard title with hard drop shadow
    cp.text(
        Pos2::new(card.center().x + 2.0, card.top() + 30.0),
        Align2::CENTER_CENTER,
        "CLIPATRON 9000",
        mlg_font(28.0),
        Color32::BLACK,
    );
    cp.text(
        Pos2::new(card.center().x, card.top() + 28.0),
        Align2::CENTER_CENTER,
        "CLIPATRON 9000",
        mlg_font(28.0),
        Color32::WHITE,
    );

    // Status ribbon inside placard
    let badge = Rect::from_center_size(Pos2::new(card.center().x, card.top() + 56.0), Vec2::new(152.0, 18.0));
    cp.rect_filled(badge, CornerRadius::ZERO, MLG_BLUE_DARK);
    cp.rect_stroke(badge, CornerRadius::ZERO, Stroke::new(1.0_f32, CYAN_BRIGHT), egui::StrokeKind::Inside);
    cp.text(
        badge.center(),
        Align2::CENTER_CENTER,
        "NO VIDEO LOADED",
        mlg_font(11.0),
        Color32::WHITE,
    );

    cp.text(
        Pos2::new(card.center().x, card.bottom() - 15.0),
        Align2::CENTER_CENTER,
        "Paste a video or GIF URL/path above, click Browse, or drop a file here.",
        FontId::proportional(12.0),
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
