use std::sync::{OnceLock, RwLock};

use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Frame, Margin, Pos2, Rect, Stroke, Vec2,
};
use serde::{Deserialize, Serialize};

fn mix_rgb(a: [u8; 3], b: [u8; 3], t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let r = (a[0] as f32 * (1.0 - t) + b[0] as f32 * t).round().clamp(0.0, 255.0) as u8;
    let g = (a[1] as f32 * (1.0 - t) + b[1] as f32 * t).round().clamp(0.0, 255.0) as u8;
    let bl = (a[2] as f32 * (1.0 - t) + b[2] as f32 * t).round().clamp(0.0, 255.0) as u8;
    Color32::from_rgb(r, g, bl)
}

fn scale_rgb(c: [u8; 3], factor: f32) -> Color32 {
    Color32::from_rgb(
        (c[0] as f32 * factor).round().clamp(0.0, 255.0) as u8,
        (c[1] as f32 * factor).round().clamp(0.0, 255.0) as u8,
        (c[2] as f32 * factor).round().clamp(0.0, 255.0) as u8,
    )
}

/// Selectable workspace layout mode (persisted in `settings.json`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum UiLayoutMode {
    #[default]
    Standard,
    Kdenlive,
}

impl UiLayoutMode {
    pub const ALL: [UiLayoutMode; 2] = [UiLayoutMode::Standard, UiLayoutMode::Kdenlive];

    pub fn label(self) -> &'static str {
        match self {
            UiLayoutMode::Standard => "Standard (CLIPATRON9000)",
            UiLayoutMode::Kdenlive => "Kdenlive (NLE Workspace)",
        }
    }
}

/// User-customizable application color scheme (persisted in `settings.json`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThemeColors {
    /// Primary accent (active tabs, buttons, highlights, grid, borders)
    pub primary: [u8; 3],
    /// Secondary accent (transforms, free-floating badges, secondary glow)
    pub secondary: [u8; 3],
    /// Highlight / warm accent (markers, speed zones, amber badges)
    pub highlight: [u8; 3],
    /// Active / status accent (ON toggles, ready badges, success states)
    pub status_active: [u8; 3],
    /// Danger / alert accent (errors, delete, mute/cancel)
    pub danger: [u8; 3],
    /// Deep background (outer window void & monitor canvas)
    pub bg_void: [u8; 3],
    /// Panel surface (cards, sidebars, timeline containers)
    pub bg_panel: [u8; 3],
    /// Primary text color
    pub text_primary: [u8; 3],
}

impl Default for ThemeColors {
    fn default() -> Self {
        Self::garfield_orange()
    }
}

impl ThemeColors {
    pub fn garfield_orange() -> Self {
        Self {
            primary: [255, 132, 0],
            secondary: [255, 174, 34],
            highlight: [255, 196, 68],
            status_active: [0, 224, 148],
            danger: [255, 68, 96],
            bg_void: [8, 8, 10],
            bg_panel: [16, 15, 18],
            text_primary: [246, 240, 232],
        }
    }

    pub fn cyber_cyan() -> Self {
        Self {
            primary: [0, 212, 255],
            secondary: [168, 85, 247],
            highlight: [245, 158, 11],
            status_active: [0, 224, 148],
            danger: [255, 68, 96],
            bg_void: [7, 9, 15],
            bg_panel: [14, 18, 28],
            text_primary: [236, 242, 250],
        }
    }

    pub fn matrix_green() -> Self {
        Self {
            primary: [0, 230, 118],
            secondary: [64, 255, 168],
            highlight: [190, 255, 92],
            status_active: [0, 255, 128],
            danger: [255, 72, 96],
            bg_void: [4, 9, 6],
            bg_panel: [9, 18, 12],
            text_primary: [224, 248, 232],
        }
    }

    pub fn crimson_arcade() -> Self {
        Self {
            primary: [255, 56, 86],
            secondary: [255, 124, 68],
            highlight: [255, 204, 64],
            status_active: [56, 218, 156],
            danger: [255, 48, 72],
            bg_void: [10, 6, 8],
            bg_panel: [20, 12, 16],
            text_primary: [248, 238, 240],
        }
    }

    pub fn ultraviolet() -> Self {
        Self {
            primary: [168, 85, 247],
            secondary: [236, 72, 153],
            highlight: [251, 191, 36],
            status_active: [52, 211, 153],
            danger: [244, 63, 94],
            bg_void: [9, 7, 15],
            bg_panel: [18, 14, 28],
            text_primary: [242, 236, 252],
        }
    }

    pub fn monochrome_pro() -> Self {
        Self {
            primary: [212, 216, 224],
            secondary: [164, 172, 184],
            highlight: [240, 208, 128],
            status_active: [120, 224, 168],
            danger: [240, 92, 108],
            bg_void: [9, 9, 10],
            bg_panel: [18, 18, 20],
            text_primary: [244, 244, 246],
        }
    }

    pub fn kdenlive_breeze_dark() -> Self {
        Self {
            primary: [61, 174, 233],
            secondary: [41, 128, 185],
            highlight: [253, 188, 75],
            status_active: [39, 174, 96],
            danger: [218, 68, 83],
            bg_void: [27, 30, 32],
            bg_panel: [35, 38, 41],
            text_primary: [239, 240, 241],
        }
    }

    pub const PRESETS: [(&'static str, fn() -> Self); 7] = [
        ("Garfield Orange", Self::garfield_orange),
        ("Kdenlive Breeze Dark", Self::kdenlive_breeze_dark),
        ("Cyber Cyan", Self::cyber_cyan),
        ("Matrix Green", Self::matrix_green),
        ("Crimson Arcade", Self::crimson_arcade),
        ("Ultraviolet", Self::ultraviolet),
        ("Monochrome Pro", Self::monochrome_pro),
    ];
}

#[derive(Debug, Clone, Copy)]
struct ResolvedPalette {
    colors: ThemeColors,
    bg_void: Color32,
    bg_panel: Color32,
    bg_well: Color32,
    bg_monitor: Color32,
    bg_btn_idle: Color32,
    border_deck: Color32,
    border_well: Color32,
    cyan: Color32,
    cyan_bright: Color32,
    cyan_fill: Color32,
    cyan_dim_bg: Color32,
    violet: Color32,
    violet_dim_bg: Color32,
    emerald: Color32,
    emerald_bright: Color32,
    emerald_fill: Color32,
    emerald_btn: Color32,
    amber: Color32,
    crimson: Color32,
    crimson_fill: Color32,
    crimson_bg: Color32,
    crimson_text: Color32,
    text_primary: Color32,
    text_secondary: Color32,
    text_muted: Color32,
}

impl ResolvedPalette {
    fn from_colors(c: ThemeColors) -> Self {
        let p = c.primary;
        let s = c.secondary;
        let h = c.highlight;
        let st = c.status_active;
        let d = c.danger;
        let v = c.bg_void;
        let pn = c.bg_panel;
        let tx = c.text_primary;
        Self {
            colors: c,
            bg_void: Color32::from_rgb(v[0], v[1], v[2]),
            bg_panel: Color32::from_rgb(pn[0], pn[1], pn[2]),
            bg_well: mix_rgb(v, pn, 0.45),
            bg_monitor: scale_rgb(v, 0.65),
            bg_btn_idle: mix_rgb(pn, p, 0.09),
            border_deck: mix_rgb(pn, p, 0.28),
            border_well: mix_rgb(pn, p, 0.17),
            cyan: Color32::from_rgb(p[0], p[1], p[2]),
            cyan_bright: mix_rgb(p, [255, 255, 255], 0.44),
            cyan_fill: mix_rgb(v, p, 0.64),
            cyan_dim_bg: mix_rgb(v, p, 0.16),
            violet: Color32::from_rgb(s[0], s[1], s[2]),
            violet_dim_bg: mix_rgb(v, s, 0.16),
            emerald: Color32::from_rgb(st[0], st[1], st[2]),
            emerald_bright: mix_rgb(st, [255, 255, 255], 0.50),
            emerald_fill: mix_rgb(v, st, 0.22),
            emerald_btn: mix_rgb(v, st, 0.55),
            amber: Color32::from_rgb(h[0], h[1], h[2]),
            crimson: Color32::from_rgb(d[0], d[1], d[2]),
            crimson_fill: mix_rgb(v, d, 0.64),
            crimson_bg: mix_rgb(v, d, 0.16),
            crimson_text: mix_rgb(d, [255, 255, 255], 0.56),
            text_primary: Color32::from_rgb(tx[0], tx[1], tx[2]),
            text_secondary: mix_rgb(tx, pn, 0.28),
            text_muted: mix_rgb(tx, pn, 0.54),
        }
    }
}

fn palette_lock() -> &'static RwLock<ResolvedPalette> {
    static LOCK: OnceLock<RwLock<ResolvedPalette>> = OnceLock::new();
    LOCK.get_or_init(|| RwLock::new(ResolvedPalette::from_colors(ThemeColors::default())))
}

fn layout_lock() -> &'static RwLock<UiLayoutMode> {
    static LOCK: OnceLock<RwLock<UiLayoutMode>> = OnceLock::new();
    LOCK.get_or_init(|| RwLock::new(UiLayoutMode::Standard))
}

pub fn set_ui_layout(mode: UiLayoutMode) {
    if let Ok(mut guard) = layout_lock().write() {
        *guard = mode;
    }
}

#[inline]
pub fn ui_layout() -> UiLayoutMode {
    *layout_lock().read().unwrap_or_else(|e| e.into_inner())
}

#[inline]
pub fn is_kdenlive_ui() -> bool {
    ui_layout() == UiLayoutMode::Kdenlive
}

#[inline]
fn pal() -> ResolvedPalette {
    *palette_lock().read().unwrap_or_else(|e| e.into_inner())
}

pub fn set_colors(colors: ThemeColors) {
    if let Ok(mut guard) = palette_lock().write() {
        *guard = ResolvedPalette::from_colors(colors);
    }
}

#[allow(dead_code)]
pub fn current_colors() -> ThemeColors {
    pal().colors
}

#[inline] pub fn bg_void() -> Color32 { pal().bg_void }
#[inline] pub fn bg_panel() -> Color32 { pal().bg_panel }
#[inline] pub fn bg_well() -> Color32 { pal().bg_well }
#[inline] pub fn bg_monitor() -> Color32 { pal().bg_monitor }
#[inline] pub fn bg_btn_idle() -> Color32 { pal().bg_btn_idle }

#[inline] pub fn border_deck() -> Color32 { pal().border_deck }
#[inline] pub fn border_well() -> Color32 { pal().border_well }

#[inline] pub fn cyan() -> Color32 { pal().cyan }
#[inline] pub fn cyan_bright() -> Color32 { pal().cyan_bright }
#[inline] pub fn cyan_fill() -> Color32 { pal().cyan_fill }
#[inline] pub fn cyan_dim_bg() -> Color32 { pal().cyan_dim_bg }

#[inline] pub fn violet() -> Color32 { pal().violet }
#[inline] pub fn violet_dim_bg() -> Color32 { pal().violet_dim_bg }

#[inline] pub fn emerald() -> Color32 { pal().emerald }
#[inline] pub fn emerald_bright() -> Color32 { pal().emerald_bright }
#[inline] pub fn emerald_fill() -> Color32 { pal().emerald_fill }
#[inline] pub fn emerald_btn() -> Color32 { pal().emerald_btn }

#[inline] pub fn amber() -> Color32 { pal().amber }

#[inline] pub fn crimson() -> Color32 { pal().crimson }
#[inline] pub fn crimson_fill() -> Color32 { pal().crimson_fill }
#[inline] pub fn crimson_bg() -> Color32 { pal().crimson_bg }
#[inline] pub fn crimson_text() -> Color32 { pal().crimson_text }

#[inline] pub fn text_primary() -> Color32 { pal().text_primary }
#[inline] pub fn text_secondary() -> Color32 { pal().text_secondary }
#[inline] pub fn text_muted() -> Color32 { pal().text_muted }

pub fn deck_frame() -> Frame {
    let p = pal();
    let kden = is_kdenlive_ui();
    Frame::new()
        .fill(p.bg_panel)
        .stroke(Stroke::new(
            1.0_f32,
            if kden {
                mix_rgb(p.colors.bg_panel, p.colors.text_primary, 0.14)
            } else {
                p.border_deck
            },
        ))
        .corner_radius(CornerRadius::same(if kden { 2 } else { 6 }))
}

pub fn well_frame() -> Frame {
    let p = pal();
    let kden = is_kdenlive_ui();
    Frame::new()
        .fill(p.bg_well)
        .stroke(Stroke::new(
            1.0_f32,
            if kden {
                mix_rgb(p.colors.bg_panel, p.colors.text_primary, 0.11)
            } else {
                p.border_well
            },
        ))
        .corner_radius(CornerRadius::same(if kden { 2 } else { 5 }))
        .inner_margin(Margin::same(if kden { 6 } else { 8 }))
}

/// Classic Kdenlive flat Qt QDockWidget title bar.
pub fn kdenlive_dock_header(ui: &mut egui::Ui, title: &str, right_badge: Option<&str>) {
    let p = pal();
    let hdr_bg = mix_rgb(p.colors.bg_panel, p.colors.text_primary, 0.06);
    let hdr_border = mix_rgb(p.colors.bg_panel, p.colors.text_primary, 0.14);
    Frame::new()
        .fill(hdr_bg)
        .stroke(Stroke::new(1.0_f32, hdr_border))
        .corner_radius(CornerRadius::same(1))
        .inner_margin(Margin::symmetric(8, 3))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(title)
                        .strong()
                        .size(11.5)
                        .color(p.text_primary),
                );
                if let Some(badge) = right_badge {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            egui::RichText::new(badge)
                                .monospace()
                                .size(10.5)
                                .color(p.text_secondary),
                        );
                    });
                }
            });
        });
}

pub fn telemetry_badge_frame() -> Frame {
    let p = pal();
    Frame::new()
        .fill(p.bg_well)
        .stroke(Stroke::new(1.0_f32, p.border_deck))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(Margin::symmetric(8, 5))
}

pub fn section_heading(title: &str) -> egui::RichText {
    egui::RichText::new(title)
        .strong()
        .size(12.0)
        .color(cyan())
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
pub const FONT_NOTO_EGYPTIAN_HIEROGLYPHS: &[u8] =
    include_bytes!("../assets/fonts/NotoSansEgyptianHieroglyphs-Regular.ttf");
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
    ("noto_egyptian_hieroglyphs", FONT_NOTO_EGYPTIAN_HIEROGLYPHS),
    ("noto_emoji", FONT_NOTO_EMOJI),
];

/// Build egui `FontDefinitions` with full embedded multilingual, symbol, math, and emoji fallbacks.
pub fn build_ui_font_definitions() -> egui::FontDefinitions {
    let mut fonts = egui::FontDefinitions::default();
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
    fonts
}

pub fn install_ui_fallback_fonts(ctx: &egui::Context) {
    ctx.set_fonts(build_ui_font_definitions());
}

/// Apply the active CLIPATRON9000 visuals + install embedded multilingual/emoji fallback fonts.
pub fn apply_futuristic_theme(ctx: &egui::Context) {
    install_ui_fallback_fonts(ctx);
    apply_theme_visuals(ctx);
}

/// Live-update egui visuals from the active `ThemeColors` palette & `UiLayoutMode` without reloading fonts.
pub fn apply_theme_visuals(ctx: &egui::Context) {
    let p = pal();
    let kden = is_kdenlive_ui();
    let mut visuals = egui::Visuals::dark();

    let win_r = if kden { 2 } else { 6 };
    let wdg_r = if kden { 2 } else { 4 };
    let idle_border = if kden {
        mix_rgb(p.colors.bg_panel, p.colors.text_primary, 0.16)
    } else {
        p.border_deck
    };
    let well_border = if kden {
        mix_rgb(p.colors.bg_panel, p.colors.text_primary, 0.12)
    } else {
        p.border_well
    };

    visuals.window_fill = p.bg_panel;
    visuals.panel_fill = p.bg_void;
    visuals.faint_bg_color = p.bg_well;
    visuals.extreme_bg_color = p.bg_well;
    visuals.code_bg_color = p.bg_well;

    visuals.window_stroke = Stroke::new(1.0_f32, idle_border);
    visuals.window_corner_radius = CornerRadius::same(win_r);
    visuals.menu_corner_radius = CornerRadius::same(wdg_r);

    visuals.override_text_color = None;
    visuals.hyperlink_color = p.cyan;
    visuals.warn_fg_color = p.amber;
    visuals.error_fg_color = p.crimson;

    visuals.selection.bg_fill = mix_rgb(p.colors.bg_void, p.colors.primary, 0.52);
    visuals.selection.stroke = Stroke::new(1.0_f32, p.cyan);

    visuals.widgets.noninteractive.bg_fill = p.bg_panel;
    visuals.widgets.noninteractive.weak_bg_fill = p.bg_well;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, well_border);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, p.text_secondary);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(wdg_r);

    visuals.widgets.inactive.bg_fill = if kden {
        mix_rgb(p.colors.bg_panel, p.colors.text_primary, 0.05)
    } else {
        p.bg_btn_idle
    };
    visuals.widgets.inactive.weak_bg_fill = visuals.widgets.inactive.bg_fill;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, idle_border);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(wdg_r);

    let hover_bg = mix_rgb(p.colors.bg_panel, p.colors.primary, 0.18);
    visuals.widgets.hovered.bg_fill = hover_bg;
    visuals.widgets.hovered.weak_bg_fill = hover_bg;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, p.cyan);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.2_f32, Color32::WHITE);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(wdg_r);

    let active_bg = mix_rgb(p.colors.bg_void, p.colors.primary, 0.42);
    visuals.widgets.active.bg_fill = active_bg;
    visuals.widgets.active.weak_bg_fill = active_bg;
    visuals.widgets.active.bg_stroke = Stroke::new(1.2_f32, p.cyan_bright);
    visuals.widgets.active.fg_stroke = Stroke::new(1.5_f32, Color32::WHITE);
    visuals.widgets.active.corner_radius = CornerRadius::same(wdg_r);

    let open_bg = mix_rgb(p.colors.bg_panel, p.colors.primary, 0.14);
    visuals.widgets.open.bg_fill = open_bg;
    visuals.widgets.open.weak_bg_fill = open_bg;
    visuals.widgets.open.bg_stroke = Stroke::new(1.0_f32, p.cyan);
    visuals.widgets.open.fg_stroke = Stroke::new(1.0_f32, p.cyan_bright);
    visuals.widgets.open.corner_radius = CornerRadius::same(wdg_r);

    visuals.slider_trailing_fill = true;

    ctx.set_visuals(visuals);

    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = if kden {
        Vec2::new(5.0, 4.0)
    } else {
        Vec2::new(7.0, 5.0)
    };
    style.spacing.button_padding = if kden {
        Vec2::new(6.0, 3.0)
    } else {
        Vec2::new(8.0, 4.0)
    };
    ctx.set_style(style);
}

/// Subtle gradient glow line along the top edge of a panel (suppressed in Kdenlive flat dock mode).
pub fn paint_top_glow_line(
    painter: &egui::Painter,
    rect: Rect,
    left_color: Color32,
    right_color: Color32,
) {
    if is_kdenlive_ui() {
        return;
    }
    let steps = 24;
    let y = rect.top() + 1.0;
    let x0 = rect.left() + 8.0;
    let x1 = rect.right() - 8.0;
    if x1 <= x0 {
        return;
    }
    for i in 0..steps {
        let t0 = i as f32 / steps as f32;
        let t1 = (i + 1) as f32 / steps as f32;
        let tm = (t0 + t1) * 0.5;
        let fade = (tm * std::f32::consts::PI).sin().powf(0.45);
        let r = (left_color.r() as f32 * (1.0 - tm) + right_color.r() as f32 * tm) as u8;
        let g = (left_color.g() as f32 * (1.0 - tm) + right_color.g() as f32 * tm) as u8;
        let b = (left_color.b() as f32 * (1.0 - tm) + right_color.b() as f32 * tm) as u8;
        let a = (fade * 175.0) as u8;
        let sx0 = x0 + (x1 - x0) * t0;
        let sx1 = x0 + (x1 - x0) * t1;
        painter.line_segment(
            [Pos2::new(sx0, y), Pos2::new(sx1, y)],
            Stroke::new(1.5_f32, Color32::from_rgba_unmultiplied(r, g, b, a)),
        );
    }
}

/// OG sleek L-brackets framing the video monitor corners.
pub fn paint_hud_brackets(painter: &egui::Painter, rect: Rect, arm_len: f32, color: Color32) {
    let inset = 6.0;
    let r = rect.shrink(inset);
    if r.width() < arm_len * 2.5 || r.height() < arm_len * 2.5 {
        return;
    }
    let stroke = Stroke::new(1.5_f32, color);
    painter.line_segment([r.left_top(), Pos2::new(r.left() + arm_len, r.top())], stroke);
    painter.line_segment([r.left_top(), Pos2::new(r.left(), r.top() + arm_len)], stroke);
    painter.line_segment([r.right_top(), Pos2::new(r.right() - arm_len, r.top())], stroke);
    painter.line_segment([r.right_top(), Pos2::new(r.right(), r.top() + arm_len)], stroke);
    painter.line_segment([r.left_bottom(), Pos2::new(r.left() + arm_len, r.bottom())], stroke);
    painter.line_segment([r.left_bottom(), Pos2::new(r.left(), r.bottom() - arm_len)], stroke);
    painter.line_segment([r.right_bottom(), Pos2::new(r.right() - arm_len, r.bottom())], stroke);
    painter.line_segment([r.right_bottom(), Pos2::new(r.right(), r.bottom() - arm_len)], stroke);
}

/// Return `c` with its alpha channel replaced by `alpha`.
pub fn with_alpha(c: Color32, alpha: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), alpha)
}

/// Paint the dark monitor background + subtle themed coordinate grid inside `rect`.
pub fn paint_monitor_grid(painter: &egui::Painter, rect: Rect) {
    let p = pal();
    let cp = painter.with_clip_rect(rect);
    cp.rect_filled(rect, CornerRadius::same(4), p.bg_monitor);

    let grid_color = Color32::from_rgba_unmultiplied(p.cyan.r(), p.cyan.g(), p.cyan.b(), 16);
    let grid_stroke = Stroke::new(1.0_f32, grid_color);
    let step = 34.0;
    let mut x = rect.left() + step;
    while x < rect.right() {
        cp.line_segment(
            [Pos2::new(x, rect.top()), Pos2::new(x, rect.bottom())],
            grid_stroke,
        );
        x += step;
    }
    let mut y = rect.top() + step;
    while y < rect.bottom() {
        cp.line_segment(
            [Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)],
            grid_stroke,
        );
        y += step;
    }
}

/// Clean empty-workspace placeholder with subtle themed grid, target rings, optional HUD brackets & wrapped centered copy.
pub fn paint_empty_workspace_hud(
    painter: &egui::Painter,
    rect: Rect,
    title: &str,
    subtitle: &str,
    hint: &str,
    draw_brackets: bool,
) {
    let p = pal();
    let kden = is_kdenlive_ui();
    if kden {
        let cp = painter.with_clip_rect(rect);
        cp.rect_filled(rect, CornerRadius::same(2), p.bg_monitor);
        let c = rect.center();
        let max_text_w = (rect.width() - 48.0).max(140.0);
        cp.text(
            c - Vec2::new(0.0, 22.0),
            Align2::CENTER_CENTER,
            title,
            FontId::proportional(16.0),
            p.text_primary,
        );
        let sub_galley = cp.fonts(|f| {
            let mut job = egui::text::LayoutJob::simple(
                subtitle.to_owned(),
                FontId::proportional(12.5),
                p.text_secondary,
                max_text_w,
            );
            job.halign = egui::Align::Center;
            f.layout_job(job)
        });
        let sub_y = c.y + 4.0;
        cp.galley(Pos2::new(c.x, sub_y), sub_galley.clone(), p.text_secondary);
        let hint_galley = cp.fonts(|f| {
            let mut job = egui::text::LayoutJob::simple(
                hint.to_owned(),
                FontId::proportional(11.5),
                p.text_muted,
                max_text_w,
            );
            job.halign = egui::Align::Center;
            f.layout_job(job)
        });
        cp.galley(
            Pos2::new(c.x, sub_y + sub_galley.size().y + 6.0),
            hint_galley,
            p.text_muted,
        );
        return;
    }

    paint_monitor_grid(painter, rect);
    let cp = painter.with_clip_rect(rect);

    if draw_brackets {
        paint_hud_brackets(
            &cp,
            rect,
            22.0,
            Color32::from_rgba_unmultiplied(p.cyan.r(), p.cyan.g(), p.cyan.b(), 135),
        );
    }

    let c = rect.center();
    let ring_center = c - Vec2::new(0.0, 34.0);
    cp.circle_stroke(
        ring_center,
        42.0,
        Stroke::new(
            1.0_f32,
            Color32::from_rgba_unmultiplied(p.cyan.r(), p.cyan.g(), p.cyan.b(), 42),
        ),
    );
    cp.circle_stroke(
        ring_center,
        58.0,
        Stroke::new(
            1.0_f32,
            Color32::from_rgba_unmultiplied(p.violet.r(), p.violet.g(), p.violet.b(), 28),
        ),
    );

    cp.text(
        ring_center,
        Align2::CENTER_CENTER,
        title,
        FontId::monospace(21.0),
        p.cyan_bright,
    );

    let max_text_w = (rect.width() - 48.0).max(140.0);
    let sub_galley = cp.fonts(|f| {
        let mut job = egui::text::LayoutJob::simple(
            subtitle.to_owned(),
            FontId::proportional(13.5),
            p.text_primary,
            max_text_w,
        );
        job.halign = egui::Align::Center;
        f.layout_job(job)
    });
    let sub_y = c.y + 8.0;
    cp.galley(
        Pos2::new(c.x, sub_y),
        sub_galley.clone(),
        p.text_primary,
    );

    let hint_galley = cp.fonts(|f| {
        let mut job = egui::text::LayoutJob::simple(
            hint.to_owned(),
            FontId::proportional(12.0),
            p.text_secondary,
            max_text_w,
        );
        job.halign = egui::Align::Center;
        f.layout_job(job)
    });
    let hint_y = sub_y + sub_galley.size().y + 8.0;
    cp.galley(
        Pos2::new(c.x, hint_y),
        hint_galley,
        p.text_secondary,
    );
}

/// Clip Editor empty-viewport placeholder sharing the same grid + target rings.
pub fn paint_standby_hud(painter: &egui::Painter, rect: Rect) {
    paint_empty_workspace_hud(
        painter,
        rect,
        "CLIPATRON9000",
        "No Video Loaded",
        "Paste a video or GIF URL/path above, click Browse, or drop a file here.",
        false,
    );
}

/// Embedded PNG bytes of the CLIPATRON9000 application icon.
pub const APP_ICON_PNG: &[u8] = include_bytes!("../assets/icon.png");

/// Render the embedded app icon inside `rect` (or fall back cleanly if unavailable).
#[allow(dead_code)]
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
            Color32::from_rgb(252, 244, 232),
            Stroke::new(1.2_f32, cyan()),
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
        bg_void(),
        Stroke::new(1.0_f32, border_deck()),
        egui::StrokeKind::Inside,
    );

    let wire = Stroke::new((s * 0.068).max(1.25), cyan());
    let wire_hi = Stroke::new((s * 0.068).max(1.25), cyan_bright());
    let wire_lo = Stroke::new((s * 0.068).max(1.25), violet());

    let r = s * 0.11;
    painter.circle_stroke(p(0.29, 0.33), r, wire_hi);
    painter.circle_stroke(p(0.29, 0.67), r, wire);
    painter.line_segment([p(0.37, 0.61), p(0.81, 0.29)], wire);
    painter.line_segment([p(0.37, 0.39), p(0.81, 0.71)], wire_lo);
    let piv = p(0.52, 0.50);
    painter.circle(
        piv,
        (s * 0.055).max(1.8),
        bg_void(),
        Stroke::new(1.1_f32, cyan_bright()),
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
            '←', '→', '↔', '−', '■', '●', '▣', '▲', '▶', '▼', '◀', '♪', '✓', '✗', '✦', '°', '±', '²', '×',
            '–', '—', '•', '…', '∑', '∞', '√', '≠', '🔥', '😂',
            // European: Latin-Ext, Vietnamese, Greek, Cyrillic
            'é', 'ñ', 'ü', 'ß', 'Ł', 'ệ', 'Ω', 'π', 'Ж', 'Я',
            // East Asian: Japanese (Hiragana, Katakana, Kanji), Simplified & Traditional Chinese, Korean Hangul
            'こ', 'ん', 'カ', 'タ', '世', '界', '繁', '體', '안', '녕', '한', '글',
            // Middle East: Arabic, Hebrew
            'م', 'ر', 'ש', 'ל',
            // South & Southeast Asia: Devanagari, Bengali, Thai, Tamil, Telugu, Kannada, Gujarati, Gurmukhi, Oriya, Malayalam, Sinhala, Khmer, Lao, Myanmar
            'न', 'ব', 'ส', 'த', 'త', 'ಕ', 'ગ', 'ਪ', 'ଓ', 'മ', 'ස', 'ក', 'ສ', 'မ',
            // Caucasus, Africa & Ancient Scripts: Georgian, Armenian, Ethiopic, Egyptian Hieroglyphs
            'ა', 'Ա', 'ሰ', '𓀀', '𓂀', '𓋹',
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
