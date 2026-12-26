use std::collections::{HashMap, HashSet};
use std::fs;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use ab_glyph::{point, Font, FontRef, FontVec, GlyphId, PxScale, ScaleFont};
use image::{ImageFormat, Rgba, RgbaImage};
use serde::{Deserialize, Serialize};

use crate::overlay::{
    apply_transform_effects_to_pose, evaluate_keyframes_pose, EvaluatedOverlayPose,
    OverlayKeyframe, OverlayTransformEffect, OverlayTransformKind,
};
#[cfg(test)]
use crate::overlay::apply_timed_transform_to_keyframes;

const FONT_CONDENSED_BOLD: &[u8] = include_bytes!("../assets/fonts/NotoSans-CondensedBold.ttf");
const FONT_IMPACT_BLACK: &[u8] = include_bytes!("../assets/fonts/NotoSans-CondensedBlack.ttf");
const FONT_MODERN_BOLD: &[u8] = crate::theme::FONT_NOTO_SANS_BOLD;
const FONT_CLASSIC_SERIF: &[u8] = include_bytes!("../assets/fonts/Caladea-Bold.ttf");
const FONT_CREEPSTER: &[u8] = include_bytes!("../assets/fonts/Creepster-Regular.ttf");
const FONT_RUBIK_GLITCH: &[u8] = include_bytes!("../assets/fonts/RubikGlitch-Regular.ttf");
const FONT_NOSIFER: &[u8] = include_bytes!("../assets/fonts/Nosifer-Regular.ttf");
const FONT_BUTCHERMAN: &[u8] = include_bytes!("../assets/fonts/Butcherman-Regular.ttf");
const FONT_METAL_MANIA: &[u8] = include_bytes!("../assets/fonts/MetalMania-Regular.ttf");
const FONT_BANGERS: &[u8] = include_bytes!("../assets/fonts/Bangers-Regular.ttf");
const FONT_PRESS_START_2P: &[u8] = include_bytes!("../assets/fonts/PressStart2P-Regular.ttf");
const FONT_PERMANENT_MARKER: &[u8] = include_bytes!("../assets/fonts/PermanentMarker-Regular.ttf");
const FONT_UNIFRAKTUR: &[u8] = include_bytes!("../assets/fonts/UnifrakturMaguntia-Book.ttf");
const FONT_BUNGEE_SHADE: &[u8] = include_bytes!("../assets/fonts/BungeeShade-Regular.ttf");
const FONT_HELLS_KITTCHEN: &[u8] = include_bytes!("../assets/fonts/HellsKittchenDevilGod.ttf");
const FONT_EARWIG_FACTORY: &[u8] = include_bytes!("../assets/fonts/EarwigFactory.otf");
const FONT_BUBBLE_BEACH: &[u8] = include_bytes!("../assets/fonts/BubbleBeach.otf");
const FONT_COWBOY_OUTLAW: &[u8] = include_bytes!("../assets/fonts/CowboyOutlaw.otf");
const FONT_GROOVY_BINGO: &[u8] = include_bytes!("../assets/fonts/GroovyBingo.otf");
const FONT_CRAYON_LIBRE: &[u8] = include_bytes!("../assets/fonts/CrayonLibre.ttf");
const FONT_HERO_KING: &[u8] = include_bytes!("../assets/fonts/HeroKing.ttf");
const FONT_GLITCH_GOBLIN: &[u8] = include_bytes!("../assets/fonts/GlitchGoblin.ttf");
const FONT_FRIGHTMARE: &[u8] = include_bytes!("../assets/fonts/Frightmare.otf");
const FONT_CYBERWAVE_2000: &[u8] = include_bytes!("../assets/fonts/Cyberwave2000.otf");
const FONT_KRAMERIZED: &[u8] = include_bytes!("../assets/fonts/Kramerized.otf");
const FONT_MANGO_SCRIBBLE: &[u8] = include_bytes!("../assets/fonts/MangoScribble.otf");
const FONT_FACON: &[u8] = include_bytes!("../assets/fonts/Facon.ttf");
const FONT_LA_MULANA: &[u8] = include_bytes!("../assets/fonts/La_Mulana.ttf");
const FONT_EGYPTIAN_HIEROGLYPHS: &[u8] = crate::theme::FONT_NOTO_EGYPTIAN_HIEROGLYPHS;
const FONT_OPENMOJI_BLACK: &[u8] = include_bytes!("../assets/fonts/OpenMoji-black-glyf.ttf");
const NOTO_3D_EMOJI_PACK: &[u8] = include_bytes!("../assets/fonts/noto-3d-emoji.pack");
const NOTO_COLOR_2D_PACK: &[u8] = include_bytes!("../assets/fonts/noto-color-2d.pack");
const TWEMOJI_PACK: &[u8] = include_bytes!("../assets/fonts/twemoji.pack");

static MULTILINGUAL_FALLBACK_FONT_VECS: OnceLock<Vec<FontVec>> = OnceLock::new();
static OPENMOJI_FONT: OnceLock<Option<FontVec>> = OnceLock::new();
static NOTO_3D_ATLAS: OnceLock<ColorEmojiAtlas> = OnceLock::new();
static NOTO_2D_ATLAS: OnceLock<ColorEmojiAtlas> = OnceLock::new();
static TWEMOJI_ATLAS: OnceLock<ColorEmojiAtlas> = OnceLock::new();

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum EmojiStyle {
    #[default]
    #[serde(alias = "DeepFried", alias = "NeonGlitch", alias = "ToxicGreen")]
    Color3D,
    NotoColor2D,
    Twemoji,
    OpenMojiSketch,
    Monochrome,
}

impl EmojiStyle {
    pub const ALL: [EmojiStyle; 5] = [
        EmojiStyle::Color3D,
        EmojiStyle::NotoColor2D,
        EmojiStyle::Twemoji,
        EmojiStyle::OpenMojiSketch,
        EmojiStyle::Monochrome,
    ];

    pub fn label(self) -> &'static str {
        match self {
            EmojiStyle::Color3D => "Noto 3D Color",
            EmojiStyle::NotoColor2D => "Noto Color 2D",
            EmojiStyle::Twemoji => "Twemoji",
            EmojiStyle::OpenMojiSketch => "OpenMoji Sketch",
            EmojiStyle::Monochrome => "Noto Monochrome",
        }
    }
}

struct ColorEmojiAtlas {
    data: &'static [u8],
    /// Canonical FE0F-stripped Unicode codepoint sequence -> (glyph_idx, requires_fe0f).
    sequences: HashMap<Vec<u32>, (u16, bool)>,
    max_seq_len: usize,
    glyph_offsets: Vec<(u32, u32)>,
    decoded_cache: Mutex<HashMap<u16, Arc<RgbaImage>>>,
}

impl ColorEmojiAtlas {
    fn load(data: &'static [u8]) -> Self {
        assert!(
            data.len() >= 20 && &data[0..4] == b"N3DE",
            "embedded emoji .pack header is invalid"
        );
        let read_u32 = |off: usize| -> u32 {
            u32::from_le_bytes([data[off], data[off + 1], data[off + 2], data[off + 3]])
        };
        let read_u16 = |off: usize| -> u16 { u16::from_le_bytes([data[off], data[off + 1]]) };

        let _version = read_u32(4);
        let glyph_count = read_u32(8) as usize;
        let seq_count = read_u32(12) as usize;
        let _emoji_px = read_u32(16);

        let mut pos = 20usize;
        let mut sequences = HashMap::with_capacity(seq_count);
        let mut max_seq_len = 1usize;
        for _ in 0..seq_count {
            let glyph_idx = read_u16(pos);
            let len = data[pos + 2] as usize;
            let flags = data[pos + 3];
            pos += 4;
            let mut cps = Vec::with_capacity(len);
            for _ in 0..len {
                cps.push(read_u32(pos));
                pos += 4;
            }
            max_seq_len = max_seq_len.max(len);
            sequences.insert(cps, (glyph_idx, (flags & 1) != 0));
        }

        let mut glyph_offsets = Vec::with_capacity(glyph_count);
        for _ in 0..glyph_count {
            let off = read_u32(pos);
            let len = read_u32(pos + 4);
            pos += 8;
            glyph_offsets.push((off, len));
        }

        Self {
            data,
            sequences,
            max_seq_len,
            glyph_offsets,
            decoded_cache: Mutex::new(HashMap::new()),
        }
    }

    fn decode_glyph(&self, glyph_idx: u16) -> Option<Arc<RgbaImage>> {
        if let Ok(cache) = self.decoded_cache.lock() {
            if let Some(img) = cache.get(&glyph_idx) {
                return Some(Arc::clone(img));
            }
        }
        let &(off, len) = self.glyph_offsets.get(glyph_idx as usize)?;
        let start = off as usize;
        let end = start.checked_add(len as usize)?;
        let slice = self.data.get(start..end)?;
        let decoded = image::load_from_memory_with_format(slice, ImageFormat::WebP)
            .ok()?
            .to_rgba8();
        let arc = Arc::new(decoded);
        if let Ok(mut cache) = self.decoded_cache.lock() {
            if cache.len() > 512 {
                cache.clear();
            }
            cache.insert(glyph_idx, Arc::clone(&arc));
        }
        Some(arc)
    }
}

fn color_emoji_atlas(style: EmojiStyle) -> Option<&'static ColorEmojiAtlas> {
    match style {
        EmojiStyle::Color3D => Some(NOTO_3D_ATLAS.get_or_init(|| ColorEmojiAtlas::load(NOTO_3D_EMOJI_PACK))),
        EmojiStyle::NotoColor2D => Some(NOTO_2D_ATLAS.get_or_init(|| ColorEmojiAtlas::load(NOTO_COLOR_2D_PACK))),
        EmojiStyle::Twemoji => Some(TWEMOJI_ATLAS.get_or_init(|| ColorEmojiAtlas::load(TWEMOJI_PACK))),
        EmojiStyle::Monochrome | EmojiStyle::OpenMojiSketch => None,
    }
}

#[derive(Debug, Clone, Copy)]
enum LineToken {
    Char(char),
    ColorEmoji(u16),
}

fn tokenize_line(line: &str, emoji_style: EmojiStyle) -> Vec<(LineToken, usize, usize)> {
    let mut out = Vec::new();
    let indexed: Vec<(usize, char)> = line.char_indices().collect();
    let n = indexed.len();
    let Some(atlas) = color_emoji_atlas(emoji_style) else {
        for (idx, &(byte_start, ch)) in indexed.iter().enumerate() {
            if is_ignorable_text_char(ch) {
                continue;
            }
            let byte_end = if idx + 1 < n {
                indexed[idx + 1].0
            } else {
                line.len()
            };
            out.push((LineToken::Char(ch), byte_start, byte_end));
        }
        return out;
    };
    let mut i = 0usize;
    let mut cand: Vec<u32> = Vec::with_capacity(atlas.max_seq_len.min(16));
    while i < n {
        let (byte_start, ch) = indexed[i];
        if is_ignorable_text_char(ch) {
            i += 1;
            continue;
        }

        // Greedy longest-match canonical emoji sequence lookup (skipping U+FE0F, honoring U+FE0E)
        cand.clear();
        let mut best: Option<(u16, usize)> = None;
        let mut j = i;
        let mut has_fe0f = false;
        while j < n && cand.len() < atlas.max_seq_len {
            let c = indexed[j].1;
            if c == '\u{FE0F}' {
                has_fe0f = true;
                j += 1;
                continue;
            }
            if c == '\u{FE0E}' {
                break;
            }
            cand.push(c as u32);
            j += 1;
            // Absorb trailing U+FE0F variation selectors attached to this codepoint
            let mut k = j;
            let mut local_fe0f = has_fe0f;
            let mut blocked_fe0e = false;
            while k < n {
                match indexed[k].1 {
                    '\u{FE0F}' => {
                        local_fe0f = true;
                        k += 1;
                    }
                    '\u{FE0E}' => {
                        blocked_fe0e = true;
                        break;
                    }
                    _ => break,
                }
            }
            if !blocked_fe0e {
                if let Some(&(gid, req_fe0f)) = atlas.sequences.get(&cand) {
                    if !req_fe0f || local_fe0f {
                        best = Some((gid, k));
                    }
                }
            }
            has_fe0f = local_fe0f;
            j = k;
            if blocked_fe0e {
                break;
            }
        }

        if let Some((gid, next_i)) = best {
            let byte_end = if next_i < n {
                indexed[next_i].0
            } else {
                line.len()
            };
            out.push((LineToken::ColorEmoji(gid), byte_start, byte_end));
            i = next_i;
        } else {
            let byte_end = if i + 1 < n {
                indexed[i + 1].0
            } else {
                line.len()
            };
            out.push((LineToken::Char(ch), byte_start, byte_end));
            i += 1;
        }
    }
    out
}

fn emoji_display_px(font_px: f32) -> f32 {
    (font_px * 1.04).max(8.0)
}

fn emoji_advance_px(font_px: f32) -> f32 {
    emoji_display_px(font_px) * 1.08
}

fn multilingual_fallback_fonts() -> &'static [FontVec] {
    MULTILINGUAL_FALLBACK_FONT_VECS.get_or_init(|| {
        crate::theme::MULTILINGUAL_FALLBACK_FONTS
            .iter()
            .filter_map(|(_, bytes)| FontVec::try_from_vec(bytes.to_vec()).ok())
            .collect()
    })
}

fn is_ignorable_text_char(ch: char) -> bool {
    matches!(ch, '\u{FE0E}' | '\u{FE0F}' | '\u{200D}' | '\u{200B}')
}

fn openmoji_font() -> Option<&'static FontVec> {
    OPENMOJI_FONT
        .get_or_init(|| FontVec::try_from_vec(FONT_OPENMOJI_BLACK.to_vec()).ok())
        .as_ref()
}

fn is_emoji_like_char(ch: char) -> bool {
    let cp = ch as u32;
    (0x203C..=0x3299).contains(&cp) || (0x1F000..=0x1FAFF).contains(&cp)
}

fn resolve_glyph_for_char_with_emoji_style<'a>(
    primary: &'a FontVec,
    ch: char,
    emoji_style: EmojiStyle,
) -> (&'a FontVec, GlyphId) {
    if emoji_style == EmojiStyle::OpenMojiSketch && is_emoji_like_char(ch) {
        if let Some(om) = openmoji_font() {
            let gid = om.glyph_id(ch);
            if gid != GlyphId(0) {
                return (om, gid);
            }
        }
    }
    resolve_glyph_for_char(primary, ch)
}

fn ascii_to_egyptian_hieroglyph(ch: char) -> Option<char> {
    match ch.to_ascii_uppercase() {
        'A' => Some('\u{1313F}'), // 𓄿 Egyptian vulture
        'B' => Some('\u{130C0}'), // 𓃀 Foot
        'C' => Some('\u{133A1}'), // 𓎡 Basket with handle
        'D' => Some('\u{130A7}'), // 𓂧 Hand
        'E' => Some('\u{131CB}'), // 𓇋 Flowering reed
        'F' => Some('\u{13191}'), // 𓆑 Horned viper
        'G' => Some('\u{133BC}'), // 𓎼 Jar stand
        'H' => Some('\u{13254}'), // 𓉔 Reed shelter
        'I' => Some('\u{131CC}'), // 𓇌 Two reeds
        'J' => Some('\u{13193}'), // 𓆓 Cobra
        'K' => Some('\u{133A1}'), // 𓎡 Basket with handle
        'L' => Some('\u{130ED}'), // 𓃭 Recumbent lion
        'M' => Some('\u{13153}'), // 𓅓 Owl
        'N' => Some('\u{13216}'), // 𓈖 Water ripple
        'O' => Some('\u{1336F}'), // 𓍯 Lasso
        'P' => Some('\u{132AA}'), // 𓊪 Stool
        'Q' => Some('\u{1320E}'), // 𓈎 Hill slope
        'R' => Some('\u{1308B}'), // 𓂋 Mouth
        'S' => Some('\u{132F4}'), // 𓋴 Folded cloth
        'T' => Some('\u{133CF}'), // 𓏏 Bread loaf
        'U' => Some('\u{13171}'), // 𓅱 Quail chick
        'V' => Some('\u{13191}'), // 𓆑 Horned viper
        'W' => Some('\u{13171}'), // 𓅱 Quail chick
        'X' => Some('\u{1340D}'), // 𓐍 Placenta / sieve
        'Y' => Some('\u{131CC}'), // 𓇌 Two reeds
        'Z' => Some('\u{13283}'), // 𓊃 Door bolt
        '0' => Some('\u{131F3}'), // 𓇳 Sun disk
        '1' => Some('\u{133FA}'), // 𓏺 One stroke
        '2' => Some('\u{133FB}'), // 𓏻 Two strokes
        '3' => Some('\u{133FC}'), // 𓏼 Three strokes
        '4' => Some('\u{133FD}'), // 𓏽 Four strokes
        '5' => Some('\u{133FE}'), // 𓏾 Five strokes
        '6' => Some('\u{133FF}'), // 𓏿 Six strokes
        '7' => Some('\u{13400}'), // 𓐀 Seven strokes
        '8' => Some('\u{13401}'), // 𓐁 Eight strokes
        '9' => Some('\u{13402}'), // 𓐂 Nine strokes
        '!' => Some('\u{132F9}'), // 𓋹 Ankh
        '?' => Some('\u{13080}'), // 𓂀 Eye of Horus
        _ => None,
    }
}

static BUILTIN_EGYPTIAN_FONT: OnceLock<Arc<FontVec>> = OnceLock::new();

fn resolve_glyph_for_char<'a>(primary: &'a FontVec, ch: char) -> (&'a FontVec, GlyphId) {
    // When the user explicitly selects the built-in Egyptian Hieroglyphs font, transliterate
    // ASCII letters & digits into authentic Egyptian hieroglyphs while leaving Pan-Unicode
    // system fonts (which may also contain U+13080) untouched.
    if ch.is_ascii()
        && BUILTIN_EGYPTIAN_FONT
            .get()
            .is_some_and(|eg| std::ptr::eq(primary, eg.as_ref()))
    {
        if let Some(hch) = ascii_to_egyptian_hieroglyph(ch) {
            let hgid = primary.glyph_id(hch);
            if hgid != GlyphId(0) {
                return (primary, hgid);
            }
        }
    }
    let gid = primary.glyph_id(ch);
    if gid != GlyphId(0) {
        return (primary, gid);
    }
    // Walk our complete embedded multilingual, symbol, math, and emoji fallback chain
    // (Latin/Cyrillic/Greek/Vietnamese, Symbols 1+2, Math, CJK, Korean, Arabic, Hebrew,
    // Indic, SE Asian, Georgian, Armenian, Ethiopic, Egyptian Hieroglyphs, Emoji) so no
    // character ever renders as tofu.
    for fb in multilingual_fallback_fonts() {
        let fgid = fb.glyph_id(ch);
        if fgid != GlyphId(0) {
            return (fb, fgid);
        }
    }
    (primary, GlyphId(0))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BuiltinFont {
    CondensedBold,
    ImpactBlack,
    ModernBold,
    ClassicSerif,
    Creepster,
    RubikGlitch,
    Nosifer,
    Butcherman,
    MetalMania,
    Bangers,
    PressStart2P,
    PermanentMarker,
    Unifraktur,
    BungeeShade,
    HellsKittchen,
    #[serde(alias = "HitMePunk", alias = "Freakshow")]
    EarwigFactory,
    BubbleBeach,
    CowboyOutlaw,
    GroovyBingo,
    CrayonLibre,
    HeroKing,
    GlitchGoblin,
    Frightmare,
    Cyberwave2000,
    Kramerized,
    MangoScribble,
    Facon,
    LaMulana,
    EgyptianHieroglyphs,
}

impl BuiltinFont {
    pub const ALL: [BuiltinFont; 29] = [
        BuiltinFont::CondensedBold,
        BuiltinFont::ImpactBlack,
        BuiltinFont::ModernBold,
        BuiltinFont::ClassicSerif,
        BuiltinFont::Bangers,
        BuiltinFont::BubbleBeach,
        BuiltinFont::CowboyOutlaw,
        BuiltinFont::GroovyBingo,
        BuiltinFont::CrayonLibre,
        BuiltinFont::HeroKing,
        BuiltinFont::HellsKittchen,
        BuiltinFont::EarwigFactory,
        BuiltinFont::GlitchGoblin,
        BuiltinFont::Frightmare,
        BuiltinFont::Cyberwave2000,
        BuiltinFont::Kramerized,
        BuiltinFont::MangoScribble,
        BuiltinFont::Facon,
        BuiltinFont::LaMulana,
        BuiltinFont::EgyptianHieroglyphs,
        BuiltinFont::Creepster,
        BuiltinFont::RubikGlitch,
        BuiltinFont::Nosifer,
        BuiltinFont::Butcherman,
        BuiltinFont::MetalMania,
        BuiltinFont::PressStart2P,
        BuiltinFont::PermanentMarker,
        BuiltinFont::Unifraktur,
        BuiltinFont::BungeeShade,
    ];

    pub fn label(self) -> &'static str {
        match self {
            BuiltinFont::CondensedBold => "Condensed Bold",
            BuiltinFont::ImpactBlack => "Impact Black",
            BuiltinFont::ModernBold => "Modern Sans Bold",
            BuiltinFont::ClassicSerif => "Classic Serif Bold",
            BuiltinFont::Bangers => "Bangers (Comic)",
            BuiltinFont::BubbleBeach => "Beachday (Cartoon Bubble)",
            BuiltinFont::CowboyOutlaw => "Cowboy Outlaw (Western)",
            BuiltinFont::GroovyBingo => "Aesthetic Bingo (70s Groovy)",
            BuiltinFont::CrayonLibre => "Crayon Libre (Kids Crayon)",
            BuiltinFont::HeroKing => "Hero King (Pirate/Fantasy)",
            BuiltinFont::HellsKittchen => "Hells Kittchen Devil God",
            BuiltinFont::EarwigFactory => "Earwig Factory (Ransom)",
            BuiltinFont::GlitchGoblin => "Glitch Goblin (Glitch)",
            BuiltinFont::Frightmare => "Frightmare (Melting)",
            BuiltinFont::Cyberwave2000 => "Cyberwave 2000 (Retro)",
            BuiltinFont::Kramerized => "Kramerized (Wacky Cartoon)",
            BuiltinFont::MangoScribble => "Mango Scribble (Doodle)",
            BuiltinFont::Facon => "Facon (Sliced Speed)",
            BuiltinFont::LaMulana => "La-Mulana (Ancient Runes)",
            BuiltinFont::EgyptianHieroglyphs => "Egyptian Hieroglyphs",
            BuiltinFont::Creepster => "Creepster (Horror)",
            BuiltinFont::RubikGlitch => "Rubik Glitch",
            BuiltinFont::Nosifer => "Nosifer (Dripping)",
            BuiltinFont::Butcherman => "Butcherman (Jagged)",
            BuiltinFont::MetalMania => "Metal Mania",
            BuiltinFont::PressStart2P => "Press Start 2P (Pixel)",
            BuiltinFont::PermanentMarker => "Permanent Marker",
            BuiltinFont::Unifraktur => "Unifraktur (Gothic)",
            BuiltinFont::BungeeShade => "Bungee Shade (3D)",
        }
    }

    pub fn bytes(self) -> &'static [u8] {
        match self {
            BuiltinFont::CondensedBold => FONT_CONDENSED_BOLD,
            BuiltinFont::ImpactBlack => FONT_IMPACT_BLACK,
            BuiltinFont::ModernBold => FONT_MODERN_BOLD,
            BuiltinFont::ClassicSerif => FONT_CLASSIC_SERIF,
            BuiltinFont::Bangers => FONT_BANGERS,
            BuiltinFont::BubbleBeach => FONT_BUBBLE_BEACH,
            BuiltinFont::CowboyOutlaw => FONT_COWBOY_OUTLAW,
            BuiltinFont::GroovyBingo => FONT_GROOVY_BINGO,
            BuiltinFont::CrayonLibre => FONT_CRAYON_LIBRE,
            BuiltinFont::HeroKing => FONT_HERO_KING,
            BuiltinFont::HellsKittchen => FONT_HELLS_KITTCHEN,
            BuiltinFont::EarwigFactory => FONT_EARWIG_FACTORY,
            BuiltinFont::GlitchGoblin => FONT_GLITCH_GOBLIN,
            BuiltinFont::Frightmare => FONT_FRIGHTMARE,
            BuiltinFont::Cyberwave2000 => FONT_CYBERWAVE_2000,
            BuiltinFont::Kramerized => FONT_KRAMERIZED,
            BuiltinFont::MangoScribble => FONT_MANGO_SCRIBBLE,
            BuiltinFont::Facon => FONT_FACON,
            BuiltinFont::LaMulana => FONT_LA_MULANA,
            BuiltinFont::EgyptianHieroglyphs => FONT_EGYPTIAN_HIEROGLYPHS,
            BuiltinFont::Creepster => FONT_CREEPSTER,
            BuiltinFont::RubikGlitch => FONT_RUBIK_GLITCH,
            BuiltinFont::Nosifer => FONT_NOSIFER,
            BuiltinFont::Butcherman => FONT_BUTCHERMAN,
            BuiltinFont::MetalMania => FONT_METAL_MANIA,
            BuiltinFont::PressStart2P => FONT_PRESS_START_2P,
            BuiltinFont::PermanentMarker => FONT_PERMANENT_MARKER,
            BuiltinFont::Unifraktur => FONT_UNIFRAKTUR,
            BuiltinFont::BungeeShade => FONT_BUNGEE_SHADE,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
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

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TextStyleFlags {
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strikethrough: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum BannerPosition {
    #[default]
    Above,
    Below,
    Left,
    Right,
}

impl BannerPosition {
    pub const ALL: [BannerPosition; 4] = [
        BannerPosition::Above,
        BannerPosition::Below,
        BannerPosition::Left,
        BannerPosition::Right,
    ];

    pub fn label(self) -> &'static str {
        match self {
            BannerPosition::Above => "Above",
            BannerPosition::Below => "Below",
            BannerPosition::Left => "Left",
            BannerPosition::Right => "Right",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum TextAlign {
    Left,
    #[default]
    Center,
    Right,
}

impl TextAlign {
    pub const ALL: [TextAlign; 3] = [TextAlign::Left, TextAlign::Center, TextAlign::Right];

    pub fn label(self) -> &'static str {
        match self {
            TextAlign::Left => "Left",
            TextAlign::Center => "Center",
            TextAlign::Right => "Right",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TextBackgroundSettings {
    pub enabled: bool,
    pub color: [u8; 3],
    pub opacity: f32,
    pub padding_px: f32,
    pub corner_radius_px: f32,
}

impl Default for TextBackgroundSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            color: [0, 0, 0],
            opacity: 0.72,
            padding_px: 10.0,
            corner_radius_px: 6.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum TextAnimationKind {
    #[default]
    None,
    SlamTop,
    SlamBottom,
    SlideTop,
    SlideBottom,
    SlideLeft,
    SlideRight,
    PopIn,
    Typewriter,
    Bounce,
}

impl TextAnimationKind {
    pub const ALL: [TextAnimationKind; 10] = [
        TextAnimationKind::None,
        TextAnimationKind::SlamTop,
        TextAnimationKind::SlamBottom,
        TextAnimationKind::SlideTop,
        TextAnimationKind::SlideBottom,
        TextAnimationKind::SlideLeft,
        TextAnimationKind::SlideRight,
        TextAnimationKind::PopIn,
        TextAnimationKind::Typewriter,
        TextAnimationKind::Bounce,
    ];

    /// Transition / entrance animations applicable to any image, GIF, or video overlay (all except Typewriter).
    pub const OVERLAY_ALL: [TextAnimationKind; 9] = [
        TextAnimationKind::None,
        TextAnimationKind::SlamTop,
        TextAnimationKind::SlamBottom,
        TextAnimationKind::SlideTop,
        TextAnimationKind::SlideBottom,
        TextAnimationKind::SlideLeft,
        TextAnimationKind::SlideRight,
        TextAnimationKind::PopIn,
        TextAnimationKind::Bounce,
    ];

    pub fn label(self) -> &'static str {
        match self {
            TextAnimationKind::None => "None",
            TextAnimationKind::SlamTop => "Slam Top",
            TextAnimationKind::SlamBottom => "Slam Bottom",
            TextAnimationKind::SlideTop => "Slide Top",
            TextAnimationKind::SlideBottom => "Slide Bottom",
            TextAnimationKind::SlideLeft => "Slide Left",
            TextAnimationKind::SlideRight => "Slide Right",
            TextAnimationKind::PopIn => "Pop In",
            TextAnimationKind::Typewriter => "Typewriter",
            TextAnimationKind::Bounce => "Bounce",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub struct TextBlockStyle {
    pub font: Option<FontChoice>,
    pub style: TextStyleFlags,
    pub uppercase: bool,
    pub emoji_style: Option<EmojiStyle>,
    pub text_align: TextAlign,
}

fn default_anim_dur() -> f32 {
    0.55
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TextOutlineSettings {
    pub enabled: bool,
    pub thickness: f32,
    pub color: [u8; 3],
    #[serde(default = "default_true")]
    pub outline_emojis: bool,
}

impl TextOutlineSettings {
    pub const fn off() -> Self {
        Self {
            enabled: false,
            thickness: 1.0,
            color: [0, 0, 0],
            outline_emojis: true,
        }
    }

    pub const fn on_default() -> Self {
        Self {
            enabled: true,
            thickness: 1.0,
            color: [0, 0, 0],
            outline_emojis: true,
        }
    }

    pub fn hash_into(&self, h: &mut impl Hasher) {
        self.enabled.hash(h);
        self.thickness.to_bits().hash(h);
        self.color.hash(h);
        self.outline_emojis.hash(h);
    }
}

impl Default for TextOutlineSettings {
    fn default() -> Self {
        Self::on_default()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TextVisualFx {
    pub blur: f32,      // 0.0..=2.0 (0 = off)
    pub rgb_split: f32, // 0.0..=2.0 (0 = off)
    pub invert: bool,
    pub grayscale: bool,
    pub shake: f32, // 0.0..=2.0 (0 = off)
}

impl Default for TextVisualFx {
    fn default() -> Self {
        Self {
            blur: 0.0,
            rgb_split: 0.0,
            invert: false,
            grayscale: false,
            shake: 0.0,
        }
    }
}

impl TextVisualFx {
    pub fn is_active(&self) -> bool {
        self.has_pixel_fx() || self.has_motion_fx()
    }

    pub fn has_pixel_fx(&self) -> bool {
        self.blur > 0.01 || self.rgb_split > 0.01 || self.invert || self.grayscale
    }

    pub fn has_motion_fx(&self) -> bool {
        self.shake > 0.01
    }

    pub fn active_tags(&self) -> Vec<&'static str> {
        let mut out = Vec::new();
        if self.blur > 0.01 {
            out.push("Blur");
        }
        if self.rgb_split > 0.01 {
            out.push("RGB");
        }
        if self.invert {
            out.push("Inv");
        }
        if self.grayscale {
            out.push("Gray");
        }
        if self.shake > 0.01 {
            out.push("Shake");
        }
        out
    }

    pub fn hash_into(&self, h: &mut impl Hasher) {
        self.blur.to_bits().hash(h);
        self.rgb_split.to_bits().hash(h);
        self.invert.hash(h);
        self.grayscale.hash(h);
        self.shake.to_bits().hash(h);
    }
}

fn default_true() -> bool {
    true
}

fn default_one() -> f32 {
    1.0
}

fn default_poster_border_color() -> [u8; 3] {
    [255, 255, 255]
}

fn default_poster_title_color() -> [u8; 3] {
    [255, 255, 255]
}

fn default_poster_subtitle_color() -> [u8; 3] {
    [232, 232, 232]
}

fn default_poster_border_px() -> f32 {
    3.0
}

fn default_poster_gap_px() -> f32 {
    5.0
}

fn default_poster_pad_pct() -> f32 {
    0.10
}

fn default_poster_title_style() -> TextBlockStyle {
    TextBlockStyle {
        font: Some(FontChoice::Builtin(BuiltinFont::ClassicSerif)),
        emoji_style: None,
        style: TextStyleFlags::default(),
        uppercase: false,
        text_align: TextAlign::Center,
    }
}

fn default_poster_subtitle_style() -> TextBlockStyle {
    TextBlockStyle {
        font: Some(FontChoice::Builtin(BuiltinFont::ClassicSerif)),
        emoji_style: None,
        style: TextStyleFlags::default(),
        uppercase: false,
        text_align: TextAlign::Center,
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FloatingTextItem {
    pub id: u64,
    pub text: String,
    pub pos_x: f32,        // 0.0..=1.0 normalized center X (clamped -0.5..=1.5)
    pub pos_y: f32,        // 0.0..=1.0 normalized center Y (clamped -0.5..=1.5)
    pub size_scale: f32,   // font size scale multiplier
    pub rotation_deg: f32, // clockwise degrees (-180..=180)
    pub opacity: f32,      // 0.0..=1.0
    pub text_color: [u8; 3],
    pub outline: TextOutlineSettings,
    pub enabled: bool,
    #[serde(default = "default_true")]
    pub wrap: bool,
    pub style: TextStyleFlags,
    /// Optional per-text timeline visibility (OFF by default -> visible for entire clip).
    pub timed: bool,
    pub start_secs: Option<f64>,
    pub end_secs: Option<f64>,
    /// Timed motion/transform keyframes, tracked applied transforms, fades, and per-text visual FX.
    pub keyframes: Vec<OverlayKeyframe>,
    pub applied_transforms: Vec<OverlayTransformEffect>,
    pub fade_in_secs: f64,
    pub fade_out_secs: f64,
    pub visual_fx: TextVisualFx,
    #[serde(default)]
    pub item_effects: Vec<crate::effects::VideoEffect>,
    #[serde(default)]
    pub block_style: TextBlockStyle,
    #[serde(default)]
    pub background: TextBackgroundSettings,
    #[serde(default)]
    pub animation: TextAnimationKind,
    #[serde(default = "default_anim_dur")]
    pub anim_duration_secs: f32,
}

impl FloatingTextItem {
    pub fn has_motion_animation(&self) -> bool {
        self.keyframes.len() >= 2
            || self.applied_transforms.iter().any(|t| t.enabled)
            || self.fade_in_secs > 0.005
            || self.fade_out_secs > 0.005
            || self.visual_fx.has_motion_fx()
            || self.animation != TextAnimationKind::None
            || self.item_effects.iter().any(|e| e.enabled)
    }

    pub fn base_pose(&self) -> EvaluatedOverlayPose {
        EvaluatedOverlayPose {
            pos_x: self.pos_x,
            pos_y: self.pos_y,
            scale: self.size_scale,
            rotation_deg: self.rotation_deg,
            opacity: self.opacity,
        }
    }

    pub fn evaluate_pose_at(
        &self,
        t_secs: f64,
        clip_start_secs: f64,
        clip_end_secs: f64,
    ) -> EvaluatedOverlayPose {
        let mut pose = evaluate_keyframes_pose(
            self.base_pose(),
            &self.keyframes,
            0.0,
            0.0,
            self.start_secs,
            self.end_secs,
            t_secs,
            clip_start_secs,
            clip_end_secs,
        );
        apply_transform_effects_to_pose(&mut pose, &self.applied_transforms, t_secs, 0.05, 100.0);
        if self.visual_fx.shake > 0.01 {
            let amp = (0.018 * self.visual_fx.shake.clamp(0.0, 50.0)).min(0.45);
            pose.pos_x += (t_secs as f32 * 53.0).sin() * amp;
            pose.pos_y += (t_secs as f32 * 67.0).cos() * amp;
        }
        if !self.item_effects.is_empty() {
            let ifx = crate::effects::evaluate_effects_preview(&self.item_effects, t_secs);
            pose.scale *= ifx.zoom_factor.clamp(1.0, 5.0);
            pose.pos_x += ifx.shake_offset_norm.0;
            pose.pos_y += ifx.shake_offset_norm.1;
        }
        let ov_start = if self.timed {
            self.start_secs.unwrap_or(clip_start_secs)
        } else {
            clip_start_secs
        };
        let ov_end = if self.timed {
            self.end_secs
                .or_else(|| (clip_end_secs > 0.0).then_some(clip_end_secs))
        } else {
            (clip_end_secs > 0.0).then_some(clip_end_secs)
        };
        let mut fade = 1.0_f32;
        if self.fade_in_secs > 0.005 {
            let dt = (t_secs - ov_start).max(0.0);
            fade = fade.min((dt / self.fade_in_secs).clamp(0.0, 1.0) as f32);
        }
        if self.fade_out_secs > 0.005 {
            if let Some(e) = ov_end {
                let dt = (e - t_secs).max(0.0);
                fade = fade.min((dt / self.fade_out_secs).clamp(0.0, 1.0) as f32);
            }
        }
        pose.opacity = (pose.opacity * fade).clamp(0.0, 1.0);
        pose
    }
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CaptionConfig {
    pub mode: CaptionMode,
    pub last_active_mode: CaptionMode,
    /// Independent layer flags allowing multiple text types (Above Banner + Top/Bottom + Free Floating) simultaneously.
    pub above_enabled: bool,
    pub top_bottom_enabled: bool,
    pub free_enabled: bool,
    pub caption_text: String,
    pub top_text: String,
    pub bottom_text: String,
    pub free_text: String,
    pub banner_grow_height: bool,
    pub free_position: bool,
    #[serde(default = "default_true")]
    pub free_wrap: bool,
    pub pos_x: f32, // 0.0..=1.0 normalized center X on video
    pub pos_y: f32, // 0.0..=1.0 normalized center Y on video
    pub free_rotation_deg: f32,
    pub free_primary_opacity: f32,
    pub extra_free_texts: Vec<FloatingTextItem>,
    pub uppercase: bool,
    pub style: TextStyleFlags,
    pub top_bottom_timed: bool,
    pub top_bottom_start_secs: Option<f64>,
    pub top_bottom_end_secs: Option<f64>,
    pub top_bottom_keyframes: Vec<OverlayKeyframe>,
    pub top_bottom_applied_transforms: Vec<OverlayTransformEffect>,
    pub top_bottom_fade_in_secs: f64,
    pub top_bottom_fade_out_secs: f64,
    pub free_primary_timed: bool,
    pub free_primary_start_secs: Option<f64>,
    pub free_primary_end_secs: Option<f64>,
    pub free_primary_keyframes: Vec<OverlayKeyframe>,
    pub free_primary_applied_transforms: Vec<OverlayTransformEffect>,
    pub free_primary_fade_in_secs: f64,
    pub free_primary_fade_out_secs: f64,
    pub free_primary_fx: TextVisualFx,
    #[serde(default)]
    pub top_bottom_item_effects: Vec<crate::effects::VideoEffect>,
    #[serde(default)]
    pub free_primary_item_effects: Vec<crate::effects::VideoEffect>,
    #[serde(default)]
    pub banner_position: BannerPosition,
    #[serde(default)]
    pub above_block_style: TextBlockStyle,
    #[serde(default)]
    pub top_bottom_block_style: TextBlockStyle,
    #[serde(default)]
    pub free_primary_block_style: TextBlockStyle,
    #[serde(default)]
    pub free_primary_bg: TextBackgroundSettings,
    #[serde(default)]
    pub free_primary_anim: TextAnimationKind,
    #[serde(default = "default_anim_dur")]
    pub free_primary_anim_duration: f32,
    pub font: FontChoice,
    pub emoji_style: EmojiStyle,
    /// Font size scale multiplier for Top Banner (`AboveContent`) and Top/Bottom (`OnContent`) captions.
    pub size_scale: f32,
    /// Independent font size scale multiplier for primary freeform text (`free_text`),
    /// kept separate from `size_scale` so resizing freeform text never alters caption size.
    #[serde(default = "default_one")]
    pub free_size_scale: f32,
    /// Independent font colors & outline settings per text type.
    pub above_text_color: [u8; 3],
    pub top_bottom_text_color: [u8; 3],
    pub free_text_color: [u8; 3],
    pub banner_bg_color: [u8; 3],
    pub above_outline: TextOutlineSettings,
    pub top_bottom_outline: TextOutlineSettings,
    pub free_primary_outline: TextOutlineSettings,
    /// Demotivational poster frame mode: centers the video in a dark matte with a crisp border
    /// and centered large Title + Subtitle underneath.
    #[serde(default)]
    pub poster_enabled: bool,
    #[serde(default)]
    pub poster_title: String,
    #[serde(default)]
    pub poster_subtitle: String,
    #[serde(default)]
    pub poster_bg_color: [u8; 3],
    #[serde(default = "default_poster_border_color")]
    pub poster_border_color: [u8; 3],
    #[serde(default = "default_poster_title_color")]
    pub poster_title_color: [u8; 3],
    #[serde(default = "default_poster_subtitle_color")]
    pub poster_subtitle_color: [u8; 3],
    #[serde(default = "default_one")]
    pub poster_title_scale: f32,
    #[serde(default = "default_one")]
    pub poster_subtitle_scale: f32,
    #[serde(default = "default_poster_border_px")]
    pub poster_border_px: f32,
    #[serde(default = "default_poster_gap_px")]
    pub poster_gap_px: f32,
    #[serde(default = "default_poster_pad_pct")]
    pub poster_pad_pct: f32,
    #[serde(default = "default_poster_title_style")]
    pub poster_title_style: TextBlockStyle,
    #[serde(default = "default_poster_subtitle_style")]
    pub poster_subtitle_style: TextBlockStyle,
}

impl Default for CaptionConfig {
    fn default() -> Self {
        Self {
            mode: CaptionMode::Off,
            last_active_mode: CaptionMode::AboveContent,
            above_enabled: false,
            top_bottom_enabled: false,
            free_enabled: false,
            caption_text: String::new(),
            top_text: String::new(),
            bottom_text: String::new(),
            free_text: String::new(),
            banner_grow_height: true,
            free_position: false,
            free_wrap: true,
            pos_x: 0.5,
            pos_y: 0.5,
            free_rotation_deg: 0.0,
            free_primary_opacity: 1.0,
            extra_free_texts: Vec::new(),
            uppercase: false,
            style: TextStyleFlags::default(),
            top_bottom_timed: false,
            top_bottom_start_secs: None,
            top_bottom_end_secs: None,
            top_bottom_keyframes: Vec::new(),
            top_bottom_applied_transforms: Vec::new(),
            top_bottom_fade_in_secs: 0.0,
            top_bottom_fade_out_secs: 0.0,
            free_primary_timed: false,
            free_primary_start_secs: None,
            free_primary_end_secs: None,
            free_primary_keyframes: Vec::new(),
            free_primary_applied_transforms: Vec::new(),
            free_primary_fade_in_secs: 0.0,
            free_primary_fade_out_secs: 0.0,
            free_primary_fx: TextVisualFx::default(),
            top_bottom_item_effects: Vec::new(),
            free_primary_item_effects: Vec::new(),
            banner_position: BannerPosition::Above,
            above_block_style: TextBlockStyle::default(),
            top_bottom_block_style: TextBlockStyle::default(),
            free_primary_block_style: TextBlockStyle::default(),
            free_primary_bg: TextBackgroundSettings::default(),
            free_primary_anim: TextAnimationKind::None,
            free_primary_anim_duration: 0.55,
            font: FontChoice::Builtin(BuiltinFont::CondensedBold),
            emoji_style: EmojiStyle::Color3D,
            size_scale: 1.0,
            free_size_scale: 1.0,
            above_text_color: [0, 0, 0],
            top_bottom_text_color: [255, 255, 255],
            free_text_color: [255, 255, 255],
            banner_bg_color: [255, 255, 255],
            above_outline: TextOutlineSettings::off(),
            top_bottom_outline: TextOutlineSettings::on_default(),
            free_primary_outline: TextOutlineSettings::on_default(),
            poster_enabled: false,
            poster_title: String::new(),
            poster_subtitle: String::new(),
            poster_bg_color: [0, 0, 0],
            poster_border_color: default_poster_border_color(),
            poster_title_color: default_poster_title_color(),
            poster_subtitle_color: default_poster_subtitle_color(),
            poster_title_scale: 1.0,
            poster_subtitle_scale: 1.0,
            poster_border_px: default_poster_border_px(),
            poster_gap_px: default_poster_gap_px(),
            poster_pad_pct: default_poster_pad_pct(),
            poster_title_style: default_poster_title_style(),
            poster_subtitle_style: default_poster_subtitle_style(),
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
    #[cfg(test)]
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

    pub fn is_above_enabled(&self) -> bool {
        self.mode != CaptionMode::Off
            && (self.above_enabled
                || (!self.poster_enabled && self.mode == CaptionMode::AboveContent))
    }

    pub fn is_top_bottom_enabled(&self) -> bool {
        self.mode != CaptionMode::Off
            && (self.top_bottom_enabled
                || (!self.poster_enabled
                    && self.mode == CaptionMode::OnContent
                    && !self.free_position))
    }

    pub fn is_free_enabled(&self) -> bool {
        self.mode != CaptionMode::Off
            && (self.free_enabled
                || (!self.poster_enabled
                    && self.mode == CaptionMode::OnContent
                    && self.free_position)
                || self
                    .extra_free_texts
                    .iter()
                    .any(|it| it.enabled && !it.text.trim().is_empty()))
    }

    pub fn is_poster_enabled(&self) -> bool {
        self.mode != CaptionMode::Off && self.poster_enabled
    }

    pub fn has_any_timed_text(&self) -> bool {
        if self.mode == CaptionMode::Off {
            return false;
        }
        (self.is_top_bottom_enabled()
            && (self.top_bottom_timed
                || self.top_bottom_start_secs.is_some()
                || self.top_bottom_end_secs.is_some()
                || self.has_top_bottom_motion()))
            || (self.is_free_enabled()
                && (self.free_primary_timed
                    || self.free_primary_start_secs.is_some()
                    || self.free_primary_end_secs.is_some()
                    || self.has_free_primary_motion()))
            || self.extra_free_texts.iter().any(|it| {
                it.enabled
                    && (it.timed
                        || it.start_secs.is_some()
                        || it.end_secs.is_some()
                        || it.has_motion_animation())
            })
    }

    pub fn has_top_bottom_motion(&self) -> bool {
        self.top_bottom_timed
            && (self.top_bottom_keyframes.len() >= 2
                || self.top_bottom_applied_transforms.iter().any(|t| t.enabled)
                || self.top_bottom_fade_in_secs > 0.005
                || self.top_bottom_fade_out_secs > 0.005)
    }

    pub fn has_free_primary_motion(&self) -> bool {
        self.free_primary_keyframes.len() >= 2
            || self
                .free_primary_applied_transforms
                .iter()
                .any(|t| t.enabled)
            || self.free_primary_fade_in_secs > 0.005
            || self.free_primary_fade_out_secs > 0.005
            || self.free_primary_fx.has_motion_fx()
            || self.free_primary_anim != TextAnimationKind::None
            || self.free_primary_item_effects.iter().any(|e| e.enabled)
    }

    pub fn has_any_outline(&self) -> bool {
        (self.is_above_enabled() && self.above_outline.enabled)
            || (self.is_top_bottom_enabled() && self.top_bottom_outline.enabled)
            || (self.is_free_enabled()
                && (self.free_primary_outline.enabled
                    || self
                        .extra_free_texts
                        .iter()
                        .any(|it| it.enabled && it.outline.enabled)))
    }

    /// Completely remove the primary freeform text block from both the canvas and the timeline.
    /// If additional freeform text blocks exist, promotes the first one into the primary slot so
    /// no `#1 (empty)` ghost slot is left behind; otherwise resets all primary timing/motion/FX
    /// fields and turns Free Floating mode cleanly OFF (syncing legacy `mode` / `free_position`).
    pub fn delete_free_primary(&mut self) {
        if !self.extra_free_texts.is_empty() {
            let next = self.extra_free_texts.remove(0);
            self.free_text = next.text;
            self.pos_x = next.pos_x;
            self.pos_y = next.pos_y;
            self.free_size_scale = next.size_scale;
            self.free_rotation_deg = next.rotation_deg;
            self.free_primary_opacity = next.opacity;
            self.free_text_color = next.text_color;
            self.free_primary_outline = next.outline;
            self.free_wrap = next.wrap;
            self.free_primary_timed = next.timed;
            self.free_primary_start_secs = next.start_secs;
            self.free_primary_end_secs = next.end_secs;
            self.free_primary_keyframes = next.keyframes;
            self.free_primary_applied_transforms = next.applied_transforms;
            self.free_primary_fade_in_secs = next.fade_in_secs;
            self.free_primary_fade_out_secs = next.fade_out_secs;
            self.free_primary_fx = next.visual_fx;
            self.free_primary_item_effects = next.item_effects;
            self.free_primary_block_style = next.block_style;
            self.free_primary_bg = next.background;
            self.free_primary_anim = next.animation;
            self.free_primary_anim_duration = next.anim_duration_secs;
            self.free_enabled =
                next.enabled || self.extra_free_texts.iter().any(|it| it.enabled);
        } else {
            self.free_text.clear();
            self.free_primary_timed = false;
            self.free_primary_start_secs = None;
            self.free_primary_end_secs = None;
            self.free_primary_keyframes.clear();
            self.free_primary_applied_transforms.clear();
            self.free_primary_fade_in_secs = 0.0;
            self.free_primary_fade_out_secs = 0.0;
            self.free_primary_fx = TextVisualFx::default();
            self.free_primary_item_effects.clear();
            self.free_primary_bg = TextBackgroundSettings::default();
            self.free_primary_anim = TextAnimationKind::None;
            self.free_primary_anim_duration = 0.55;
            self.free_enabled = false;
            self.free_position = false;
            if self.mode == CaptionMode::OnContent && !self.top_bottom_enabled {
                if self.above_enabled {
                    self.mode = CaptionMode::AboveContent;
                } else {
                    self.mode = CaptionMode::Off;
                }
            }
        }
    }

    /// Remove an extra freeform text block by id; if no active freeform content remains at all,
    /// disables Free Floating cleanly so no empty ghost block lingers on the timeline.
    pub fn delete_extra_free(&mut self, id: u64) {
        self.extra_free_texts.retain(|it| it.id != id);
        if self.extra_free_texts.is_empty()
            && self.free_text.trim().is_empty()
            && !self.free_primary_timed
            && self.free_primary_start_secs.is_none()
            && self.free_primary_end_secs.is_none()
            && !self.has_free_primary_motion()
        {
            self.free_enabled = false;
            self.free_position = false;
            if self.mode == CaptionMode::OnContent && !self.top_bottom_enabled {
                if self.above_enabled {
                    self.mode = CaptionMode::AboveContent;
                } else {
                    self.mode = CaptionMode::Off;
                }
            }
        }
    }

    /// Completely remove Top/Bottom text from both the canvas and the timeline.
    pub fn delete_top_bottom(&mut self) {
        self.top_text.clear();
        self.bottom_text.clear();
        self.top_bottom_timed = false;
        self.top_bottom_start_secs = None;
        self.top_bottom_end_secs = None;
        self.top_bottom_keyframes.clear();
        self.top_bottom_applied_transforms.clear();
        self.top_bottom_fade_in_secs = 0.0;
        self.top_bottom_fade_out_secs = 0.0;
        self.top_bottom_item_effects.clear();
        self.top_bottom_enabled = false;
        if self.mode == CaptionMode::OnContent && !self.free_position {
            if self.free_enabled {
                self.free_position = true;
            } else if self.above_enabled {
                self.mode = CaptionMode::AboveContent;
            } else {
                self.mode = CaptionMode::Off;
            }
        }
    }

    pub fn evaluate_top_bottom_pose_at(
        &self,
        t_secs: f64,
        clip_start_secs: f64,
        clip_end_secs: f64,
    ) -> EvaluatedOverlayPose {
        let base = EvaluatedOverlayPose {
            pos_x: 0.5,
            pos_y: 0.5,
            scale: 1.0,
            rotation_deg: 0.0,
            opacity: 1.0,
        };
        if !self.top_bottom_timed {
            return base;
        }
        let mut pose = evaluate_keyframes_pose(
            base,
            &self.top_bottom_keyframes,
            0.0,
            0.0,
            self.top_bottom_start_secs,
            self.top_bottom_end_secs,
            t_secs,
            clip_start_secs,
            clip_end_secs,
        );
        apply_transform_effects_to_pose(
            &mut pose,
            &self.top_bottom_applied_transforms,
            t_secs,
            0.1,
            4.0,
        );
        let ov_start = self.top_bottom_start_secs.unwrap_or(clip_start_secs);
        let ov_end = self
            .top_bottom_end_secs
            .or_else(|| (clip_end_secs > 0.0).then_some(clip_end_secs));
        let mut fade = 1.0_f32;
        if self.top_bottom_fade_in_secs > 0.005 {
            let dt = (t_secs - ov_start).max(0.0);
            fade = fade.min((dt / self.top_bottom_fade_in_secs).clamp(0.0, 1.0) as f32);
        }
        if self.top_bottom_fade_out_secs > 0.005 {
            if let Some(e) = ov_end {
                let dt = (e - t_secs).max(0.0);
                fade = fade.min((dt / self.top_bottom_fade_out_secs).clamp(0.0, 1.0) as f32);
            }
        }
        pose.opacity = (pose.opacity * fade).clamp(0.0, 1.0);
        pose
    }

    pub fn evaluate_free_primary_pose_at(
        &self,
        t_secs: f64,
        clip_start_secs: f64,
        clip_end_secs: f64,
    ) -> EvaluatedOverlayPose {
        let base = EvaluatedOverlayPose {
            pos_x: self.pos_x,
            pos_y: self.pos_y,
            scale: self.free_size_scale,
            rotation_deg: self.free_rotation_deg,
            opacity: self.free_primary_opacity,
        };
        let mut pose = evaluate_keyframes_pose(
            base,
            &self.free_primary_keyframes,
            0.0,
            0.0,
            self.free_primary_start_secs,
            self.free_primary_end_secs,
            t_secs,
            clip_start_secs,
            clip_end_secs,
        );
        apply_transform_effects_to_pose(
            &mut pose,
            &self.free_primary_applied_transforms,
            t_secs,
            0.05,
            100.0,
        );
        if self.free_primary_fx.shake > 0.01 {
            let amp = (0.018 * self.free_primary_fx.shake.clamp(0.0, 50.0)).min(0.45);
            pose.pos_x += (t_secs as f32 * 53.0).sin() * amp;
            pose.pos_y += (t_secs as f32 * 67.0).cos() * amp;
        }
        if !self.free_primary_item_effects.is_empty() {
            let ifx =
                crate::effects::evaluate_effects_preview(&self.free_primary_item_effects, t_secs);
            pose.scale *= ifx.zoom_factor.clamp(1.0, 5.0);
            pose.pos_x += ifx.shake_offset_norm.0;
            pose.pos_y += ifx.shake_offset_norm.1;
        }
        let ov_start = if self.free_primary_timed {
            self.free_primary_start_secs.unwrap_or(clip_start_secs)
        } else {
            clip_start_secs
        };
        let ov_end = if self.free_primary_timed {
            self.free_primary_end_secs
                .or_else(|| (clip_end_secs > 0.0).then_some(clip_end_secs))
        } else {
            (clip_end_secs > 0.0).then_some(clip_end_secs)
        };
        let mut fade = 1.0_f32;
        if self.free_primary_fade_in_secs > 0.005 {
            let dt = (t_secs - ov_start).max(0.0);
            fade = fade.min((dt / self.free_primary_fade_in_secs).clamp(0.0, 1.0) as f32);
        }
        if self.free_primary_fade_out_secs > 0.005 {
            if let Some(e) = ov_end {
                let dt = (e - t_secs).max(0.0);
                fade = fade.min((dt / self.free_primary_fade_out_secs).clamp(0.0, 1.0) as f32);
            }
        }
        pose.opacity = (pose.opacity * fade).clamp(0.0, 1.0);
        pose
    }

    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    pub fn apply_free_primary_timed_transform(
        &mut self,
        kind: OverlayTransformKind,
        from_secs: f64,
        to_secs: f64,
        start_a: f32,
        start_b: f32,
        end_a: f32,
        end_b: f32,
        clip_start_secs: f64,
        clip_end_secs: f64,
    ) {
        let base = EvaluatedOverlayPose {
            pos_x: self.pos_x,
            pos_y: self.pos_y,
            scale: self.free_size_scale,
            rotation_deg: self.free_rotation_deg,
            opacity: self.free_primary_opacity,
        };
        apply_timed_transform_to_keyframes(
            base,
            &mut self.free_primary_keyframes,
            kind,
            from_secs,
            to_secs,
            start_a,
            start_b,
            end_a,
            end_b,
            0.1,
            20.0,
            clip_start_secs,
            clip_end_secs,
        );
    }

    pub fn is_active(&self) -> bool {
        if self.mode == CaptionMode::Off {
            return false;
        }
        let above = self.is_above_enabled() && !self.caption_text.trim().is_empty();
        let tb = self.is_top_bottom_enabled()
            && (!self.top_text.trim().is_empty() || !self.bottom_text.trim().is_empty());
        let free = self.is_free_enabled()
            && (!self.free_text.trim().is_empty()
                || self
                    .extra_free_texts
                    .iter()
                    .any(|it| it.enabled && !it.text.trim().is_empty()));
        above || tb || free || self.is_poster_enabled()
    }

    /// Stable hash for dirty-checking live preview re-renders (including optional playhead visibility).
    pub fn render_key(&self, video_w: u32, video_h: u32) -> u64 {
        self.render_key_at(video_w, video_h, None, 0.0)
    }

    pub fn render_key_at(
        &self,
        video_w: u32,
        video_h: u32,
        time_secs: Option<f64>,
        clip_end_secs: f64,
    ) -> u64 {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.mode.hash(&mut h);
        self.above_enabled.hash(&mut h);
        self.top_bottom_enabled.hash(&mut h);
        self.free_enabled.hash(&mut h);
        self.caption_text.hash(&mut h);
        self.top_text.hash(&mut h);
        self.bottom_text.hash(&mut h);
        self.free_text.hash(&mut h);
        self.banner_grow_height.hash(&mut h);
        self.free_position.hash(&mut h);
        self.free_wrap.hash(&mut h);
        self.pos_x.to_bits().hash(&mut h);
        self.pos_y.to_bits().hash(&mut h);
        self.free_rotation_deg.to_bits().hash(&mut h);
        self.free_primary_opacity.to_bits().hash(&mut h);
        self.style.hash(&mut h);
        let hash_kfs = |kfs: &[OverlayKeyframe], h: &mut std::collections::hash_map::DefaultHasher| {
            kfs.len().hash(h);
            for k in kfs {
                k.time_secs.to_bits().hash(h);
                k.pos_x.to_bits().hash(h);
                k.pos_y.to_bits().hash(h);
                k.scale.to_bits().hash(h);
                k.rotation_deg.to_bits().hash(h);
                k.opacity.to_bits().hash(h);
            }
        };
        let hash_trs =
            |trs: &[OverlayTransformEffect], h: &mut std::collections::hash_map::DefaultHasher| {
                trs.len().hash(h);
                for tr in trs {
                    tr.id.hash(h);
                    tr.kind.hash(h);
                    tr.enabled.hash(h);
                    tr.from_secs.to_bits().hash(h);
                    tr.to_secs.to_bits().hash(h);
                    tr.start_a.to_bits().hash(h);
                    tr.start_b.to_bits().hash(h);
                    tr.end_a.to_bits().hash(h);
                    tr.end_b.to_bits().hash(h);
                }
            };
        let hash_pose =
            |p: EvaluatedOverlayPose, h: &mut std::collections::hash_map::DefaultHasher| {
                ((p.pos_x * 1000.0).round() as i32).hash(h);
                ((p.pos_y * 1000.0).round() as i32).hash(h);
                ((p.scale * 500.0).round() as i32).hash(h);
                ((p.rotation_deg * 20.0).round() as i32).hash(h);
                ((p.opacity * 255.0).round() as i32).hash(h);
            };
        self.top_bottom_fade_in_secs.to_bits().hash(&mut h);
        self.top_bottom_fade_out_secs.to_bits().hash(&mut h);
        hash_kfs(&self.top_bottom_keyframes, &mut h);
        hash_trs(&self.top_bottom_applied_transforms, &mut h);
        let tb_vis = is_text_block_visible_at(
            self.top_bottom_timed,
            self.top_bottom_start_secs,
            self.top_bottom_end_secs,
            time_secs,
            clip_end_secs,
        );
        tb_vis.hash(&mut h);
        if tb_vis && self.has_top_bottom_motion() {
            if let Some(t) = time_secs {
                hash_pose(self.evaluate_top_bottom_pose_at(t, 0.0, clip_end_secs), &mut h);
            }
        }
        self.free_primary_fade_in_secs.to_bits().hash(&mut h);
        self.free_primary_fade_out_secs.to_bits().hash(&mut h);
        hash_kfs(&self.free_primary_keyframes, &mut h);
        hash_trs(&self.free_primary_applied_transforms, &mut h);
        self.free_primary_fx.hash_into(&mut h);
        self.banner_position.hash(&mut h);
        self.above_block_style.hash(&mut h);
        self.top_bottom_block_style.hash(&mut h);
        self.free_primary_block_style.hash(&mut h);
        self.poster_enabled.hash(&mut h);
        self.poster_title.hash(&mut h);
        self.poster_subtitle.hash(&mut h);
        self.poster_bg_color.hash(&mut h);
        self.poster_border_color.hash(&mut h);
        self.poster_title_color.hash(&mut h);
        self.poster_subtitle_color.hash(&mut h);
        self.poster_title_scale.to_bits().hash(&mut h);
        self.poster_subtitle_scale.to_bits().hash(&mut h);
        self.poster_border_px.to_bits().hash(&mut h);
        self.poster_gap_px.to_bits().hash(&mut h);
        self.poster_pad_pct.to_bits().hash(&mut h);
        self.poster_title_style.hash(&mut h);
        self.poster_subtitle_style.hash(&mut h);
        self.free_primary_bg.enabled.hash(&mut h);
        self.free_primary_bg.color.hash(&mut h);
        self.free_primary_bg.opacity.to_bits().hash(&mut h);
        self.free_primary_bg.padding_px.to_bits().hash(&mut h);
        self.free_primary_bg.corner_radius_px.to_bits().hash(&mut h);
        self.free_primary_anim.hash(&mut h);
        self.free_primary_anim_duration.to_bits().hash(&mut h);
        let hash_item_fx = |fxs: &[crate::effects::VideoEffect], h: &mut std::collections::hash_map::DefaultHasher| {
            fxs.len().hash(h);
            for fx in fxs {
                fx.hash_into(h);
            }
        };
        hash_item_fx(&self.top_bottom_item_effects, &mut h);
        hash_item_fx(&self.free_primary_item_effects, &mut h);
        let fp_vis = is_text_block_visible_at(
            self.free_primary_timed,
            self.free_primary_start_secs,
            self.free_primary_end_secs,
            time_secs,
            clip_end_secs,
        );
        fp_vis.hash(&mut h);
        if fp_vis && self.has_free_primary_motion() {
            if let Some(t) = time_secs {
                let pose = self.evaluate_free_primary_pose_at(t, 0.0, clip_end_secs);
                let elapsed = (t - self.free_primary_start_secs.unwrap_or(0.0)).max(0.0);
                let (anim_pose, anim_txt) = apply_text_animation(
                    self.free_primary_anim,
                    self.free_primary_anim_duration,
                    elapsed,
                    pose,
                    &self.free_text,
                );
                hash_pose(anim_pose, &mut h);
                anim_txt.len().hash(&mut h);
                if self.free_primary_item_effects.iter().any(|e| e.enabled) {
                    ((t * 30.0).round() as i64).hash(&mut h);
                }
            }
        }
        self.extra_free_texts.len().hash(&mut h);
        for it in &self.extra_free_texts {
            it.id.hash(&mut h);
            it.enabled.hash(&mut h);
            it.wrap.hash(&mut h);
            it.text.hash(&mut h);
            it.pos_x.to_bits().hash(&mut h);
            it.pos_y.to_bits().hash(&mut h);
            it.size_scale.to_bits().hash(&mut h);
            it.rotation_deg.to_bits().hash(&mut h);
            it.opacity.to_bits().hash(&mut h);
            it.text_color.hash(&mut h);
            it.outline.hash_into(&mut h);
            it.style.hash(&mut h);
            it.fade_in_secs.to_bits().hash(&mut h);
            it.fade_out_secs.to_bits().hash(&mut h);
            hash_kfs(&it.keyframes, &mut h);
            hash_trs(&it.applied_transforms, &mut h);
            it.visual_fx.hash_into(&mut h);
            it.block_style.hash(&mut h);
            it.background.enabled.hash(&mut h);
            it.background.color.hash(&mut h);
            it.background.opacity.to_bits().hash(&mut h);
            it.background.padding_px.to_bits().hash(&mut h);
            it.background.corner_radius_px.to_bits().hash(&mut h);
            it.animation.hash(&mut h);
            it.anim_duration_secs.to_bits().hash(&mut h);
            hash_item_fx(&it.item_effects, &mut h);
            let it_vis = is_text_block_visible_at(
                it.timed,
                it.start_secs,
                it.end_secs,
                time_secs,
                clip_end_secs,
            );
            it_vis.hash(&mut h);
            if it_vis && it.has_motion_animation() {
                if let Some(t) = time_secs {
                    let pose = it.evaluate_pose_at(t, 0.0, clip_end_secs);
                    let elapsed = (t - it.start_secs.unwrap_or(0.0)).max(0.0);
                    let (anim_pose, anim_txt) = apply_text_animation(
                        it.animation,
                        it.anim_duration_secs,
                        elapsed,
                        pose,
                        &it.text,
                    );
                    hash_pose(anim_pose, &mut h);
                    anim_txt.len().hash(&mut h);
                    if it.item_effects.iter().any(|e| e.enabled) {
                        ((t * 30.0).round() as i64).hash(&mut h);
                    }
                }
            }
        }
        self.uppercase.hash(&mut h);
        self.font.hash(&mut h);
        self.emoji_style.hash(&mut h);
        self.size_scale.to_bits().hash(&mut h);
        self.free_size_scale.to_bits().hash(&mut h);
        self.above_text_color.hash(&mut h);
        self.top_bottom_text_color.hash(&mut h);
        self.free_text_color.hash(&mut h);
        self.banner_bg_color.hash(&mut h);
        self.above_outline.hash_into(&mut h);
        self.top_bottom_outline.hash_into(&mut h);
        self.free_primary_outline.hash_into(&mut h);
        video_w.hash(&mut h);
        video_h.hash(&mut h);
        h.finish()
    }
}

pub fn is_text_block_visible_at(
    timed: bool,
    start_secs: Option<f64>,
    end_secs: Option<f64>,
    time_secs: Option<f64>,
    clip_end_secs: f64,
) -> bool {
    if !timed {
        return true;
    }
    let Some(t) = time_secs else {
        return true;
    };
    if let Some(s) = start_secs {
        if t + 1e-4 < s {
            return false;
        }
    }
    let eff_end = end_secs.or_else(|| (clip_end_secs > 0.0).then_some(clip_end_secs));
    if let Some(e) = eff_end {
        if t - 1e-4 > e {
            return false;
        }
    }
    true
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

    /// Re-scan OS system font directories and return the number of discovered fonts.
    pub fn rescan_system_fonts(&mut self) -> usize {
        self.system_fonts = scan_system_fonts();
        self.system_fonts.len()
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
    if matches!(choice, FontChoice::Builtin(BuiltinFont::EgyptianHieroglyphs)) {
        let font = BUILTIN_EGYPTIAN_FONT.get_or_init(|| {
            Arc::new(
                FontVec::try_from_vec(BuiltinFont::EgyptianHieroglyphs.bytes().to_vec())
                    .expect("built-in Egyptian Hieroglyphs font must be valid"),
            )
        });
        return Some(Arc::clone(font));
    }
    static FONT_CACHE: OnceLock<Mutex<HashMap<FontChoice, Arc<FontVec>>>> = OnceLock::new();
    let cache = FONT_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(guard) = cache.lock() {
        if let Some(hit) = guard.get(choice) {
            return Some(Arc::clone(hit));
        }
    }
    let loaded = match choice {
        FontChoice::Builtin(b) => FontVec::try_from_vec(b.bytes().to_vec()).ok().map(Arc::new)?,
        FontChoice::System { path, .. } => {
            let bytes = fs::read(path).ok()?;
            FontVec::try_from_vec(bytes).ok().map(Arc::new)?
        }
    };
    if let Ok(mut guard) = cache.lock() {
        if guard.len() > 128 {
            guard.clear();
        }
        guard.insert(choice.clone(), Arc::clone(&loaded));
    }
    Some(loaded)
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
        if lower.contains("emoji")
            || lower.contains("colrv1")
            || lower.contains("symbola")
            || lower.contains("dingbat")
            || lower.contains("webdings")
            || lower.contains("wingdings")
            || lower.contains("marlett")
        {
            continue;
        }
        // Validate that this system font actually parses and contains real outlined Latin glyphs
        // ('A', 'a', '0') so non-Latin script-only / icon-only fonts don't render ASCII as squares.
        let Ok(meta) = fs::metadata(&path) else {
            continue;
        };
        if meta.len() == 0 || meta.len() > 16 * 1024 * 1024 {
            continue;
        }
        let Ok(bytes) = fs::read(&path) else {
            continue;
        };
        let Ok(font_ref) = FontRef::try_from_slice(&bytes) else {
            continue;
        };
        let has_latin = ['A', 'a', '0'].iter().all(|&ch| {
            let gid = font_ref.glyph_id(ch);
            gid != GlyphId(0) && font_ref.outline_glyph(gid.with_scale(24.0)).is_some()
        });
        if !has_latin {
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
    #[cfg(test)]
    pub font_px: f32,
    #[cfg(test)]
    pub floating_boxes: Vec<FloatingTextBox>,
}

pub struct TimedCaptionLayer {
    pub image: RgbaImage,
    pub start_secs: Option<f64>,
    pub end_secs: Option<f64>,
}

/// A text block with animated transforms (Rotate / Move / Scale / Fade / Shake / Slam / Typewriter)
/// to be rasterized into a lossless APNG or FFV1 MKV for export.
pub struct AnimatedCaptionLayer {
    /// Pre-rasterized crisp base RGBA image of the text block (either full-frame for Top/Bottom
    /// or tight-bounded for Free Floating) rendered at `ref_scale`.
    pub base_image: RgbaImage,
    pub ref_scale: f32,
    pub base_pose: EvaluatedOverlayPose,
    pub keyframes: Vec<OverlayKeyframe>,
    pub applied_transforms: Vec<OverlayTransformEffect>,
    pub shake: f32,
    pub max_scale: f32,
    pub fade_in_secs: f64,
    pub fade_out_secs: f64,
    pub start_secs: Option<f64>,
    pub end_secs: Option<f64>,
    pub animation: TextAnimationKind,
    pub anim_duration_secs: f32,
    /// Optional pre-rasterized progressive frames for `TextAnimationKind::Typewriter` (`1..=N` chars).
    pub typewriter_stages: Vec<RgbaImage>,
    /// Optional per-item timed visual effects applied per frame during export.
    pub item_effects: Vec<crate::effects::VideoEffect>,
}

/// Full-canvas Demotivational poster frame with solid matte background, crisp border + inner gap,
/// and centered Title + Subtitle below the video placement rectangle `(vid_x, vid_y, vid_w, vid_h)`.
pub struct DemotivationalFrame {
    pub image: RgbaImage,
    pub vid_x: u32,
    pub vid_y: u32,
    pub vid_w: u32,
    pub vid_h: u32,
}

pub struct RenderedCaptionLayers {
    pub banner: Option<RgbaImage>,
    pub poster: Option<DemotivationalFrame>,
    pub on_video_layers: Vec<TimedCaptionLayer>,
    pub animated_text_layers: Vec<AnimatedCaptionLayer>,
}

pub struct RenderedCaptionPreview {
    pub banner: Option<RgbaImage>,
    pub poster: Option<DemotivationalFrame>,
    pub on_video: Option<RgbaImage>,
    #[cfg(test)]
    pub font_px: f32,
    pub floating_boxes: Vec<FloatingTextBox>,
}

/// Compute the dynamically scaled base font pixel size for a target video resolution.
pub fn compute_dynamic_font_px(video_w: u32, video_h: u32, size_scale: f32) -> f32 {
    let w = video_w.max(64) as f32;
    let h = video_h.max(64) as f32;
    let base = (w * 0.082).min(h * 0.125).max(18.0);
    (base * size_scale.clamp(0.05, 100.0)).clamp(8.0, 4000.0)
}

fn render_above_banner_only(
    config: &CaptionConfig,
    font: &FontVec,
    video_w: u32,
    video_h: u32,
) -> Option<(RgbaImage, f32)> {
    if !config.is_above_enabled() || config.caption_text.trim().is_empty() {
        return None;
    }
    let bs = &config.above_block_style;
    let custom_font = bs.font.as_ref().and_then(load_font_choice);
    let eff_font = custom_font.as_deref().unwrap_or(font);
    let eff_emoji = bs.emoji_style.unwrap_or(config.emoji_style);
    let eff_upper = bs.uppercase || config.uppercase;
    let eff_style = if bs.style != TextStyleFlags::default() {
        bs.style
    } else {
        config.style
    };
    let is_side = matches!(config.banner_position, BannerPosition::Left | BannerPosition::Right);
    let target_w = if is_side {
        (((video_w as f32 * 0.34).round() as u32).max(64) + 1) & !1
    } else {
        (video_w.max(2) + 1) & !1
    };
    let max_text_w = (target_w as f32 * 0.90).max(24.0);
    let desired_px = compute_dynamic_font_px(
        if is_side { target_w.max(video_w / 2) } else { video_w },
        video_h,
        config.size_scale,
    );
    let text = apply_case(&config.caption_text, eff_upper);
    let (font_px, lines) = if config.banner_grow_height && !is_side {
        let wrapped =
            wrap_text_break_long_words(eff_font, desired_px, &text, max_text_w, eff_emoji);
        (desired_px, wrapped)
    } else {
        let max_h_opt = if is_side {
            Some((video_h as f32 * 0.90).max(40.0))
        } else {
            Some((video_h as f32 * 0.24).max(40.0))
        };
        fit_wrapped_lines(eff_font, &text, desired_px, max_text_w, max_h_opt, eff_emoji)
    };
    if lines.is_empty() {
        return None;
    }

    let stroke_px = if config.above_outline.enabled {
        ((font_px * 0.065 * config.above_outline.thickness.clamp(0.3, 2.5)).round() as i32)
            .clamp(1, 36)
    } else {
        0
    };

    let scaled = eff_font.as_scaled(PxScale::from(font_px));
    let ascent = scaled.ascent();
    let descent = scaled.descent();
    let line_h = (ascent - descent + scaled.line_gap()).max(font_px * 1.12);
    let pad_y = (font_px * 0.36).max(10.0) + stroke_px as f32;
    let banner_h = if is_side {
        (video_h.max(2) + 1) & !1
    } else {
        let raw_h = (pad_y * 2.0 + line_h * lines.len() as f32).ceil() as u32;
        ((raw_h + 1) & !1).max(2)
    };

    let w = target_w as usize;
    let h = banner_h as usize;
    let mut fill_alpha = vec![0u8; w * h];
    let mut color_layer: Option<Vec<u8>> = None;

    let block_h = line_h * lines.len() as f32;
    let start_y = ((banner_h as f32 - block_h) * 0.5).max(pad_y * 0.5);
    let pad_x = (target_w as f32 * 0.05).max(6.0);

    for (idx, line) in lines.iter().enumerate() {
        let line_w = measure_line_width(eff_font, font_px, line, eff_emoji);
        let x = match bs.text_align {
            TextAlign::Left => pad_x,
            TextAlign::Center => ((target_w as f32 - line_w) * 0.5).max(4.0),
            TextAlign::Right => (target_w as f32 - line_w - pad_x).max(4.0),
        };
        let baseline_y = start_y + idx as f32 * line_h + ascent;
        rasterize_line_into_layers(
            eff_font,
            font_px,
            line,
            x,
            baseline_y,
            w,
            h,
            &mut fill_alpha,
            &mut color_layer,
            eff_style,
            eff_emoji,
        );
    }

    let outline_alpha = build_outline_alpha(
        &fill_alpha,
        if config.above_outline.outline_emojis {
            color_layer.as_deref()
        } else {
            None
        },
        w,
        h,
        stroke_px,
    );

    let bg = config.banner_bg_color;
    let mut img = RgbaImage::from_pixel(target_w, banner_h, Rgba([bg[0], bg[1], bg[2], 255]));
    composite_text_onto_image(
        &mut img,
        &fill_alpha,
        outline_alpha.as_deref(),
        color_layer.as_deref(),
        config.above_text_color,
        config.above_outline.color,
        true,
    );
    Some((img, font_px))
}

/// Render a classic Demotivational Poster frame wrapping an inner video/content rect of `(inner_w, inner_h)`.
/// Places the video near the upper-middle inside a double-line matte border (inner dark gap + outer white border)
/// with large centered serif Title and smaller centered Subtitle underneath.
pub fn render_demotivational_frame(
    config: &CaptionConfig,
    fallback_font: &FontVec,
    inner_w: u32,
    inner_h: u32,
) -> Option<DemotivationalFrame> {
    if !config.is_poster_enabled() {
        return None;
    }
    let vw = (inner_w.max(2) + 1) & !1;
    let vh = (inner_h.max(2) + 1) & !1;
    let min_dim = vw.min(vh) as f32;
    let res_scale = (min_dim / 600.0).max(0.45);

    let pad_pct = config.poster_pad_pct.clamp(0.03, 0.45);
    let pad_x = (vw as f32 * pad_pct).round().max(10.0) as u32;
    let pad_top = (vh as f32 * (pad_pct * 0.85)).round().max(10.0) as u32;
    let gap_px = if config.poster_gap_px <= 0.05 {
        0
    } else {
        (config.poster_gap_px * res_scale).round().clamp(1.0, 80.0) as u32
    };
    let border_px = if config.poster_border_px <= 0.05 {
        0
    } else {
        (config.poster_border_px * res_scale).round().clamp(1.0, 64.0) as u32
    };

    let poster_w = ((vw + 2 * (pad_x + gap_px + border_px)) + 1) & !1;
    let vid_x = (poster_w.saturating_sub(vw)) / 2;
    let vid_y = pad_top + border_px + gap_px;

    let max_text_w = (poster_w as f32 * 0.88).max(32.0);
    let text_pad_x = (poster_w as f32 * 0.06).max(8.0);

    // Resolve Title font, style & wrapped lines
    let tbs = &config.poster_title_style;
    let title_custom_font = tbs
        .font
        .as_ref()
        .and_then(load_font_choice)
        .or_else(|| load_font_choice(&FontChoice::Builtin(BuiltinFont::ClassicSerif)));
    let title_font = title_custom_font.as_deref().unwrap_or(fallback_font);
    let title_emoji = tbs.emoji_style.unwrap_or(config.emoji_style);
    let title_text = apply_case(&config.poster_title, tbs.uppercase);
    let title_px = ((min_dim * 0.115).max(20.0) * config.poster_title_scale.clamp(0.1, 10.0))
        .clamp(8.0, 1200.0);
    let title_lines = if title_text.trim().is_empty() {
        Vec::new()
    } else {
        wrap_text_break_long_words(title_font, title_px, &title_text, max_text_w, title_emoji)
    };
    let title_scaled = title_font.as_scaled(PxScale::from(title_px));
    let title_ascent = title_scaled.ascent();
    let title_line_h =
        (title_ascent - title_scaled.descent() + title_scaled.line_gap()).max(title_px * 1.08);
    let title_block_h = title_lines.len() as f32 * title_line_h;

    // Resolve Subtitle font, style & wrapped lines
    let sbs = &config.poster_subtitle_style;
    let sub_custom_font = sbs
        .font
        .as_ref()
        .and_then(load_font_choice)
        .or_else(|| load_font_choice(&FontChoice::Builtin(BuiltinFont::ClassicSerif)));
    let sub_font = sub_custom_font.as_deref().unwrap_or(fallback_font);
    let sub_emoji = sbs.emoji_style.unwrap_or(config.emoji_style);
    let sub_text = apply_case(&config.poster_subtitle, sbs.uppercase);
    let sub_px = ((min_dim * 0.048).max(13.0) * config.poster_subtitle_scale.clamp(0.1, 10.0))
        .clamp(8.0, 800.0);
    let sub_lines = if sub_text.trim().is_empty() {
        Vec::new()
    } else {
        wrap_text_break_long_words(sub_font, sub_px, &sub_text, max_text_w, sub_emoji)
    };
    let sub_scaled = sub_font.as_scaled(PxScale::from(sub_px));
    let sub_ascent = sub_scaled.ascent();
    let sub_line_h =
        (sub_ascent - sub_scaled.descent() + sub_scaled.line_gap()).max(sub_px * 1.18);
    let sub_block_h = sub_lines.len() as f32 * sub_line_h;

    let top_text_gap = (vh as f32 * 0.042).max(12.0);
    let between_gap = if !title_lines.is_empty() && !sub_lines.is_empty() {
        (title_px * 0.22).max(8.0)
    } else {
        0.0
    };
    let bottom_margin = (vh as f32 * 0.055).max(16.0);
    let min_bottom_h = (vh as f32 * 0.17).max(40.0);
    let text_total_h = title_block_h + between_gap + sub_block_h;
    let bottom_h = (top_text_gap + text_total_h + bottom_margin).max(min_bottom_h);

    let frame_bottom_y = vid_y + vh + gap_px + border_px;
    let poster_h = ((frame_bottom_y + bottom_h.ceil() as u32) + 1) & !1;

    let bg = config.poster_bg_color;
    let mut img = RgbaImage::from_pixel(poster_w, poster_h, Rgba([bg[0], bg[1], bg[2], 255]));

    // Draw crisp outer frame border + inner matte gap around (vid_x, vid_y, vw, vh)
    if border_px > 0 {
        let bx0 = vid_x.saturating_sub(gap_px + border_px);
        let by0 = vid_y.saturating_sub(gap_px + border_px);
        let bx1 = (vid_x + vw + gap_px + border_px).min(poster_w);
        let by1 = (vid_y + vh + gap_px + border_px).min(poster_h);
        let ix0 = vid_x.saturating_sub(gap_px);
        let iy0 = vid_y.saturating_sub(gap_px);
        let ix1 = (vid_x + vw + gap_px).min(poster_w);
        let iy1 = (vid_y + vh + gap_px).min(poster_h);
        let bc = Rgba([
            config.poster_border_color[0],
            config.poster_border_color[1],
            config.poster_border_color[2],
            255,
        ]);
        for y in by0..by1 {
            let in_y_inner = y >= iy0 && y < iy1;
            for x in bx0..bx1 {
                if !in_y_inner || x < ix0 || x >= ix1 {
                    img.put_pixel(x, y, bc);
                }
            }
        }
    }

    // Center the text block vertically in the bottom matte area
    let avail_bottom = (poster_h.saturating_sub(frame_bottom_y)) as f32;
    let mut cursor_y = if text_total_h > 0.0 {
        frame_bottom_y as f32 + ((avail_bottom - text_total_h) * 0.45).max(top_text_gap * 0.5)
    } else {
        frame_bottom_y as f32 + top_text_gap
    };

    let pw = poster_w as usize;
    let ph = poster_h as usize;

    // Rasterize Title
    if !title_lines.is_empty() {
        let mut fill_alpha = vec![0u8; pw * ph];
        let mut color_layer: Option<Vec<u8>> = None;
        for (idx, line) in title_lines.iter().enumerate() {
            let lw = measure_line_width(title_font, title_px, line, title_emoji);
            let x = match tbs.text_align {
                TextAlign::Left => text_pad_x,
                TextAlign::Center => ((poster_w as f32 - lw) * 0.5).max(4.0),
                TextAlign::Right => (poster_w as f32 - lw - text_pad_x).max(4.0),
            };
            let baseline_y = cursor_y + idx as f32 * title_line_h + title_ascent;
            rasterize_line_into_layers(
                title_font,
                title_px,
                line,
                x,
                baseline_y,
                pw,
                ph,
                &mut fill_alpha,
                &mut color_layer,
                tbs.style,
                title_emoji,
            );
        }
        composite_text_onto_image(
            &mut img,
            &fill_alpha,
            None,
            color_layer.as_deref(),
            config.poster_title_color,
            [0, 0, 0],
            true,
        );
        cursor_y += title_block_h + between_gap;
    }

    // Rasterize Subtitle
    if !sub_lines.is_empty() {
        let mut fill_alpha = vec![0u8; pw * ph];
        let mut color_layer: Option<Vec<u8>> = None;
        for (idx, line) in sub_lines.iter().enumerate() {
            let lw = measure_line_width(sub_font, sub_px, line, sub_emoji);
            let x = match sbs.text_align {
                TextAlign::Left => text_pad_x,
                TextAlign::Center => ((poster_w as f32 - lw) * 0.5).max(4.0),
                TextAlign::Right => (poster_w as f32 - lw - text_pad_x).max(4.0),
            };
            let baseline_y = cursor_y + idx as f32 * sub_line_h + sub_ascent;
            rasterize_line_into_layers(
                sub_font,
                sub_px,
                line,
                x,
                baseline_y,
                pw,
                ph,
                &mut fill_alpha,
                &mut color_layer,
                sbs.style,
                sub_emoji,
            );
        }
        composite_text_onto_image(
            &mut img,
            &fill_alpha,
            None,
            color_layer.as_deref(),
            config.poster_subtitle_color,
            [0, 0, 0],
            true,
        );
    }

    Some(DemotivationalFrame {
        image: img,
        vid_x,
        vid_y,
        vid_w: vw,
        vid_h: vh,
    })
}

fn render_top_bottom_only(
    config: &CaptionConfig,
    font: &FontVec,
    video_w: u32,
    video_h: u32,
) -> Option<(RgbaImage, f32)> {
    if !config.is_top_bottom_enabled() {
        return None;
    }
    let bs = &config.top_bottom_block_style;
    let custom_font = bs.font.as_ref().and_then(load_font_choice);
    let eff_font = custom_font.as_deref().unwrap_or(font);
    let eff_emoji = bs.emoji_style.unwrap_or(config.emoji_style);
    let eff_upper = bs.uppercase || config.uppercase;
    let eff_style = if bs.style != TextStyleFlags::default() {
        bs.style
    } else {
        config.style
    };
    let top_clean = apply_case(&config.top_text, eff_upper);
    let bottom_clean = apply_case(&config.bottom_text, eff_upper);
    let has_top = !top_clean.trim().is_empty();
    let has_bottom = !bottom_clean.trim().is_empty();
    if !has_top && !has_bottom {
        return None;
    }

    let max_text_w = (video_w as f32 * 0.90).max(24.0);
    let desired_px = compute_dynamic_font_px(video_w, video_h, config.size_scale);
    let w = video_w as usize;
    let h = video_h as usize;
    let mut fill_alpha = vec![0u8; w * h];
    let mut color_layer: Option<Vec<u8>> = None;

    let max_block_h = if has_top && has_bottom {
        Some(video_h as f32 * 0.43)
    } else {
        Some(video_h as f32 * 0.85)
    };

    let (top_px, top_lines) = if has_top {
        fit_wrapped_lines(
            eff_font,
            &top_clean,
            desired_px,
            max_text_w,
            max_block_h,
            eff_emoji,
        )
    } else {
        (desired_px, Vec::new())
    };
    let (bottom_px, bottom_lines) = if has_bottom {
        fit_wrapped_lines(
            eff_font,
            &bottom_clean,
            desired_px,
            max_text_w,
            max_block_h,
            eff_emoji,
        )
    } else {
        (desired_px, Vec::new())
    };

    let effective_px = match (has_top, has_bottom) {
        (true, true) => top_px.min(bottom_px),
        (true, false) => top_px,
        (false, true) => bottom_px,
        (false, false) => desired_px,
    };

    let stroke_px = if config.top_bottom_outline.enabled {
        ((effective_px * 0.075 * config.top_bottom_outline.thickness.clamp(0.3, 2.5)).round()
            as i32)
            .clamp(1, 36)
    } else {
        0
    };

    let margin_y = (video_h as f32 * 0.035).max(8.0) + stroke_px as f32;
    let pad_x = (video_w as f32 * 0.05).max(8.0);

    if !top_lines.is_empty() {
        let scaled = eff_font.as_scaled(PxScale::from(top_px));
        let ascent = scaled.ascent();
        let line_h = (ascent - scaled.descent() + scaled.line_gap()).max(top_px * 1.12);
        for (idx, line) in top_lines.iter().enumerate() {
            let line_w = measure_line_width(eff_font, top_px, line, eff_emoji);
            let x = match bs.text_align {
                TextAlign::Left => pad_x,
                TextAlign::Center => ((video_w as f32 - line_w) * 0.5).max(4.0),
                TextAlign::Right => (video_w as f32 - line_w - pad_x).max(4.0),
            };
            let baseline_y = margin_y + idx as f32 * line_h + ascent;
            rasterize_line_into_layers(
                eff_font,
                top_px,
                line,
                x,
                baseline_y,
                w,
                h,
                &mut fill_alpha,
                &mut color_layer,
                eff_style,
                eff_emoji,
            );
        }
    }

    if !bottom_lines.is_empty() {
        let scaled = eff_font.as_scaled(PxScale::from(bottom_px));
        let ascent = scaled.ascent();
        let line_h = (ascent - scaled.descent() + scaled.line_gap()).max(bottom_px * 1.12);
        let block_h = line_h * bottom_lines.len() as f32;
        let start_y = (video_h as f32 - margin_y - block_h).max(margin_y);
        for (idx, line) in bottom_lines.iter().enumerate() {
            let line_w = measure_line_width(eff_font, bottom_px, line, eff_emoji);
            let x = match bs.text_align {
                TextAlign::Left => pad_x,
                TextAlign::Center => ((video_w as f32 - line_w) * 0.5).max(4.0),
                TextAlign::Right => (video_w as f32 - line_w - pad_x).max(4.0),
            };
            let baseline_y = start_y + idx as f32 * line_h + ascent;
            rasterize_line_into_layers(
                eff_font,
                bottom_px,
                line,
                x,
                baseline_y,
                w,
                h,
                &mut fill_alpha,
                &mut color_layer,
                eff_style,
                eff_emoji,
            );
        }
    }

    let outline_alpha = build_outline_alpha(
        &fill_alpha,
        if config.top_bottom_outline.outline_emojis {
            color_layer.as_deref()
        } else {
            None
        },
        w,
        h,
        stroke_px,
    );

    let mut img = RgbaImage::from_pixel(video_w, video_h, Rgba([0, 0, 0, 0]));
    composite_text_onto_image(
        &mut img,
        &fill_alpha,
        outline_alpha.as_deref(),
        color_layer.as_deref(),
        config.top_bottom_text_color,
        config.top_bottom_outline.color,
        false,
    );
    Some((img, effective_px))
}

#[allow(clippy::too_many_arguments)]
fn rasterize_floating_text_with_bg(
    video_w: u32,
    video_h: u32,
    font: &FontVec,
    text: &str,
    size_scale: f32,
    text_color: [u8; 3],
    outline: TextOutlineSettings,
    style: TextStyleFlags,
    emoji_style: EmojiStyle,
    visual_fx: TextVisualFx,
    wrap: bool,
    align: TextAlign,
    bg: TextBackgroundSettings,
) -> Option<(RgbaImage, f32)> {
    let (mut block_img, font_px) = rasterize_floating_text_image(
        video_w,
        video_h,
        font,
        text,
        size_scale,
        text_color,
        outline,
        style,
        emoji_style,
        visual_fx,
        wrap,
        align,
    )?;
    if bg.enabled {
        let extra = bg.padding_px.clamp(0.0, 64.0).round() as u32;
        let nw = block_img.width() + extra * 2;
        let nh = block_img.height() + extra * 2;
        let mut framed = RgbaImage::from_pixel(nw, nh, Rgba([0, 0, 0, 0]));
        paint_text_bg_box(&mut framed, bg);
        crate::overlay::blend_rgba_over(&mut framed, &block_img, extra as i32, extra as i32, 1.0);
        block_img = framed;
    }
    Some((block_img, font_px))
}

#[allow(clippy::too_many_arguments)]
fn build_typewriter_stages(
    video_w: u32,
    video_h: u32,
    font: &FontVec,
    full_text: &str,
    ref_scale: f32,
    text_color: [u8; 3],
    outline: TextOutlineSettings,
    style: TextStyleFlags,
    emoji_style: EmojiStyle,
    visual_fx: TextVisualFx,
    wrap: bool,
    align: TextAlign,
    bg: TextBackgroundSettings,
) -> Vec<RgbaImage> {
    let chars: Vec<char> = full_text.chars().collect();
    if chars.is_empty() {
        return Vec::new();
    }
    let Some((full_img, _)) = rasterize_floating_text_with_bg(
        video_w,
        video_h,
        font,
        full_text,
        ref_scale,
        text_color,
        outline,
        style,
        emoji_style,
        visual_fx,
        wrap,
        align,
        bg,
    ) else {
        return Vec::new();
    };
    let fw = full_img.width();
    let fh = full_img.height();
    let total = chars.len().min(120);
    let mut stages = Vec::with_capacity(total);
    for k in 1..=total {
        let count = ((k * chars.len()) + total - 1) / total;
        let prefix: String = chars.iter().take(count.max(1)).collect();
        if count >= chars.len() {
            stages.push(full_img.clone());
        } else if let Some((sub, _)) = rasterize_floating_text_with_bg(
            video_w,
            video_h,
            font,
            &prefix,
            ref_scale,
            text_color,
            outline,
            style,
            emoji_style,
            visual_fx,
            wrap,
            align,
            bg,
        ) {
            let mut padded = RgbaImage::from_pixel(fw.max(sub.width()), fh.max(sub.height()), Rgba([0, 0, 0, 0]));
            let dx = ((padded.width() as i32 - sub.width() as i32) / 2).max(0);
            let dy = ((padded.height() as i32 - sub.height() as i32) / 2).max(0);
            crate::overlay::blend_rgba_over(&mut padded, &sub, dx, dy, 1.0);
            stages.push(padded);
        } else {
            stages.push(RgbaImage::from_pixel(fw, fh, Rgba([0, 0, 0, 0])));
        }
    }
    stages
}

/// Render simultaneous multi-type text layers (Above Video Banner + untimed/timed/animated Top/Bottom + Free Floating)
/// for export pipelines, separating timed and keyframed animated text blocks for FFmpeg.
pub fn render_caption_layers(
    config: &CaptionConfig,
    font: &FontVec,
    video_w: u32,
    video_h: u32,
) -> Option<RenderedCaptionLayers> {
    if !config.is_active() || video_w < 16 || video_h < 16 {
        return None;
    }
    let banner = render_above_banner_only(config, font, video_w, video_h).map(|(img, _)| img);

    let mut untimed_canvas: Option<RgbaImage> = None;
    let mut timed_layers: Vec<TimedCaptionLayer> = Vec::new();
    let mut animated_text_layers: Vec<AnimatedCaptionLayer> = Vec::new();

    if let Some((tb_img, _)) = render_top_bottom_only(config, font, video_w, video_h) {
        if config.has_top_bottom_motion() {
            animated_text_layers.push(AnimatedCaptionLayer {
                base_image: tb_img,
                ref_scale: 1.0,
                base_pose: EvaluatedOverlayPose {
                    pos_x: 0.5,
                    pos_y: 0.5,
                    scale: 1.0,
                    rotation_deg: 0.0,
                    opacity: 1.0,
                },
                keyframes: config.top_bottom_keyframes.clone(),
                applied_transforms: config.top_bottom_applied_transforms.clone(),
                shake: 0.0,
                max_scale: 4.0,
                fade_in_secs: config.top_bottom_fade_in_secs,
                fade_out_secs: config.top_bottom_fade_out_secs,
                start_secs: config.top_bottom_start_secs,
                end_secs: config.top_bottom_end_secs,
                animation: TextAnimationKind::None,
                anim_duration_secs: 0.55,
                typewriter_stages: Vec::new(),
                item_effects: config.top_bottom_item_effects.clone(),
            });
        } else if config.top_bottom_timed {
            timed_layers.push(TimedCaptionLayer {
                image: tb_img,
                start_secs: config.top_bottom_start_secs,
                end_secs: config.top_bottom_end_secs,
            });
        } else {
            let dst = untimed_canvas
                .get_or_insert_with(|| RgbaImage::from_pixel(video_w, video_h, Rgba([0, 0, 0, 0])));
            crate::overlay::blend_rgba_over(dst, &tb_img, 0, 0, 1.0);
        }
    }

    if config.is_free_enabled() {
        // Primary free-floating text (id = 0)
        if !config.free_text.trim().is_empty() {
            let bs = &config.free_primary_block_style;
            let custom_f = bs.font.as_ref().and_then(load_font_choice);
            let eff_f = custom_f.as_deref().unwrap_or(font);
            let eff_emoji = bs.emoji_style.unwrap_or(config.emoji_style);
            let eff_upper = bs.uppercase || config.uppercase;
            let eff_style = if bs.style != TextStyleFlags::default() {
                bs.style
            } else {
                config.style
            };
            let text_cased = apply_case(&config.free_text, eff_upper);

            if config.has_free_primary_motion() {
                let mut ref_scale = config
                    .free_primary_keyframes
                    .iter()
                    .map(|k| k.scale)
                    .fold(config.free_size_scale, f32::max);
                for tr in &config.free_primary_applied_transforms {
                    if tr.enabled && tr.kind == OverlayTransformKind::Scale {
                        ref_scale = ref_scale.max(tr.start_a).max(tr.end_a);
                    }
                }
                ref_scale = ref_scale.clamp(0.1, 8.0);
                if let Some((block_img, _)) = rasterize_floating_text_with_bg(
                    video_w,
                    video_h,
                    eff_f,
                    &text_cased,
                    ref_scale,
                    config.free_text_color,
                    config.free_primary_outline,
                    eff_style,
                    eff_emoji,
                    config.free_primary_fx,
                    config.free_wrap,
                    bs.text_align,
                    config.free_primary_bg,
                ) {
                    let tw_stages = if config.free_primary_anim == TextAnimationKind::Typewriter {
                        build_typewriter_stages(
                            video_w,
                            video_h,
                            eff_f,
                            &text_cased,
                            ref_scale,
                            config.free_text_color,
                            config.free_primary_outline,
                            eff_style,
                            eff_emoji,
                            config.free_primary_fx,
                            config.free_wrap,
                            bs.text_align,
                            config.free_primary_bg,
                        )
                    } else {
                        Vec::new()
                    };
                    animated_text_layers.push(AnimatedCaptionLayer {
                        base_image: block_img,
                        ref_scale,
                        base_pose: EvaluatedOverlayPose {
                            pos_x: config.pos_x,
                            pos_y: config.pos_y,
                            scale: config.free_size_scale,
                            rotation_deg: config.free_rotation_deg,
                            opacity: config.free_primary_opacity,
                        },
                        keyframes: config.free_primary_keyframes.clone(),
                        applied_transforms: config.free_primary_applied_transforms.clone(),
                        shake: config.free_primary_fx.shake,
                        max_scale: 20.0,
                        fade_in_secs: config.free_primary_fade_in_secs,
                        fade_out_secs: config.free_primary_fade_out_secs,
                        start_secs: if config.free_primary_timed {
                            config.free_primary_start_secs
                        } else {
                            None
                        },
                        end_secs: if config.free_primary_timed {
                            config.free_primary_end_secs
                        } else {
                            None
                        },
                        animation: config.free_primary_anim,
                        anim_duration_secs: config.free_primary_anim_duration,
                        typewriter_stages: tw_stages,
                        item_effects: config.free_primary_item_effects.clone(),
                    });
                }
            } else if config.free_primary_timed {
                let mut layer = RgbaImage::from_pixel(video_w, video_h, Rgba([0, 0, 0, 0]));
                if render_floating_text_block_v2(
                    &mut layer,
                    eff_f,
                    0,
                    &text_cased,
                    config.pos_x,
                    config.pos_y,
                    config.free_size_scale,
                    config.free_rotation_deg,
                    config.free_primary_opacity,
                    config.free_text_color,
                    config.free_primary_outline,
                    eff_style,
                    eff_emoji,
                    config.free_primary_fx,
                    config.free_wrap,
                    bs.text_align,
                    config.free_primary_bg,
                    &[],
                    0.0,
                )
                .is_some()
                {
                    timed_layers.push(TimedCaptionLayer {
                        image: layer,
                        start_secs: config.free_primary_start_secs,
                        end_secs: config.free_primary_end_secs,
                    });
                }
            } else {
                let dst = untimed_canvas.get_or_insert_with(|| {
                    RgbaImage::from_pixel(video_w, video_h, Rgba([0, 0, 0, 0]))
                });
                let _ = render_floating_text_block_v2(
                    dst,
                    eff_f,
                    0,
                    &text_cased,
                    config.pos_x,
                    config.pos_y,
                    config.free_size_scale,
                    config.free_rotation_deg,
                    config.free_primary_opacity,
                    config.free_text_color,
                    config.free_primary_outline,
                    eff_style,
                    eff_emoji,
                    config.free_primary_fx,
                    config.free_wrap,
                    bs.text_align,
                    config.free_primary_bg,
                    &[],
                    0.0,
                );
            }
        }

        // Extra free-floating text items
        for item in &config.extra_free_texts {
            if !item.enabled || item.text.trim().is_empty() {
                continue;
            }
            let bs = &item.block_style;
            let custom_f = bs.font.as_ref().and_then(load_font_choice);
            let eff_f = custom_f.as_deref().unwrap_or(font);
            let eff_emoji = bs.emoji_style.unwrap_or(config.emoji_style);
            let eff_upper = bs.uppercase || config.uppercase;
            let eff_style = if bs.style != TextStyleFlags::default() {
                bs.style
            } else {
                item.style
            };
            let text_cased = apply_case(&item.text, eff_upper);

            if item.has_motion_animation() {
                let mut ref_scale = item
                    .keyframes
                    .iter()
                    .map(|k| k.scale)
                    .fold(item.size_scale, f32::max);
                for tr in &item.applied_transforms {
                    if tr.enabled && tr.kind == OverlayTransformKind::Scale {
                        ref_scale = ref_scale.max(tr.start_a).max(tr.end_a);
                    }
                }
                ref_scale = ref_scale.clamp(0.1, 8.0);
                if let Some((block_img, _)) = rasterize_floating_text_with_bg(
                    video_w,
                    video_h,
                    eff_f,
                    &text_cased,
                    ref_scale,
                    item.text_color,
                    item.outline,
                    eff_style,
                    eff_emoji,
                    item.visual_fx,
                    item.wrap,
                    bs.text_align,
                    item.background,
                ) {
                    let tw_stages = if item.animation == TextAnimationKind::Typewriter {
                        build_typewriter_stages(
                            video_w,
                            video_h,
                            eff_f,
                            &text_cased,
                            ref_scale,
                            item.text_color,
                            item.outline,
                            eff_style,
                            eff_emoji,
                            item.visual_fx,
                            item.wrap,
                            bs.text_align,
                            item.background,
                        )
                    } else {
                        Vec::new()
                    };
                    animated_text_layers.push(AnimatedCaptionLayer {
                        base_image: block_img,
                        ref_scale,
                        base_pose: item.base_pose(),
                        keyframes: item.keyframes.clone(),
                        applied_transforms: item.applied_transforms.clone(),
                        shake: item.visual_fx.shake,
                        max_scale: 20.0,
                        fade_in_secs: item.fade_in_secs,
                        fade_out_secs: item.fade_out_secs,
                        start_secs: if item.timed { item.start_secs } else { None },
                        end_secs: if item.timed { item.end_secs } else { None },
                        animation: item.animation,
                        anim_duration_secs: item.anim_duration_secs,
                        typewriter_stages: tw_stages,
                        item_effects: item.item_effects.clone(),
                    });
                }
            } else if item.timed {
                let mut layer = RgbaImage::from_pixel(video_w, video_h, Rgba([0, 0, 0, 0]));
                if render_floating_text_block_v2(
                    &mut layer,
                    eff_f,
                    item.id,
                    &text_cased,
                    item.pos_x,
                    item.pos_y,
                    item.size_scale,
                    item.rotation_deg,
                    item.opacity,
                    item.text_color,
                    item.outline,
                    eff_style,
                    eff_emoji,
                    item.visual_fx,
                    item.wrap,
                    bs.text_align,
                    item.background,
                    &[],
                    0.0,
                )
                .is_some()
                {
                    timed_layers.push(TimedCaptionLayer {
                        image: layer,
                        start_secs: item.start_secs,
                        end_secs: item.end_secs,
                    });
                }
            } else {
                let dst = untimed_canvas.get_or_insert_with(|| {
                    RgbaImage::from_pixel(video_w, video_h, Rgba([0, 0, 0, 0]))
                });
                let _ = render_floating_text_block_v2(
                    dst,
                    eff_f,
                    item.id,
                    &text_cased,
                    item.pos_x,
                    item.pos_y,
                    item.size_scale,
                    item.rotation_deg,
                    item.opacity,
                    item.text_color,
                    item.outline,
                    eff_style,
                    eff_emoji,
                    item.visual_fx,
                    item.wrap,
                    bs.text_align,
                    item.background,
                    &[],
                    0.0,
                );
            }
        }
    }

    let mut on_video_layers = Vec::new();
    if let Some(img) = untimed_canvas {
        on_video_layers.push(TimedCaptionLayer {
            image: img,
            start_secs: None,
            end_secs: None,
        });
    }
    on_video_layers.extend(timed_layers);

    let (inner_w_for_poster, inner_h_for_poster) = if let Some(ref b) = banner {
        match config.banner_position {
            BannerPosition::Left | BannerPosition::Right => (video_w + b.width(), video_h),
            BannerPosition::Above | BannerPosition::Below => (video_w, video_h + b.height()),
        }
    } else {
        (video_w, video_h)
    };
    let poster = render_demotivational_frame(config, font, inner_w_for_poster, inner_h_for_poster);

    if banner.is_none()
        && poster.is_none()
        && on_video_layers.is_empty()
        && animated_text_layers.is_empty()
    {
        return None;
    }

    Some(RenderedCaptionLayers {
        banner,
        poster,
        on_video_layers,
        animated_text_layers,
    })
}

fn eval_animated_caption_pose(
    layer: &AnimatedCaptionLayer,
    t_src: f64,
    ov_s: f64,
    ov_e: f64,
    clip_start: f64,
    clip_end: f64,
) -> (EvaluatedOverlayPose, Option<usize>) {
    let mut pose = evaluate_keyframes_pose(
        layer.base_pose,
        &layer.keyframes,
        0.0,
        0.0,
        layer.start_secs,
        layer.end_secs,
        t_src,
        clip_start,
        clip_end,
    );
    apply_transform_effects_to_pose(
        &mut pose,
        &layer.applied_transforms,
        t_src,
        0.1,
        layer.max_scale.max(4.0),
    );
    if layer.shake > 0.01 {
        let amp = (0.018 * layer.shake.clamp(0.0, 50.0)).min(0.45);
        pose.pos_x += (t_src as f32 * 53.0).sin() * amp;
        pose.pos_y += (t_src as f32 * 67.0).cos() * amp;
    }
    let mut fade = 1.0_f32;
    if layer.fade_in_secs > 0.005 {
        let dt = (t_src - ov_s).max(0.0);
        fade = fade.min((dt / layer.fade_in_secs).clamp(0.0, 1.0) as f32);
    }
    if layer.fade_out_secs > 0.005 {
        let dt = (ov_e - t_src).max(0.0);
        fade = fade.min((dt / layer.fade_out_secs).clamp(0.0, 1.0) as f32);
    }
    pose.opacity = (pose.opacity * fade).clamp(0.0, 1.0);

    let elapsed = (t_src - ov_s).max(0.0);
    let mut tw_idx: Option<usize> = None;
    if layer.animation != TextAnimationKind::None {
        if layer.animation == TextAnimationKind::Typewriter && !layer.typewriter_stages.is_empty() {
            let dur = layer.anim_duration_secs.clamp(0.05, 3600.0) as f64;
            let u = (elapsed / dur).clamp(0.0, 1.0);
            let n = layer.typewriter_stages.len();
            let k = ((u * n as f64).ceil() as usize).clamp(1, n);
            tw_idx = Some(k - 1);
        } else {
            let (ap, _) = apply_text_animation(
                layer.animation,
                layer.anim_duration_secs,
                elapsed,
                pose,
                "",
            );
            pose = ap;
        }
    }
    if !layer.item_effects.is_empty() {
        let ifx = crate::effects::evaluate_effects_preview(&layer.item_effects, t_src);
        pose.scale *= ifx.zoom_factor.clamp(1.0, 5.0);
        pose.pos_x += ifx.shake_offset_norm.0;
        pose.pos_y += ifx.shake_offset_norm.1;
    }
    (pose, tw_idx)
}

/// Render an animated `"On Timeline"` text layer (`AnimatedCaptionLayer`) into a lossless
/// tight-bounded APNG aligned with `[ov_s, ov_e]` at `speed`.
#[allow(clippy::too_many_arguments)]
pub fn render_animated_caption_layer_apng(
    layer: &AnimatedCaptionLayer,
    canvas_w: u32,
    canvas_h: u32,
    clip_start: f64,
    clip_end: f64,
    speed: f64,
    out_path: &Path,
) -> Result<(i32, i32, f64), String> {
    let spd = speed.clamp(0.0625, 32.0);
    let ov_s = layer.start_secs.unwrap_or(clip_start).max(clip_start);
    let ov_e = layer.end_secs.unwrap_or(clip_end).min(clip_end);
    let active_src_dur = (ov_e - ov_s).max(0.05);
    let active_out_dur = (active_src_dur / spd).max(0.05);

    let mut fps = 60.0_f64;
    let mut n_frames = (active_out_dur * fps).ceil().max(2.0) as usize;
    if n_frames > 1800 {
        n_frames = 1800;
        fps = (n_frames as f64 / active_out_dur).clamp(12.0, 60.0);
    }
    let delay_ms = ((1000.0 / fps).round() as u16).clamp(16, 500);

    let base_w = layer.base_image.width().max(2) as f32;
    let base_h = layer.base_image.height().max(2) as f32;
    let ref_s = layer.ref_scale.max(0.05);

    let mut poses = Vec::with_capacity(n_frames);
    let mut min_x = canvas_w as i32;
    let mut min_y = canvas_h as i32;
    let mut max_x = 0i32;
    let mut max_y = 0i32;

    for i in 0..n_frames {
        let u = if n_frames <= 1 {
            0.0
        } else {
            i as f64 / (n_frames - 1) as f64
        };
        let t_src = ov_s + u * active_src_dur;
        let (pose, tw_idx) = eval_animated_caption_pose(layer, t_src, ov_s, ov_e, clip_start, clip_end);
        let rel = (pose.scale / ref_s).clamp(0.05, 8.0);
        let dw = (base_w * rel).max(2.0);
        let dh = (base_h * rel).max(2.0);
        let cx = pose.pos_x.clamp(-0.6, 1.6) * canvas_w as f32;
        let cy = pose.pos_y.clamp(-0.6, 1.6) * canvas_h as f32;
        let rad = pose.rotation_deg.to_radians();
        let c = rad.cos().abs();
        let s = rad.sin().abs();
        let ex = (dw * 0.5) * c + (dh * 0.5) * s + 2.0;
        let ey = (dw * 0.5) * s + (dh * 0.5) * c + 2.0;
        min_x = min_x.min((cx - ex).floor() as i32);
        min_y = min_y.min((cy - ey).floor() as i32);
        max_x = max_x.max((cx + ex).ceil() as i32);
        max_y = max_y.max((cy + ey).ceil() as i32);
        poses.push((pose, tw_idx, t_src));
    }

    let box_x = min_x.clamp(0, (canvas_w as i32 - 2).max(0));
    let box_y = min_y.clamp(0, (canvas_h as i32 - 2).max(0));
    let box_x1 = max_x.clamp(box_x + 2, canvas_w as i32);
    let box_y1 = max_y.clamp(box_y + 2, canvas_h as i32);
    let box_w = (box_x1 - box_x).max(2) as u32;
    let box_h = (box_y1 - box_y).max(2) as u32;

    let mut encoded_frames: Vec<(Vec<u8>, Vec<Vec<u8>>, u16)> = Vec::with_capacity(n_frames);
    for (pose, tw_idx, t_src) in poses {
        let mut frame_canvas = RgbaImage::from_pixel(box_w, box_h, Rgba([0, 0, 0, 0]));
        if pose.opacity > 0.005 {
            let src_img = tw_idx
                .and_then(|k| layer.typewriter_stages.get(k))
                .unwrap_or(&layer.base_image);
            let rel = (pose.scale / ref_s).clamp(0.05, 8.0);
            let target_w = (src_img.width() as f32 * rel).round().max(2.0) as u32;
            let target_h = (src_img.height() as f32 * rel).round().max(2.0) as u32;
            let mut resized = if target_w == src_img.width() && target_h == src_img.height() {
                src_img.clone()
            } else {
                image::imageops::resize(
                    src_img,
                    target_w,
                    target_h,
                    image::imageops::FilterType::Triangle,
                )
            };
            if !layer.item_effects.is_empty() {
                apply_item_effects_to_rgba(&mut resized, &layer.item_effects, t_src);
            }
            let cx = pose.pos_x.clamp(-0.6, 1.6) * canvas_w as f32 - box_x as f32;
            let cy = pose.pos_y.clamp(-0.6, 1.6) * canvas_h as f32 - box_y as f32;
            let norm_rot = pose.rotation_deg.rem_euclid(360.0);
            if norm_rot.abs() < 0.05 || (360.0 - norm_rot).abs() < 0.05 {
                let dst_x = (cx - resized.width() as f32 * 0.5).round() as i32;
                let dst_y = (cy - resized.height() as f32 * 0.5).round() as i32;
                crate::overlay::blend_rgba_over(
                    &mut frame_canvas,
                    &resized,
                    dst_x,
                    dst_y,
                    pose.opacity,
                );
            } else {
                crate::overlay::blend_rgba_over_rotated(
                    &mut frame_canvas,
                    &resized,
                    cx,
                    cy,
                    pose.rotation_deg.to_radians(),
                    pose.opacity,
                );
            }
        }
        let (ihdr, idats) = crate::overlay::encode_rgba_png_chunks(&frame_canvas)?;
        encoded_frames.push((ihdr, idats, delay_ms));
    }

    crate::overlay::write_apng_from_chunks(box_w, box_h, &encoded_frames, 1, out_path)?;
    Ok((box_x, box_y, fps))
}

/// Render an animated caption layer directly to a lossless FFV1 BGRA `.mkv` by piping raw RGBA
/// frames into FFmpeg at the exact `target_fps` (no 360-frame cap, no integer-ms APNG drift).
pub fn render_animated_caption_layer_mkv(
    layer: &AnimatedCaptionLayer,
    canvas_w: u32,
    canvas_h: u32,
    clip_start: f64,
    clip_end: f64,
    speed: f64,
    target_fps: f64,
    out_path: &Path,
) -> Result<(i32, i32, u32, u32, f64), String> {
    use std::io::Write;
    use std::process::Stdio;

    let spd = speed.clamp(0.0625, 32.0);
    let ov_s = layer.start_secs.unwrap_or(clip_start).max(clip_start);
    let ov_e = layer.end_secs.unwrap_or(clip_end).min(clip_end);
    let active_src_dur = (ov_e - ov_s).max(0.05);
    let active_out_dur = (active_src_dur / spd).max(0.05);

    let fps = if target_fps.is_finite() && target_fps > 0.5 {
        target_fps.clamp(1.0, 240.0)
    } else {
        60.0
    };
    let n_frames = (active_out_dur * fps).ceil().max(2.0) as usize;

    let base_w = layer.base_image.width().max(2) as f32;
    let base_h = layer.base_image.height().max(2) as f32;
    let ref_s = layer.ref_scale.max(0.05);

    let mut poses = Vec::with_capacity(n_frames);
    let mut min_x = canvas_w as i32;
    let mut min_y = canvas_h as i32;
    let mut max_x = 0i32;
    let mut max_y = 0i32;

    for i in 0..n_frames {
        let u = if n_frames <= 1 {
            0.0
        } else {
            i as f64 / (n_frames - 1) as f64
        };
        let t_src = ov_s + u * active_src_dur;
        let (pose, tw_idx) = eval_animated_caption_pose(layer, t_src, ov_s, ov_e, clip_start, clip_end);
        let rel = (pose.scale / ref_s).clamp(0.05, 8.0);
        let dw = (base_w * rel).max(2.0);
        let dh = (base_h * rel).max(2.0);
        let cx = pose.pos_x.clamp(-0.6, 1.6) * canvas_w as f32;
        let cy = pose.pos_y.clamp(-0.6, 1.6) * canvas_h as f32;
        let rad = pose.rotation_deg.to_radians();
        let c = rad.cos().abs();
        let s = rad.sin().abs();
        let ex = (dw * 0.5) * c + (dh * 0.5) * s + 2.0;
        let ey = (dw * 0.5) * s + (dh * 0.5) * c + 2.0;
        min_x = min_x.min((cx - ex).floor() as i32);
        min_y = min_y.min((cy - ey).floor() as i32);
        max_x = max_x.max((cx + ex).ceil() as i32);
        max_y = max_y.max((cy + ey).ceil() as i32);
        poses.push((pose, tw_idx, t_src));
    }

    let box_x = min_x.clamp(0, (canvas_w as i32 - 2).max(0)) & !1;
    let box_y = min_y.clamp(0, (canvas_h as i32 - 2).max(0)) & !1;
    let box_x1 = max_x.clamp(box_x + 2, canvas_w as i32);
    let box_y1 = max_y.clamp(box_y + 2, canvas_h as i32);
    let box_w = ((box_x1 - box_x).max(2) as u32 + 1) & !1;
    let box_h = ((box_y1 - box_y).max(2) as u32 + 1) & !1;

    let mut child = crate::platform::tool_command("ffmpeg")
        .args(["-y", "-v", "error", "-nostdin"])
        .args(["-f", "rawvideo", "-pix_fmt", "rgba"])
        .args(["-s", &format!("{box_w}x{box_h}")])
        .args(["-r", &format!("{fps:.4}")])
        .args(["-i", "pipe:0"])
        .args(["-c:v", "ffv1", "-level", "3", "-pix_fmt", "bgra"])
        .arg(out_path)
        .stdin(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Failed to spawn ffmpeg for animated text pipe: {e}"))?;

    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| "Failed to open ffmpeg stdin pipe".to_string())?;

    let mut write_err: Option<String> = None;
    for (pose, tw_idx, t_src) in poses {
        let mut frame_canvas = RgbaImage::from_pixel(box_w, box_h, Rgba([0, 0, 0, 0]));
        if pose.opacity > 0.005 {
            let src_img = tw_idx
                .and_then(|k| layer.typewriter_stages.get(k))
                .unwrap_or(&layer.base_image);
            let rel = (pose.scale / ref_s).clamp(0.05, 8.0);
            let target_w = (src_img.width() as f32 * rel).round().max(2.0) as u32;
            let target_h = (src_img.height() as f32 * rel).round().max(2.0) as u32;
            let mut resized = if target_w == src_img.width() && target_h == src_img.height() {
                src_img.clone()
            } else {
                image::imageops::resize(
                    src_img,
                    target_w,
                    target_h,
                    image::imageops::FilterType::Triangle,
                )
            };
            if !layer.item_effects.is_empty() {
                apply_item_effects_to_rgba(&mut resized, &layer.item_effects, t_src);
            }
            let cx = pose.pos_x.clamp(-0.6, 1.6) * canvas_w as f32 - box_x as f32;
            let cy = pose.pos_y.clamp(-0.6, 1.6) * canvas_h as f32 - box_y as f32;
            let norm_rot = pose.rotation_deg.rem_euclid(360.0);
            if norm_rot.abs() < 0.05 || (360.0 - norm_rot).abs() < 0.05 {
                let dst_x = (cx - resized.width() as f32 * 0.5).round() as i32;
                let dst_y = (cy - resized.height() as f32 * 0.5).round() as i32;
                crate::overlay::blend_rgba_over(
                    &mut frame_canvas,
                    &resized,
                    dst_x,
                    dst_y,
                    pose.opacity,
                );
            } else {
                crate::overlay::blend_rgba_over_rotated(
                    &mut frame_canvas,
                    &resized,
                    cx,
                    cy,
                    pose.rotation_deg.to_radians(),
                    pose.opacity,
                );
            }
        }
        if let Err(e) = stdin.write_all(frame_canvas.as_raw()) {
            write_err = Some(format!("Failed writing RGBA text frame: {e}"));
            break;
        }
    }
    drop(stdin);
    let output = child
        .wait_with_output()
        .map_err(|e| format!("Failed waiting for ffmpeg text pipe: {e}"))?;
    if let Some(err) = write_err {
        return Err(err);
    }
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("ffmpeg text pipe failed: {stderr}"));
    }
    Ok((box_x, box_y, box_w, box_h, fps))
}

/// Shared entrance / transition pose animation for text, images, GIFs, and video overlays.
/// - `SlamTop` / `SlamBottom`: heavy accelerating gravity slam (`k^3`) with incoming scale rush + damped impact squash/rebound & shudder!
/// - `SlideTop` / `SlideBottom` / `SlideLeft` / `SlideRight`: smooth cubic ease-out glide into position.
/// - `PopIn`: elastic scale pop-in with overshoot.
/// - `Bounce`: continuous rhythmic bounce.
pub fn apply_entrance_animation(
    kind: TextAnimationKind,
    dur_secs: f32,
    elapsed_secs: f64,
    mut pose: EvaluatedOverlayPose,
) -> EvaluatedOverlayPose {
    if kind == TextAnimationKind::None || kind == TextAnimationKind::Typewriter {
        return pose;
    }
    let dur = dur_secs.clamp(0.05, 3600.0);
    let u = (elapsed_secs.max(0.0) as f32 / dur).clamp(0.0, 1.0);
    let ease_out_cubic = 1.0 - (1.0 - u).powi(3);
    match kind {
        TextAnimationKind::None | TextAnimationKind::Typewriter => pose,
        TextAnimationKind::SlamTop | TextAnimationKind::SlamBottom => {
            let dir = if kind == TextAnimationKind::SlamTop { -1.0 } else { 1.0 };
            if u < 0.55 {
                // Phase 1: Accelerating gravity slam + dramatic incoming oversized rush
                let k = (u / 0.55).clamp(0.0, 1.0);
                let drop = k * k * k;
                pose.pos_y += dir * (1.0 - drop) * 0.85;
                pose.scale *= 1.45 - 0.45 * drop;
            } else if u < 1.0 {
                // Phase 2: Heavy impact hit — damped squash/rebound, recoil bounce & brief shudder
                let imp = ((u - 0.55) / 0.45).clamp(0.0, 1.0);
                let decay = (-imp * 5.2).exp() * (1.0 - imp);
                pose.scale *= (1.0 - 0.18 * decay * (imp * 14.0).sin()).max(0.2);
                pose.pos_y -= dir * 0.045 * decay * (imp * 15.0).sin();
                pose.pos_x += 0.018 * decay * (imp * 29.0).sin();
                pose.rotation_deg += 4.2 * decay * (imp * 21.0).sin();
            }
            pose
        }
        TextAnimationKind::SlideTop => {
            pose.pos_y -= (1.0 - ease_out_cubic) * 0.72;
            pose
        }
        TextAnimationKind::SlideBottom => {
            pose.pos_y += (1.0 - ease_out_cubic) * 0.72;
            pose
        }
        TextAnimationKind::SlideLeft => {
            pose.pos_x -= (1.0 - ease_out_cubic) * 0.78;
            pose
        }
        TextAnimationKind::SlideRight => {
            pose.pos_x += (1.0 - ease_out_cubic) * 0.78;
            pose
        }
        TextAnimationKind::PopIn => {
            let overshoot = (u * std::f32::consts::PI).sin() * 0.16;
            pose.scale *= (0.06 + 0.94 * ease_out_cubic + overshoot).max(0.05);
            pose
        }
        TextAnimationKind::Bounce => {
            pose.pos_y -= (elapsed_secs as f32 * 7.5).sin().abs() * 0.06;
            pose
        }
    }
}

/// Evaluate a freeform text entrance/loop animation (`SlamTop`, `SlideTop`, `Typewriter`, `PopIn`, etc.).
pub fn apply_text_animation(
    kind: TextAnimationKind,
    dur_secs: f32,
    elapsed_secs: f64,
    pose: EvaluatedOverlayPose,
    full_text: &str,
) -> (EvaluatedOverlayPose, String) {
    if kind == TextAnimationKind::None {
        return (pose, full_text.to_string());
    }
    if kind == TextAnimationKind::Typewriter {
        let dur = dur_secs.clamp(0.05, 3600.0);
        let u = (elapsed_secs.max(0.0) as f32 / dur).clamp(0.0, 1.0);
        let total = full_text.chars().count();
        if total == 0 || u >= 0.999 {
            return (pose, full_text.to_string());
        }
        let keep = ((u * total as f32).ceil() as usize).clamp(1, total);
        let sliced: String = full_text.chars().take(keep).collect();
        return (pose, sliced);
    }
    (
        apply_entrance_animation(kind, dur_secs, elapsed_secs, pose),
        full_text.to_string(),
    )
}

fn paint_text_bg_box(img: &mut RgbaImage, bg: TextBackgroundSettings) {
    if !bg.enabled || bg.opacity <= 0.005 {
        return;
    }
    let w = img.width() as usize;
    let h = img.height() as usize;
    if w == 0 || h == 0 {
        return;
    }
    let a = (bg.opacity.clamp(0.0, 1.0) * 255.0).round() as u8;
    let r = bg.corner_radius_px.clamp(0.0, 48.0).min((w.min(h) as f32) * 0.5);
    let fill_px = [bg.color[0], bg.color[1], bg.color[2], a];
    let r_int = r.ceil() as usize;
    let r2 = r * r + 0.5;
    let raw = img.as_mut();
    for y in 0..h {
        let row = y * w * 4;
        let in_corner_y = y < r_int || y + r_int >= h;
        if !in_corner_y || r <= 0.5 {
            for x in 0..w {
                let o = row + x * 4;
                raw[o..o + 4].copy_from_slice(&fill_px);
            }
        } else {
            let dy = if (y as f32) < r {
                r - y as f32
            } else {
                y as f32 - (h as f32 - 1.0 - r)
            };
            let dy2 = dy * dy;
            let mid_start = r_int.min(w);
            let mid_end = w.saturating_sub(r_int).max(mid_start);
            for x in 0..mid_start {
                let dx = r - x as f32;
                if dx * dx + dy2 <= r2 {
                    let o = row + x * 4;
                    raw[o..o + 4].copy_from_slice(&fill_px);
                }
            }
            for x in mid_start..mid_end {
                let o = row + x * 4;
                raw[o..o + 4].copy_from_slice(&fill_px);
            }
            for x in mid_end..w {
                let dx = x as f32 - (w as f32 - 1.0 - r);
                if dx * dx + dy2 <= r2 {
                    let o = row + x * 4;
                    raw[o..o + 4].copy_from_slice(&fill_px);
                }
            }
        }
    }
}

fn apply_item_effects_to_rgba(
    img: &mut RgbaImage,
    item_effects: &[crate::effects::VideoEffect],
    eval_t: f64,
) {
    if item_effects.is_empty() {
        return;
    }
    let ev = crate::effects::evaluate_effects_preview(item_effects, eval_t);
    if ev.has_pixel_fx() {
        let (w, h) = (img.width() as usize, img.height() as usize);
        let processed = crate::effects::apply_pixel_effects_preview(img.as_raw(), w, h, &ev);
        if processed.len() == img.as_raw().len() {
            let raw = img.as_mut();
            let preserve_blurred_alpha = ev.blur_radius > 0 || ev.pixelate_block > 0;
            for i in (0..raw.len()).step_by(4) {
                if preserve_blurred_alpha {
                    raw[i] = processed[i];
                    raw[i + 1] = processed[i + 1];
                    raw[i + 2] = processed[i + 2];
                    raw[i + 3] = processed[i + 3];
                } else if raw[i + 3] > 0 {
                    raw[i] = processed[i];
                    raw[i + 1] = processed[i + 1];
                    raw[i + 2] = processed[i + 2];
                }
            }
        }
    }
    if let Some((col, alpha)) = ev.color_wash {
        let a = alpha.clamp(0.0, 1.0);
        if a > 0.005 {
            let raw = img.as_mut();
            for i in (0..raw.len()).step_by(4) {
                if raw[i + 3] > 0 {
                    raw[i] = (raw[i] as f32 * (1.0 - a) + col[0] as f32 * a).clamp(0.0, 255.0) as u8;
                    raw[i + 1] =
                        (raw[i + 1] as f32 * (1.0 - a) + col[1] as f32 * a).clamp(0.0, 255.0) as u8;
                    raw[i + 2] =
                        (raw[i + 2] as f32 * (1.0 - a) + col[2] as f32 * a).clamp(0.0, 255.0) as u8;
                }
            }
        }
    }
}

/// Render live preview textures (simultaneous optional Above Video banner + composited On-Video text
/// visible at `time_secs`) plus interactive hit-boxes for all visible Free Floating text items.
pub fn render_caption_preview_at(
    config: &CaptionConfig,
    font: &FontVec,
    video_w: u32,
    video_h: u32,
    time_secs: Option<f64>,
    clip_end_secs: f64,
) -> Option<RenderedCaptionPreview> {
    if !config.is_active() || video_w < 16 || video_h < 16 {
        return None;
    }
    #[cfg(test)]
    let mut font_px = compute_dynamic_font_px(video_w, video_h, config.size_scale);
    let banner = render_above_banner_only(config, font, video_w, video_h).map(|(img, _px)| {
        #[cfg(test)]
        {
            font_px = _px;
        }
        img
    });

    let mut canvas: Option<RgbaImage> = None;
    let mut floating_boxes = Vec::new();
    let eval_t = time_secs.unwrap_or(0.0);

    if is_text_block_visible_at(
        config.top_bottom_timed,
        config.top_bottom_start_secs,
        config.top_bottom_end_secs,
        time_secs,
        clip_end_secs,
    ) {
        if let Some((tb_img, _px)) = render_top_bottom_only(config, font, video_w, video_h) {
            #[cfg(test)]
            {
                font_px = _px;
            }
            if config.has_top_bottom_motion() && time_secs.is_some() {
                let pose = config.evaluate_top_bottom_pose_at(eval_t, 0.0, clip_end_secs);
                if pose.opacity > 0.005 {
                    let dst = canvas.get_or_insert_with(|| {
                        RgbaImage::from_pixel(video_w, video_h, Rgba([0, 0, 0, 0]))
                    });
                    let tw = ((tb_img.width() as f32) * pose.scale.clamp(0.1, 4.0))
                        .round()
                        .max(2.0) as u32;
                    let th = ((tb_img.height() as f32) * pose.scale.clamp(0.1, 4.0))
                        .round()
                        .max(2.0) as u32;
                    let img_to_draw = if tw == tb_img.width() && th == tb_img.height() {
                        tb_img
                    } else {
                        image::imageops::resize(
                            &tb_img,
                            tw,
                            th,
                            image::imageops::FilterType::Triangle,
                        )
                    };
                    let cx = pose.pos_x.clamp(-0.25, 1.25) * video_w as f32;
                    let cy = pose.pos_y.clamp(-0.25, 1.25) * video_h as f32;
                    let norm_rot = pose.rotation_deg.rem_euclid(360.0);
                    if norm_rot.abs() < 0.05 || (360.0 - norm_rot).abs() < 0.05 {
                        let dx = (cx - img_to_draw.width() as f32 * 0.5).round() as i32;
                        let dy = (cy - img_to_draw.height() as f32 * 0.5).round() as i32;
                        crate::overlay::blend_rgba_over(dst, &img_to_draw, dx, dy, pose.opacity);
                    } else {
                        crate::overlay::blend_rgba_over_rotated(
                            dst,
                            &img_to_draw,
                            cx,
                            cy,
                            pose.rotation_deg.to_radians(),
                            pose.opacity,
                        );
                    }
                }
            } else {
                let dst = canvas.get_or_insert_with(|| {
                    RgbaImage::from_pixel(video_w, video_h, Rgba([0, 0, 0, 0]))
                });
                crate::overlay::blend_rgba_over(dst, &tb_img, 0, 0, 1.0);
            }
        }
    }

    if config.is_free_enabled() {
        if !config.free_text.trim().is_empty()
            && is_text_block_visible_at(
                config.free_primary_timed,
                config.free_primary_start_secs,
                config.free_primary_end_secs,
                time_secs,
                clip_end_secs,
            )
        {
            let pose = if time_secs.is_some() {
                config.evaluate_free_primary_pose_at(eval_t, 0.0, clip_end_secs)
            } else {
                EvaluatedOverlayPose {
                    pos_x: config.pos_x,
                    pos_y: config.pos_y,
                    scale: config.free_size_scale,
                    rotation_deg: config.free_rotation_deg,
                    opacity: config.free_primary_opacity,
                }
            };
            if pose.opacity > 0.005 {
                let dst = canvas.get_or_insert_with(|| {
                    RgbaImage::from_pixel(video_w, video_h, Rgba([0, 0, 0, 0]))
                });
                let bs = &config.free_primary_block_style;
                let custom_f = bs.font.as_ref().and_then(load_font_choice);
                let eff_f = custom_f.as_deref().unwrap_or(font);
                let eff_emoji = bs.emoji_style.unwrap_or(config.emoji_style);
                let eff_upper = bs.uppercase || config.uppercase;
                let eff_style = if bs.style != TextStyleFlags::default() {
                    bs.style
                } else {
                    config.style
                };
                let elapsed = (eval_t - config.free_primary_start_secs.unwrap_or(0.0)).max(0.0);
                let raw_txt = apply_case(&config.free_text, eff_upper);
                let (anim_pose, anim_txt) = if time_secs.is_some() {
                    apply_text_animation(
                        config.free_primary_anim,
                        config.free_primary_anim_duration,
                        elapsed,
                        pose,
                        &raw_txt,
                    )
                } else {
                    (pose, raw_txt)
                };
                if let Some((fbox, _px)) = render_floating_text_block_v2(
                    dst,
                    eff_f,
                    0,
                    &anim_txt,
                    anim_pose.pos_x,
                    anim_pose.pos_y,
                    anim_pose.scale,
                    anim_pose.rotation_deg,
                    anim_pose.opacity,
                    config.free_text_color,
                    config.free_primary_outline,
                    eff_style,
                    eff_emoji,
                    config.free_primary_fx,
                    config.free_wrap,
                    bs.text_align,
                    config.free_primary_bg,
                    &config.free_primary_item_effects,
                    eval_t,
                ) {
                    #[cfg(test)]
                    {
                        font_px = _px;
                    }
                    floating_boxes.push(fbox);
                }
            }
        }

        for item in &config.extra_free_texts {
            if !item.enabled || item.text.trim().is_empty() {
                continue;
            }
            if !is_text_block_visible_at(
                item.timed,
                item.start_secs,
                item.end_secs,
                time_secs,
                clip_end_secs,
            ) {
                continue;
            }
            let pose = if time_secs.is_some() {
                item.evaluate_pose_at(eval_t, 0.0, clip_end_secs)
            } else {
                item.base_pose()
            };
            if pose.opacity <= 0.005 {
                continue;
            }
            let dst = canvas
                .get_or_insert_with(|| RgbaImage::from_pixel(video_w, video_h, Rgba([0, 0, 0, 0])));
            let bs = &item.block_style;
            let custom_f = bs.font.as_ref().and_then(load_font_choice);
            let eff_f = custom_f.as_deref().unwrap_or(font);
            let eff_emoji = bs.emoji_style.unwrap_or(config.emoji_style);
            let eff_upper = bs.uppercase || config.uppercase;
            let eff_style = if bs.style != TextStyleFlags::default() {
                bs.style
            } else {
                item.style
            };
            let elapsed = (eval_t - item.start_secs.unwrap_or(0.0)).max(0.0);
            let raw_txt = apply_case(&item.text, eff_upper);
            let (anim_pose, anim_txt) = if time_secs.is_some() {
                apply_text_animation(
                    item.animation,
                    item.anim_duration_secs,
                    elapsed,
                    pose,
                    &raw_txt,
                )
            } else {
                (pose, raw_txt)
            };
            if let Some((fbox, _)) = render_floating_text_block_v2(
                dst,
                eff_f,
                item.id,
                &anim_txt,
                anim_pose.pos_x,
                anim_pose.pos_y,
                anim_pose.scale,
                anim_pose.rotation_deg,
                anim_pose.opacity,
                item.text_color,
                item.outline,
                eff_style,
                eff_emoji,
                item.visual_fx,
                item.wrap,
                bs.text_align,
                item.background,
                &item.item_effects,
                eval_t,
            ) {
                floating_boxes.push(fbox);
            }
        }
    }

    let (inner_w_for_poster, inner_h_for_poster) = if let Some(ref b) = banner {
        match config.banner_position {
            BannerPosition::Left | BannerPosition::Right => (video_w + b.width(), video_h),
            BannerPosition::Above | BannerPosition::Below => (video_w, video_h + b.height()),
        }
    } else {
        (video_w, video_h)
    };
    let poster = render_demotivational_frame(config, font, inner_w_for_poster, inner_h_for_poster);

    if banner.is_none() && poster.is_none() && canvas.is_none() {
        return None;
    }

    Some(RenderedCaptionPreview {
        banner,
        poster,
        on_video: canvas,
        #[cfg(test)]
        font_px,
        floating_boxes,
    })
}

/// Legacy single-image caption entry point (kept for batch mode & existing unit tests).
pub fn render_caption_image(
    config: &CaptionConfig,
    font: &FontVec,
    video_w: u32,
    video_h: u32,
) -> Option<RenderedCaption> {
    let preview = render_caption_preview_at(config, font, video_w, video_h, None, 0.0)?;
    if let Some(banner) = preview.banner {
        if config.mode == CaptionMode::AboveContent && preview.on_video.is_none() {
            return Some(RenderedCaption {
                mode: CaptionMode::AboveContent,
                image: banner,
                #[cfg(test)]
                font_px: preview.font_px,
                #[cfg(test)]
                floating_boxes: Vec::new(),
            });
        }
    }
    if let Some(on_vid) = preview.on_video {
        return Some(RenderedCaption {
            mode: CaptionMode::OnContent,
            image: on_vid,
            #[cfg(test)]
            font_px: preview.font_px,
            #[cfg(test)]
            floating_boxes: preview.floating_boxes,
        });
    }
    None
}

#[allow(clippy::too_many_arguments)]
fn rasterize_floating_text_image(
    video_w: u32,
    video_h: u32,
    font: &FontVec,
    text: &str,
    size_scale: f32,
    text_color: [u8; 3],
    outline: TextOutlineSettings,
    style: TextStyleFlags,
    emoji_style: EmojiStyle,
    visual_fx: TextVisualFx,
    wrap: bool,
    align: TextAlign,
) -> Option<(RgbaImage, f32)> {
    if text.trim().is_empty() {
        return None;
    }
    let max_text_w = (video_w as f32 * 0.90).max(24.0);
    let desired_px = compute_dynamic_font_px(video_w, video_h, size_scale);
    let (font_px, lines) = if wrap {
        let wrapped = wrap_text_break_long_words(font, desired_px, text, max_text_w, emoji_style);
        if wrapped.is_empty() {
            fit_wrapped_lines(
                font,
                text,
                desired_px,
                max_text_w,
                Some(video_h as f32 * 0.92),
                emoji_style,
            )
        } else {
            (desired_px, wrapped)
        }
    } else {
        let mut raw_lines: Vec<String> = text.lines().map(|l| l.to_string()).collect();
        while raw_lines.first().is_some_and(|l| l.trim().is_empty()) {
            raw_lines.remove(0);
        }
        while raw_lines.last().is_some_and(|l| l.trim().is_empty()) {
            raw_lines.pop();
        }
        (desired_px, raw_lines)
    };
    if lines.is_empty() {
        return None;
    }

    let stroke_px = if outline.enabled {
        ((font_px * 0.075 * outline.thickness.clamp(0.3, 2.5)).round() as i32).clamp(1, 36)
    } else {
        0
    };

    let scaled = font.as_scaled(PxScale::from(font_px));
    let ascent = scaled.ascent();
    let line_h = (ascent - scaled.descent() + scaled.line_gap()).max(font_px * 1.12);
    let block_h = line_h * lines.len() as f32;
    let max_line_w = lines
        .iter()
        .map(|l| measure_line_width(font, font_px, l, emoji_style))
        .fold(0.0f32, f32::max)
        .max(8.0);

    let italic_pad = if style.italic { (font_px * 0.25).ceil() } else { 0.0 };
    let fx_pad = if visual_fx.blur > 0.01 || visual_fx.rgb_split > 0.01 {
        let blur_r = (visual_fx.blur.clamp(0.0, 80.0) * 1.5).ceil();
        let split_r = visual_fx.rgb_split.clamp(0.0, 160.0).ceil();
        blur_r * 2.0 + split_r + 2.0
    } else {
        0.0
    };
    let pad = stroke_px as f32 + 6.0 + italic_pad + fx_pad;
    let box_w = (max_line_w + pad * 2.0).ceil().max(8.0) as u32;
    let box_h = (block_h + pad * 2.0).ceil().max(8.0) as u32;
    let bw = box_w as usize;
    let bh = box_h as usize;

    let mut fill_alpha = vec![0u8; bw * bh];
    let mut color_layer: Option<Vec<u8>> = None;
    for (idx, line) in lines.iter().enumerate() {
        let line_w = measure_line_width(font, font_px, line, emoji_style);
        let x = match align {
            TextAlign::Left => pad,
            TextAlign::Center => ((box_w as f32 - line_w) * 0.5).max(0.0),
            TextAlign::Right => (box_w as f32 - pad - line_w).max(0.0),
        };
        let baseline_y = pad + idx as f32 * line_h + ascent;
        rasterize_line_into_layers(
            font,
            font_px,
            line,
            x,
            baseline_y,
            bw,
            bh,
            &mut fill_alpha,
            &mut color_layer,
            style,
            emoji_style,
        );
    }

    let outline_alpha = build_outline_alpha(
        &fill_alpha,
        if outline.outline_emojis {
            color_layer.as_deref()
        } else {
            None
        },
        bw,
        bh,
        stroke_px,
    );

    let mut block_img = RgbaImage::from_pixel(box_w, box_h, Rgba([0, 0, 0, 0]));
    composite_text_onto_image(
        &mut block_img,
        &fill_alpha,
        outline_alpha.as_deref(),
        color_layer.as_deref(),
        text_color,
        outline.color,
        false,
    );
    if visual_fx.has_pixel_fx() {
        apply_text_visual_fx_to_image(&mut block_img, visual_fx);
    }
    Some((block_img, font_px))
}

/// Apply per-block pixel visual FX (Grayscale, Invert, RGB Split, Premultiplied 2-pass Blur)
/// directly onto a transparent-background rasterized text image.
fn apply_text_visual_fx_to_image(img: &mut RgbaImage, fx: TextVisualFx) {
    let w = img.width() as usize;
    let h = img.height() as usize;
    if w == 0 || h == 0 {
        return;
    }

    if fx.grayscale {
        for px in img.pixels_mut() {
            if px[3] > 0 {
                let y = (0.299 * px[0] as f32 + 0.587 * px[1] as f32 + 0.114 * px[2] as f32)
                    .round()
                    .clamp(0.0, 255.0) as u8;
                px[0] = y;
                px[1] = y;
                px[2] = y;
            }
        }
    }

    if fx.invert {
        for px in img.pixels_mut() {
            if px[3] > 0 {
                px[0] = 255 - px[0];
                px[1] = 255 - px[1];
                px[2] = 255 - px[2];
            }
        }
    }

    if fx.rgb_split > 0.01 {
        let shift = fx.rgb_split.clamp(0.0, 160.0).round().max(1.0) as isize;
        let src = img.as_raw().clone();
        let dst = img.as_mut();
        for y in 0..h {
            let row = y * w;
            for x in 0..w {
                let rx = (x as isize - shift).clamp(0, w as isize - 1) as usize;
                let bx = (x as isize + shift).clamp(0, w as isize - 1) as usize;
                let ro = (row + rx) * 4;
                let go = (row + x) * 4;
                let bo = (row + bx) * 4;
                let ra = src[ro + 3] as f32 / 255.0;
                let ga = src[go + 3] as f32 / 255.0;
                let ba = src[bo + 3] as f32 / 255.0;
                let out_a = ra.max(ga).max(ba);
                if out_a <= 0.001 {
                    dst[go] = 0;
                    dst[go + 1] = 0;
                    dst[go + 2] = 0;
                    dst[go + 3] = 0;
                } else {
                    dst[go] = ((src[ro] as f32 * ra) / out_a).round().clamp(0.0, 255.0) as u8;
                    dst[go + 1] =
                        ((src[go + 1] as f32 * ga) / out_a).round().clamp(0.0, 255.0) as u8;
                    dst[go + 2] =
                        ((src[bo + 2] as f32 * ba) / out_a).round().clamp(0.0, 255.0) as u8;
                    dst[go + 3] = (out_a * 255.0).round().clamp(0.0, 255.0) as u8;
                }
            }
        }
    }

    if fx.blur > 0.01 {
        let r = (fx.blur.clamp(0.0, 80.0) * 1.5).round().max(1.0) as isize;
        let raw = img.as_raw();
        let mut premul = vec![0.0_f32; w * h * 4];
        for i in 0..(w * h) {
            let o = i * 4;
            let a = raw[o + 3] as f32 / 255.0;
            premul[o] = raw[o] as f32 * a;
            premul[o + 1] = raw[o + 1] as f32 * a;
            premul[o + 2] = raw[o + 2] as f32 * a;
            premul[o + 3] = a;
        }

        let mut tmp = vec![0.0_f32; w * h * 4];
        let win = (2 * r + 1) as f32;
        for _pass in 0..2 {
            // Horizontal pass
            for y in 0..h {
                let row = y * w;
                let mut acc = [0.0_f32; 4];
                for dx in -r..=r {
                    let sx = dx.clamp(0, w as isize - 1) as usize;
                    let o = (row + sx) * 4;
                    acc[0] += premul[o];
                    acc[1] += premul[o + 1];
                    acc[2] += premul[o + 2];
                    acc[3] += premul[o + 3];
                }
                for x in 0..w {
                    let dst_o = (row + x) * 4;
                    tmp[dst_o] = acc[0] / win;
                    tmp[dst_o + 1] = acc[1] / win;
                    tmp[dst_o + 2] = acc[2] / win;
                    tmp[dst_o + 3] = acc[3] / win;
                    let rem_x = (x as isize - r).clamp(0, w as isize - 1) as usize;
                    let add_x = (x as isize + r + 1).clamp(0, w as isize - 1) as usize;
                    let ro = (row + rem_x) * 4;
                    let ao = (row + add_x) * 4;
                    acc[0] += premul[ao] - premul[ro];
                    acc[1] += premul[ao + 1] - premul[ro + 1];
                    acc[2] += premul[ao + 2] - premul[ro + 2];
                    acc[3] += premul[ao + 3] - premul[ro + 3];
                }
            }
            // Cache-friendly row-major vertical pass
            let mut col = vec![[0.0_f32; 4]; w];
            for dy in -r..=r {
                let sy = dy.clamp(0, h as isize - 1) as usize;
                let row = sy * w;
                for x in 0..w {
                    let o = (row + x) * 4;
                    col[x][0] += tmp[o];
                    col[x][1] += tmp[o + 1];
                    col[x][2] += tmp[o + 2];
                    col[x][3] += tmp[o + 3];
                }
            }
            for y in 0..h {
                let row = y * w;
                let rem_row = (y as isize - r).clamp(0, h as isize - 1) as usize * w;
                let add_row = (y as isize + r + 1).clamp(0, h as isize - 1) as usize * w;
                for x in 0..w {
                    let dst_o = (row + x) * 4;
                    premul[dst_o] = col[x][0] / win;
                    premul[dst_o + 1] = col[x][1] / win;
                    premul[dst_o + 2] = col[x][2] / win;
                    premul[dst_o + 3] = col[x][3] / win;
                    let ro = (rem_row + x) * 4;
                    let ao = (add_row + x) * 4;
                    col[x][0] += tmp[ao] - tmp[ro];
                    col[x][1] += tmp[ao + 1] - tmp[ro + 1];
                    col[x][2] += tmp[ao + 2] - tmp[ro + 2];
                    col[x][3] += tmp[ao + 3] - tmp[ro + 3];
                }
            }
        }

        let dst = img.as_mut();
        for i in 0..(w * h) {
            let o = i * 4;
            let a = premul[o + 3];
            if a <= 0.002 {
                dst[o] = 0;
                dst[o + 1] = 0;
                dst[o + 2] = 0;
                dst[o + 3] = 0;
            } else {
                dst[o] = (premul[o] / a).round().clamp(0.0, 255.0) as u8;
                dst[o + 1] = (premul[o + 1] / a).round().clamp(0.0, 255.0) as u8;
                dst[o + 2] = (premul[o + 2] / a).round().clamp(0.0, 255.0) as u8;
                dst[o + 3] = (a * 255.0).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn render_floating_text_block_v2(
    canvas: &mut RgbaImage,
    font: &FontVec,
    item_id: u64,
    text: &str,
    pos_x: f32,
    pos_y: f32,
    size_scale: f32,
    rotation_deg: f32,
    opacity: f32,
    text_color: [u8; 3],
    outline: TextOutlineSettings,
    style: TextStyleFlags,
    emoji_style: EmojiStyle,
    visual_fx: TextVisualFx,
    wrap: bool,
    align: TextAlign,
    bg: TextBackgroundSettings,
    item_effects: &[crate::effects::VideoEffect],
    eval_t: f64,
) -> Option<(FloatingTextBox, f32)> {
    let video_w = canvas.width().max(1);
    let video_h = canvas.height().max(1);
    let (mut block_img, font_px) = rasterize_floating_text_image(
        video_w,
        video_h,
        font,
        text,
        size_scale,
        text_color,
        outline,
        style,
        emoji_style,
        visual_fx,
        wrap,
        align,
    )?;
    if bg.enabled {
        let extra = bg.padding_px.clamp(0.0, 64.0).round() as u32;
        let nw = block_img.width() + extra * 2;
        let nh = block_img.height() + extra * 2;
        let mut framed = RgbaImage::from_pixel(nw, nh, Rgba([0, 0, 0, 0]));
        paint_text_bg_box(&mut framed, bg);
        crate::overlay::blend_rgba_over(&mut framed, &block_img, extra as i32, extra as i32, 1.0);
        block_img = framed;
    }
    apply_item_effects_to_rgba(&mut block_img, item_effects, eval_t);

    let box_w = block_img.width();
    let box_h = block_img.height();
    let op = opacity.clamp(0.0, 1.0);
    let cx = pos_x.clamp(-0.5, 1.5) * video_w as f32;
    let cy = pos_y.clamp(-0.5, 1.5) * video_h as f32;
    let norm_rot = rotation_deg.rem_euclid(360.0);
    if norm_rot.abs() < 0.05 || (360.0 - norm_rot).abs() < 0.05 {
        let dst_x = (cx - box_w as f32 * 0.5).round() as i32;
        let dst_y = (cy - box_h as f32 * 0.5).round() as i32;
        crate::overlay::blend_rgba_over(canvas, &block_img, dst_x, dst_y, op);
    } else {
        crate::overlay::blend_rgba_over_rotated(
            canvas,
            &block_img,
            cx,
            cy,
            rotation_deg.to_radians(),
            op,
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

/// Word-wrap text at a fixed `font_px` without shrinking the font, breaking extra-long words cleanly
/// on token boundaries so multi-codepoint ZWJ emojis are never split mid-sequence.
fn wrap_text_break_long_words(
    font: &FontVec,
    font_px: f32,
    text: &str,
    max_width: f32,
    emoji_style: EmojiStyle,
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
            // If a single word is wider than max_width, break it across lines by token
            if measure_line_width(font, font_px, word, emoji_style) > max_width {
                if !current.is_empty() {
                    lines.push(std::mem::take(&mut current));
                }
                let mut chunk = String::new();
                for (_, b_start, b_end) in tokenize_line(word, emoji_style) {
                    let piece = &word[b_start..b_end];
                    let mut next = chunk.clone();
                    next.push_str(piece);
                    if measure_line_width(font, font_px, &next, emoji_style) > max_width
                        && !chunk.is_empty()
                    {
                        lines.push(std::mem::take(&mut chunk));
                        chunk.push_str(piece);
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
            if measure_line_width(font, font_px, &candidate, emoji_style) <= max_width
                || current.is_empty()
            {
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

fn measure_line_width(
    font: &FontVec,
    font_px: f32,
    line: &str,
    emoji_style: EmojiStyle,
) -> f32 {
    let scale = PxScale::from(font_px);
    let primary_scaled = font.as_scaled(scale);
    let mut width = 0.0f32;
    let mut prev: Option<(*const FontVec, GlyphId)> = None;
    let emoji_adv = emoji_advance_px(font_px);
    for (tok, _, _) in tokenize_line(line, emoji_style) {
        match tok {
            LineToken::ColorEmoji(_) => {
                width += emoji_adv;
                prev = None;
            }
            LineToken::Char(ch) => {
                let (use_font, gid) =
                    resolve_glyph_for_char_with_emoji_style(font, ch, emoji_style);
                let font_ptr = use_font as *const FontVec;
                let scaled = if std::ptr::eq(use_font, font) {
                    primary_scaled
                } else {
                    use_font.as_scaled(scale)
                };
                if let Some((prev_ptr, p)) = prev {
                    if prev_ptr == font_ptr {
                        width += scaled.kern(p, gid);
                    }
                }
                width += scaled.h_advance(gid);
                prev = Some((font_ptr, gid));
            }
        }
    }
    width
}

fn wrap_text(
    font: &FontVec,
    font_px: f32,
    text: &str,
    max_width: f32,
    emoji_style: EmojiStyle,
) -> (Vec<String>, f32) {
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
            let cand_w = measure_line_width(font, font_px, &candidate, emoji_style);
            if cand_w <= max_width || current.is_empty() {
                current = candidate;
            } else {
                let cur_w = measure_line_width(font, font_px, &current, emoji_style);
                widest = widest.max(cur_w);
                lines.push(current);
                current = word.to_string();
            }
        }
        if !current.is_empty() {
            let cur_w = measure_line_width(font, font_px, &current, emoji_style);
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
    emoji_style: EmojiStyle,
) -> (f32, Vec<String>) {
    let mut px = desired_px;
    for _ in 0..8 {
        let (lines, widest) = wrap_text(font, px, text, max_width, emoji_style);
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

    let (lines, _) = wrap_text(font, px, text, max_width, emoji_style);
    (px, lines)
}

/// Premultiplied-alpha high-quality resampler for stamping a 128x128 Noto 3D Emoji onto
/// `color_layer` (straight RGBA) with optional italic shear and zero dark-halo edge artifacts.
#[allow(clippy::too_many_arguments)]
fn stamp_color_emoji_premul(
    src: &RgbaImage,
    dst_x0: f32,
    dst_y0: f32,
    dst_size: f32,
    baseline_y: f32,
    italic_shear: f32,
    width: usize,
    height: usize,
    color_layer: &mut [u8],
) {
    let sw = src.width() as f32;
    let sh = src.height() as f32;
    if sw < 1.0 || sh < 1.0 || dst_size < 1.0 {
        return;
    }
    let src_raw = src.as_raw();
    let sw_u = src.width() as usize;
    let sh_u = src.height() as usize;

    let pad_shear = if italic_shear > 0.0 {
        (dst_size * italic_shear).ceil() as i32 + 2
    } else {
        1
    };
    let min_x = (dst_x0.floor() as i32 - pad_shear).max(0);
    let max_x = ((dst_x0 + dst_size).ceil() as i32 + pad_shear).min(width as i32);
    let min_y = (dst_y0.floor() as i32).max(0);
    let max_y = ((dst_y0 + dst_size).ceil() as i32).min(height as i32);
    if min_x >= max_x || min_y >= max_y {
        return;
    }

    // Supersample factor when downscaling steeply (e.g. 128px -> 24px) for ultra-crisp 3D shading
    let scale_ratio = sw / dst_size;
    let taps: usize = if scale_ratio > 2.5 {
        3
    } else if scale_ratio > 1.35 {
        2
    } else {
        1
    };
    let inv_taps = 1.0 / (taps * taps) as f32;

    let sample_premul = |u: f32, v: f32| -> [f32; 4] {
        let fx = u.clamp(0.0, sw - 1.001);
        let fy = v.clamp(0.0, sh - 1.001);
        let x0 = fx.floor() as usize;
        let y0 = fy.floor() as usize;
        let x1 = (x0 + 1).min(sw_u - 1);
        let y1 = (y0 + 1).min(sh_u - 1);
        let tx = fx - x0 as f32;
        let ty = fy - y0 as f32;
        let w00 = (1.0 - tx) * (1.0 - ty);
        let w10 = tx * (1.0 - ty);
        let w01 = (1.0 - tx) * ty;
        let w11 = tx * ty;

        let mut acc = [0.0f32; 4];
        for (px, py, w) in [(x0, y0, w00), (x1, y0, w10), (x0, y1, w01), (x1, y1, w11)] {
            let o = (py * sw_u + px) * 4;
            let a = src_raw[o + 3] as f32 / 255.0;
            let wa = w * a;
            acc[0] += src_raw[o] as f32 * wa;
            acc[1] += src_raw[o + 1] as f32 * wa;
            acc[2] += src_raw[o + 2] as f32 * wa;
            acc[3] += wa;
        }
        acc
    };

    for py in min_y..max_y {
        let py_f = py as f32 + 0.5;
        let shear_dx = if italic_shear > 0.0 {
            (baseline_y - py_f) * italic_shear
        } else {
            0.0
        };
        let row_off = (py as usize) * width * 4;
        for px in min_x..max_x {
            let px_f = px as f32 + 0.5 - shear_dx;
            let nx = (px_f - dst_x0) / dst_size;
            let ny = (py_f - dst_y0) / dst_size;
            if nx < 0.0 || nx >= 1.0 || ny < 0.0 || ny >= 1.0 {
                continue;
            }
            let mut sum = [0.0f32; 4];
            if taps == 1 {
                sum = sample_premul(nx * sw - 0.5, ny * sh - 0.5);
            } else {
                let step = 1.0 / (taps as f32 * dst_size);
                let base_nx = (px as f32 - shear_dx - dst_x0) / dst_size;
                let base_ny = (py as f32 - dst_y0) / dst_size;
                for sy in 0..taps {
                    let v = ((base_ny + (sy as f32 + 0.5) * step) * sh - 0.5).clamp(0.0, sh - 1.0);
                    for sx in 0..taps {
                        let u =
                            ((base_nx + (sx as f32 + 0.5) * step) * sw - 0.5).clamp(0.0, sw - 1.0);
                        let s = sample_premul(u, v);
                        sum[0] += s[0];
                        sum[1] += s[1];
                        sum[2] += s[2];
                        sum[3] += s[3];
                    }
                }
                sum[0] *= inv_taps;
                sum[1] *= inv_taps;
                sum[2] *= inv_taps;
                sum[3] *= inv_taps;
            }

            let sa = sum[3];
            if sa <= 0.002 {
                continue;
            }
            let off = row_off + (px as usize) * 4;
            let da = color_layer[off + 3] as f32 / 255.0;
            let out_a = sa + da * (1.0 - sa);
            if out_a > 0.001 {
                let inv_a = 1.0 / out_a;
                let pr = sum[0] + color_layer[off] as f32 * da * (1.0 - sa);
                let pg = sum[1] + color_layer[off + 1] as f32 * da * (1.0 - sa);
                let pb = sum[2] + color_layer[off + 2] as f32 * da * (1.0 - sa);
                color_layer[off] = (pr * inv_a).round().clamp(0.0, 255.0) as u8;
                color_layer[off + 1] = (pg * inv_a).round().clamp(0.0, 255.0) as u8;
                color_layer[off + 2] = (pb * inv_a).round().clamp(0.0, 255.0) as u8;
                color_layer[off + 3] = (out_a * 255.0).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn rasterize_line_into_layers(
    font: &FontVec,
    font_px: f32,
    line: &str,
    start_x: f32,
    baseline_y: f32,
    width: usize,
    height: usize,
    mask: &mut [u8],
    color_layer: &mut Option<Vec<u8>>,
    style: TextStyleFlags,
    emoji_style: EmojiStyle,
) {
    let scale = PxScale::from(font_px);
    let primary_scaled = font.as_scaled(scale);
    let ascent = primary_scaled.ascent();
    let mut caret_x = start_x;
    let mut prev: Option<(*const FontVec, GlyphId)> = None;

    let bold_radius: i32 = if style.bold {
        (font_px * 0.042).round().clamp(1.0, 4.0) as i32
    } else {
        0
    };
    let italic_shear: f32 = if style.italic { 0.22 } else { 0.0 };

    let mut stamp = |px: i32, py: i32, a: u8| {
        if bold_radius == 0 {
            if px >= 0 && py >= 0 && (px as usize) < width && (py as usize) < height {
                let idx = (py as usize) * width + (px as usize);
                if a > mask[idx] {
                    mask[idx] = a;
                }
            }
        } else {
            for dy in -bold_radius..=bold_radius {
                for dx in -bold_radius..=bold_radius {
                    if dx * dx + dy * dy <= bold_radius * bold_radius + 1 {
                        let nx = px + dx;
                        let ny = py + dy;
                        if nx >= 0 && ny >= 0 && (nx as usize) < width && (ny as usize) < height {
                            let idx = (ny as usize) * width + (nx as usize);
                            if a > mask[idx] {
                                mask[idx] = a;
                            }
                        }
                    }
                }
            }
        }
    };

    let emoji_px = emoji_display_px(font_px);
    let emoji_adv = emoji_advance_px(font_px);

    for (tok, _, _) in tokenize_line(line, emoji_style) {
        match tok {
            LineToken::ColorEmoji(glyph_idx) => {
                if let Some(emoji_img) =
                    color_emoji_atlas(emoji_style).and_then(|a| a.decode_glyph(glyph_idx))
                {
                    let layer = color_layer.get_or_insert_with(|| vec![0u8; width * height * 4]);
                    let dst_x0 = caret_x + (emoji_adv - emoji_px) * 0.5;
                    let dst_y0 = baseline_y - ascent * 0.42 - emoji_px * 0.5;
                    stamp_color_emoji_premul(
                        &emoji_img,
                        dst_x0,
                        dst_y0,
                        emoji_px,
                        baseline_y,
                        italic_shear,
                        width,
                        height,
                        layer,
                    );
                }
                caret_x += emoji_adv;
                prev = None;
            }
            LineToken::Char(ch) => {
                let (use_font, gid) =
                    resolve_glyph_for_char_with_emoji_style(font, ch, emoji_style);
                let font_ptr = use_font as *const FontVec;
                let scaled = if std::ptr::eq(use_font, font) {
                    primary_scaled
                } else {
                    use_font.as_scaled(scale)
                };
                if let Some((prev_ptr, p)) = prev {
                    if prev_ptr == font_ptr {
                        caret_x += scaled.kern(p, gid);
                    }
                }
                let glyph = gid.with_scale_and_position(scale, point(caret_x, baseline_y));
                if let Some(outlined) = use_font.outline_glyph(glyph) {
                    let bounds = outlined.px_bounds();
                    let min_x = bounds.min.x.floor() as i32;
                    let min_y = bounds.min.y.floor() as i32;
                    outlined.draw(|gx, gy, cov| {
                        let a = (cov.clamp(0.0, 1.0) * 255.0).round() as u8;
                        if a == 0 {
                            return;
                        }
                        let py = min_y + gy as i32;
                        let shear_dx = if italic_shear > 0.0 {
                            ((baseline_y - py as f32) * italic_shear).round() as i32
                        } else {
                            0
                        };
                        let px = min_x + gx as i32 + shear_dx;
                        stamp(px, py, a);
                    });
                }
                caret_x += scaled.h_advance(gid);
                prev = Some((font_ptr, gid));
            }
        }
    }

    // Crisp horizontal rules for Underline and Strikethrough (automatically wrapped by outline!)
    let end_x = caret_x;
    if end_x > start_x + 1.0 {
        let bar_h = (font_px * if style.bold { 0.085 } else { 0.062 })
            .round()
            .max(2.0) as i32;
        let x0 = start_x.floor().max(0.0) as usize;
        let x1 = (end_x.ceil() as usize).min(width);
        let mut draw_bar = |y_center: f32| {
            let y0 = (y_center - bar_h as f32 * 0.5).round() as i32;
            let y1 = y0 + bar_h;
            for py in y0.max(0)..y1.min(height as i32) {
                let row = (py as usize) * width;
                for px in x0..x1 {
                    mask[row + px] = 255;
                }
            }
        };
        if style.underline {
            draw_bar(baseline_y + (font_px * 0.13).max(2.0));
        }
        if style.strikethrough {
            draw_bar(baseline_y - ascent * 0.36);
        }
    }
}

fn build_outline_alpha(
    fill_alpha: &[u8],
    color_layer: Option<&[u8]>,
    width: usize,
    height: usize,
    stroke_px: i32,
) -> Option<Vec<u8>> {
    if stroke_px <= 0 {
        return None;
    }
    if let Some(cl) = color_layer {
        let mut combined = Vec::with_capacity(fill_alpha.len());
        for (i, &fa) in fill_alpha.iter().enumerate() {
            combined.push(fa.max(cl[i * 4 + 3]));
        }
        Some(dilate_alpha_disk(&combined, width, height, stroke_px))
    } else {
        Some(dilate_alpha_disk(fill_alpha, width, height, stroke_px))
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
    color_layer: Option<&[u8]>,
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
        let off = i * 4;
        let (cr, cg, cb, ca) = if let Some(cl) = color_layer {
            (
                cl[off] as f32,
                cl[off + 1] as f32,
                cl[off + 2] as f32,
                cl[off + 3] as f32 / 255.0,
            )
        } else {
            (0.0, 0.0, 0.0, 0.0)
        };
        if fa <= 0.0 && oa <= 0.0 && ca <= 0.0 {
            continue;
        }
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
            if ca > 0.0 {
                r = cr * ca + r * (1.0 - ca);
                g = cg * ca + g * (1.0 - ca);
                b = cb * ca + b * (1.0 - ca);
            }
            raw[off] = r.round().clamp(0.0, 255.0) as u8;
            raw[off + 1] = g.round().clamp(0.0, 255.0) as u8;
            raw[off + 2] = b.round().clamp(0.0, 255.0) as u8;
            raw[off + 3] = 255;
        } else {
            // Porter-Duff source-over: color emoji over text over outline onto transparent canvas
            let mut pr = outline_rgb[0] as f32 * oa;
            let mut pg = outline_rgb[1] as f32 * oa;
            let mut pb = outline_rgb[2] as f32 * oa;
            let mut out_a = oa;

            if fa > 0.0 {
                pr = text_rgb[0] as f32 * fa + pr * (1.0 - fa);
                pg = text_rgb[1] as f32 * fa + pg * (1.0 - fa);
                pb = text_rgb[2] as f32 * fa + pb * (1.0 - fa);
                out_a = fa + out_a * (1.0 - fa);
            }
            if ca > 0.0 {
                pr = cr * ca + pr * (1.0 - ca);
                pg = cg * ca + pg * (1.0 - ca);
                pb = cb * ca + pb * (1.0 - ca);
                out_a = ca + out_a * (1.0 - ca);
            }

            if out_a > 0.001 {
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
        cfg.top_bottom_outline.enabled = false;
        let no_outline = render_caption_image(&cfg, &font, 640, 360).expect("no outline");
        cfg.top_bottom_outline.enabled = true;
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
            opacity: 1.0,
            text_color: [255, 220, 40],
            outline: TextOutlineSettings::on_default(),
            enabled: true,
            wrap: true,
            style: TextStyleFlags::default(),
            timed: false,
            start_secs: None,
            end_secs: None,
            keyframes: Vec::new(),
            applied_transforms: Vec::new(),
            visual_fx: TextVisualFx::default(),
            fade_in_secs: 0.0,
            fade_out_secs: 0.0,
            item_effects: Vec::new(),
            block_style: TextBlockStyle::default(),
            background: TextBackgroundSettings::default(),
            animation: TextAnimationKind::None,
            anim_duration_secs: 0.55,
        });
        let multi = render_caption_image(&free_cfg, &free_font, 640, 360).expect("multi floating");
        assert_eq!(multi.floating_boxes.len(), 2);
        assert_eq!(multi.floating_boxes[0].item_id, 0);
        assert_eq!(multi.floating_boxes[1].item_id, 1);
    }

    #[test]
    fn renders_emoji_fallback_formatting_styles_and_simultaneous_multi_type_timed_texts() {
        let mut catalog = FontCatalog::discover();
        let font = catalog.resolve_font(&FontChoice::Builtin(BuiltinFont::ModernBold));

        // 1) Emoji fallback renders non-empty pixels instead of failing or returning blank
        let mut emoji_cfg = CaptionConfig::default();
        emoji_cfg.switch_mode(CaptionMode::OnContent);
        emoji_cfg.top_text = "🔥😂❤️".to_string();
        let emoji_img = render_caption_image(&emoji_cfg, &font, 480, 240).expect("emoji render");
        let opaque_px = emoji_img
            .image
            .pixels()
            .filter(|p| p[3] > 180)
            .count();
        assert!(opaque_px > 200, "emoji glyphs should render visible pixels via fallback font");

        // 2) Bold / Italic / Underline / Strikethrough alter rendered pixels cleanly
        let mut plain_cfg = CaptionConfig::default();
        plain_cfg.switch_mode(CaptionMode::OnContent);
        plain_cfg.top_text = "HELLO".to_string();
        plain_cfg.top_bottom_outline.enabled = false;
        let plain_img = render_caption_image(&plain_cfg, &font, 480, 240).expect("plain");
        let mut styled_cfg = plain_cfg.clone();
        styled_cfg.style = TextStyleFlags {
            bold: true,
            italic: true,
            underline: true,
            strikethrough: true,
        };
        let styled_img = render_caption_image(&styled_cfg, &font, 480, 240).expect("styled");
        assert_ne!(plain_img.image.as_raw(), styled_img.image.as_raw());

        // 3) Simultaneous Above Banner + Top/Bottom + Timed Free Floating texts
        let mut combo = CaptionConfig::default();
        combo.mode = CaptionMode::OnContent;
        combo.above_enabled = true;
        combo.top_bottom_enabled = true;
        combo.free_enabled = true;
        combo.caption_text = "BANNER".to_string();
        combo.top_text = "TOP LINE".to_string();
        combo.free_text = "POPUP".to_string();
        combo.free_primary_timed = true;
        combo.free_primary_start_secs = Some(2.0);
        combo.free_primary_end_secs = Some(4.0);

        let layers = render_caption_layers(&combo, &font, 480, 270).expect("combo layers");
        assert!(layers.banner.is_some());
        assert_eq!(layers.on_video_layers.len(), 2); // 1 untimed Top/Bottom + 1 timed Free Floating

        let prev_early =
            render_caption_preview_at(&combo, &font, 480, 270, Some(0.5), 5.0).expect("early");
        assert!(prev_early.banner.is_some());
        assert!(prev_early.floating_boxes.is_empty(), "timed popup hidden at 0.5s");
        let prev_mid =
            render_caption_preview_at(&combo, &font, 480, 270, Some(3.0), 5.0).expect("mid");
        assert_eq!(prev_mid.floating_boxes.len(), 1, "timed popup visible at 3.0s");
    }

    #[test]
    fn renders_noto_3d_color_vs_monochrome_emojis_and_individual_per_type_colors() {
        let mut catalog = FontCatalog::discover();
        let font = catalog.resolve_font(&FontChoice::Builtin(BuiltinFont::ModernBold));

        // 1) Color 3D emoji renders saturated multi-color pixels across ZWJ, flags, skin tones, keycaps
        let mut color_cfg = CaptionConfig::default();
        color_cfg.switch_mode(CaptionMode::OnContent);
        color_cfg.top_bottom_outline.enabled = false;
        color_cfg.top_bottom_text_color = [255, 255, 255];
        color_cfg.emoji_style = EmojiStyle::Color3D;
        color_cfg.top_text = "🔥 ❤️‍🔥 🇺🇸 👍🏽 1️⃣".to_string();

        let color_img = render_caption_image(&color_cfg, &font, 640, 240).expect("3d color emoji");
        let colorful_px = color_img
            .image
            .pixels()
            .filter(|p| {
                if p[3] < 180 {
                    return false;
                }
                let max_c = p[0].max(p[1]).max(p[2]);
                let min_c = p[0].min(p[1]).min(p[2]);
                max_c.saturating_sub(min_c) > 45
            })
            .count();
        assert!(
            colorful_px > 500,
            "3D Color Noto emojis should produce rich colorful pixels (got {colorful_px})"
        );

        // 2) Monochrome emoji mode tints emojis strictly to text color (no high-saturation color)
        let mut mono_cfg = color_cfg.clone();
        mono_cfg.emoji_style = EmojiStyle::Monochrome;
        mono_cfg.top_text = "🔥😂❤️".to_string();
        let mono_img = render_caption_image(&mono_cfg, &font, 640, 240).expect("mono emoji");
        let mono_opaque = mono_img.image.pixels().filter(|p| p[3] > 180).count();
        let mono_colorful = mono_img
            .image
            .pixels()
            .filter(|p| {
                p[3] > 180 && p[0].max(p[1]).max(p[2]).saturating_sub(p[0].min(p[1]).min(p[2])) > 20
            })
            .count();
        assert!(mono_opaque > 200, "monochrome emojis should still render visibly");
        assert_eq!(
            mono_colorful, 0,
            "monochrome emojis with white text color must remain grayscale"
        );

        // 3) Individual per-type text colors: Above=Blue, Top/Bottom=Green, Free Floating=Red
        let mut multi = CaptionConfig::default();
        multi.mode = CaptionMode::OnContent;
        multi.above_enabled = true;
        multi.top_bottom_enabled = true;
        multi.free_enabled = true;
        multi.above_outline.enabled = false;
        multi.top_bottom_outline.enabled = false;
        multi.free_primary_outline.enabled = false;
        multi.caption_text = "BLUE BANNER".to_string();
        multi.above_text_color = [20, 60, 240];
        multi.banner_bg_color = [255, 255, 255];
        multi.top_text = "GREEN TOP".to_string();
        multi.top_bottom_text_color = [20, 220, 40];
        multi.free_text = "RED FLOAT".to_string();
        multi.free_text_color = [240, 30, 30];
        multi.pos_x = 0.5;
        multi.pos_y = 0.65;

        let prev = render_caption_preview_at(&multi, &font, 480, 270, None, 0.0).expect("multi");
        let banner = prev.banner.expect("banner");
        let on_vid = prev.on_video.expect("on_video");

        let blue_px = banner
            .pixels()
            .filter(|p| p[2] > 180 && p[0] < 90 && p[1] < 120)
            .count();
        let green_px = on_vid
            .pixels()
            .filter(|p| p[3] > 180 && p[1] > 180 && p[0] < 80 && p[2] < 90)
            .count();
        let red_px = on_vid
            .pixels()
            .filter(|p| p[3] > 180 && p[0] > 180 && p[1] < 80 && p[2] < 80)
            .count();
        assert!(blue_px > 100, "Above Video banner should use above_text_color (blue={blue_px})");
        assert!(green_px > 100, "Top/Bottom should use top_bottom_text_color (green={green_px})");
        assert!(red_px > 100, "Free Floating should use free_text_color (red={red_px})");
    }

    #[test]
    fn animates_on_timeline_text_transforms_in_preview_and_apng_export() {
        let mut catalog = FontCatalog::discover();
        let font = catalog.resolve_font(&FontChoice::Builtin(BuiltinFont::ModernBold));

        let mut cfg = CaptionConfig::default();
        cfg.mode = CaptionMode::OnContent;
        cfg.free_enabled = true;
        cfg.free_text = "SPIN".to_string();
        cfg.free_primary_timed = true;
        cfg.free_primary_start_secs = Some(0.0);
        cfg.free_primary_end_secs = Some(2.0);
        cfg.apply_free_primary_timed_transform(
            OverlayTransformKind::Move,
            0.0,
            2.0,
            0.2,
            0.5,
            0.8,
            0.5,
            0.0,
            2.0,
        );
        cfg.apply_free_primary_timed_transform(
            OverlayTransformKind::Rotate,
            0.0,
            2.0,
            0.0,
            0.0,
            180.0,
            0.0,
            0.0,
            2.0,
        );
        assert!(cfg.has_free_primary_motion());

        let prev_start =
            render_caption_preview_at(&cfg, &font, 480, 270, Some(0.0), 2.0).expect("start");
        let prev_mid =
            render_caption_preview_at(&cfg, &font, 480, 270, Some(1.0), 2.0).expect("mid");
        let prev_end =
            render_caption_preview_at(&cfg, &font, 480, 270, Some(2.0), 2.0).expect("end");
        assert!((prev_start.floating_boxes[0].cx_norm - 0.2).abs() < 0.03);
        assert!((prev_mid.floating_boxes[0].cx_norm - 0.5).abs() < 0.03);
        assert!((prev_mid.floating_boxes[0].rotation_deg - 90.0).abs() < 1.0);
        assert!((prev_end.floating_boxes[0].cx_norm - 0.8).abs() < 0.03);
        assert!((prev_end.floating_boxes[0].rotation_deg - 180.0).abs() < 1.0);

        // Export pipeline emits AnimatedCaptionLayer and renders valid lossless APNG
        let layers = render_caption_layers(&cfg, &font, 320, 180).expect("layers");
        assert_eq!(layers.animated_text_layers.len(), 1);
        let dir = tempfile::tempdir().expect("tempdir");
        let apng_path = dir.path().join("anim_text.apng");
        let (_, _, fps) = render_animated_caption_layer_apng(
            &layers.animated_text_layers[0],
            320,
            180,
            0.0,
            2.0,
            1.0,
            &apng_path,
        )
        .expect("render anim text apng");
        assert!(fps >= 4.0);
        assert!(fs::metadata(&apng_path).expect("meta").len() > 200);
    }

    #[test]
    fn per_text_block_outlines_and_freeform_text_visual_fx_and_transforms() {
        let mut catalog = FontCatalog::discover();
        let font = catalog.resolve_font(&FontChoice::Builtin(BuiltinFont::ModernBold));

        // 1) Independent per-text outlines:
        //    Above = OFF, Top/Bottom = Red outline, Free #1 = Green outline, Free #2 = OFF
        let mut cfg = CaptionConfig::default();
        cfg.mode = CaptionMode::OnContent;
        cfg.above_enabled = true;
        cfg.top_bottom_enabled = true;
        cfg.free_enabled = true;

        cfg.caption_text = "BANNER".to_string();
        cfg.above_text_color = [20, 20, 20];
        cfg.banner_bg_color = [255, 255, 255];
        cfg.above_outline = TextOutlineSettings::off();

        cfg.top_text = "TOP".to_string();
        cfg.top_bottom_text_color = [255, 255, 255];
        cfg.top_bottom_outline = TextOutlineSettings {
            enabled: true,
            thickness: 1.5,
            color: [240, 20, 20],
            outline_emojis: true,
        };

        cfg.free_text = "FREE ONE".to_string();
        cfg.free_text_color = [255, 255, 255];
        cfg.pos_x = 0.5;
        cfg.pos_y = 0.52;
        cfg.free_primary_outline = TextOutlineSettings {
            enabled: true,
            thickness: 1.5,
            color: [20, 230, 30],
            outline_emojis: true,
        };

        cfg.extra_free_texts.push(FloatingTextItem {
            id: 1,
            text: "FREE TWO".to_string(),
            pos_x: 0.5,
            pos_y: 0.80,
            size_scale: 1.0,
            rotation_deg: 0.0,
            opacity: 1.0,
            text_color: [255, 255, 255],
            outline: TextOutlineSettings::off(),
            enabled: true,
            wrap: true,
            style: TextStyleFlags::default(),
            timed: false,
            start_secs: None,
            end_secs: None,
            keyframes: Vec::new(),
            applied_transforms: Vec::new(),
            visual_fx: TextVisualFx::default(),
            fade_in_secs: 0.0,
            fade_out_secs: 0.0,
            item_effects: Vec::new(),
            block_style: TextBlockStyle::default(),
            background: TextBackgroundSettings::default(),
            animation: TextAnimationKind::None,
            anim_duration_secs: 0.55,
        });

        let prev = render_caption_preview_at(&cfg, &font, 480, 270, Some(0.0), 3.0).expect("prev");
        let banner = prev.banner.expect("banner");
        let on_vid = prev.on_video.expect("on_vid");

        // Banner has NO red or green outline pixels
        let banner_red = banner.pixels().filter(|p| p[0] > 180 && p[1] < 80 && p[2] < 80).count();
        assert_eq!(banner_red, 0, "Above banner outline is OFF");

        // Top/Bottom has red outline pixels, Free #1 has green outline pixels, Free #2 has neither
        let red_outline = on_vid
            .pixels()
            .filter(|p| p[3] > 180 && p[0] > 180 && p[1] < 80 && p[2] < 80)
            .count();
        let green_outline = on_vid
            .pixels()
            .filter(|p| p[3] > 180 && p[1] > 180 && p[0] < 80 && p[2] < 80)
            .count();
        assert!(red_outline > 80, "Top/Bottom should render red outline ({red_outline})");
        assert!(green_outline > 80, "Free #1 should render green outline ({green_outline})");

        // Turning Free #2 outline ON with blue should introduce blue pixels only after enabling it
        let blue_before = on_vid
            .pixels()
            .filter(|p| p[3] > 180 && p[2] > 180 && p[0] < 80 && p[1] < 80)
            .count();
        assert_eq!(blue_before, 0, "Free #2 outline starts OFF");
        cfg.extra_free_texts[0].outline = TextOutlineSettings {
            enabled: true,
            thickness: 1.5,
            color: [20, 30, 240],
            outline_emojis: true,
        };
        let prev2 = render_caption_preview_at(&cfg, &font, 480, 270, Some(0.0), 3.0).expect("prev2");
        let blue_after = prev2
            .on_video
            .expect("on_vid2")
            .pixels()
            .filter(|p| p[3] > 180 && p[2] > 180 && p[0] < 80 && p[1] < 80)
            .count();
        assert!(blue_after > 80, "Free #2 independent blue outline should render ({blue_after})");

        // 2) Freeform text Visual FX (Invert, RGB Split, Blur, Shake) + Tracked Timed Transforms
        //    work even when free_primary_timed == false!
        let mut fx_cfg = CaptionConfig::default();
        fx_cfg.mode = CaptionMode::OnContent;
        fx_cfg.free_enabled = true;
        fx_cfg.free_text = "NEON".to_string();
        fx_cfg.free_text_color = [255, 255, 255];
        fx_cfg.free_primary_outline = TextOutlineSettings::off();
        fx_cfg.free_primary_timed = false;

        let plain =
            render_caption_preview_at(&fx_cfg, &font, 320, 180, Some(0.5), 2.0).expect("plain");

        // Invert flips white text into dark pixels
        fx_cfg.free_primary_fx.invert = true;
        let inverted =
            render_caption_preview_at(&fx_cfg, &font, 320, 180, Some(0.5), 2.0).expect("inverted");
        assert_ne!(
            plain.on_video.as_ref().unwrap().as_raw(),
            inverted.on_video.as_ref().unwrap().as_raw()
        );
        let dark_px = inverted
            .on_video
            .as_ref()
            .unwrap()
            .pixels()
            .filter(|p| p[3] > 200 && p[0] < 40 && p[1] < 40 && p[2] < 40)
            .count();
        assert!(dark_px > 50, "Invert FX on white text should produce dark pixels ({dark_px})");

        // RGB Split + Blur on white text produces chromatic fringes & expanded soft alpha
        fx_cfg.free_primary_fx.invert = false;
        fx_cfg.free_primary_fx.rgb_split = 6.0;
        fx_cfg.free_primary_fx.blur = 2.5;
        let split_blur = render_caption_preview_at(&fx_cfg, &font, 320, 180, Some(0.5), 2.0)
            .expect("split_blur");
        let chroma_px = split_blur
            .on_video
            .as_ref()
            .unwrap()
            .pixels()
            .filter(|p| {
                p[3] > 20 && p[0].max(p[1]).max(p[2]).saturating_sub(p[0].min(p[1]).min(p[2])) > 40
            })
            .count();
        assert!(chroma_px > 40, "RGB Split + Blur should produce colorful fringes ({chroma_px})");

        // Tracked Transform + Shake on untimed freeform text animates in preview AND emits APNG layer
        fx_cfg.free_primary_fx.shake = 1.0;
        fx_cfg.free_primary_applied_transforms.push(OverlayTransformEffect {
            id: 1,
            kind: OverlayTransformKind::Rotate,
            enabled: true,
            from_secs: 0.0,
            to_secs: 2.0,
            start_a: 0.0,
            start_b: 0.0,
            end_a: 90.0,
            end_b: 0.0,
        });
        assert!(fx_cfg.has_free_primary_motion());
        let p_mid =
            render_caption_preview_at(&fx_cfg, &font, 320, 180, Some(1.0), 2.0).expect("p_mid");
        assert!((p_mid.floating_boxes[0].rotation_deg - 45.0).abs() < 1.0);

        let layers = render_caption_layers(&fx_cfg, &font, 320, 180).expect("fx layers");
        assert_eq!(layers.animated_text_layers.len(), 1);
        assert!(layers.animated_text_layers[0].start_secs.is_none());
        let dir = tempfile::tempdir().expect("tempdir");
        let apng_path = dir.path().join("freeform_fx.apng");
        render_animated_caption_layer_apng(
            &layers.animated_text_layers[0],
            320,
            180,
            0.0,
            2.0,
            1.0,
            &apng_path,
        )
        .expect("render freeform fx apng");
        assert!(fs::metadata(&apng_path).expect("meta").len() > 200);
    }

    #[test]
    fn freeform_wrap_toggle_mixed_case_default_and_latin_fallback_work() {
        let mut catalog = FontCatalog::discover();
        let font = catalog.resolve_font(&FontChoice::Builtin(BuiltinFont::ModernBold));

        // 1) Switching to OnContent (Top/Bottom) keeps mixed case (uppercase == false) by default
        let mut cfg = CaptionConfig::default();
        cfg.switch_mode(CaptionMode::OnContent);
        assert!(!cfg.uppercase, "Top/Bottom text should not force CAPS LOCK by default");

        // 2) Freeform text wrap ON produces taller multi-line box than wrap OFF
        cfg.free_enabled = true;
        cfg.free_text = "This is a long freeform caption sentence that should wrap nicely across multiple lines when wrapping is enabled".to_string();
        cfg.size_scale = 1.0;

        cfg.free_wrap = true;
        let wrapped = render_caption_preview_at(&cfg, &font, 480, 270, None, 0.0).expect("wrapped");
        cfg.free_wrap = false;
        let unwrapped =
            render_caption_preview_at(&cfg, &font, 480, 270, None, 0.0).expect("unwrapped");
        assert!(
            wrapped.floating_boxes[0].h_norm > unwrapped.floating_boxes[0].h_norm * 1.4,
            "wrapped freeform text should be taller than unwrapped ({} vs {})",
            wrapped.floating_boxes[0].h_norm,
            unwrapped.floating_boxes[0].h_norm
        );
        assert!(
            unwrapped.floating_boxes[0].w_norm > wrapped.floating_boxes[0].w_norm,
            "unwrapped freeform text should be wider than wrapped"
        );

        // 3) Even if a symbol-only font without Latin letters is passed, resolve_glyph_for_char
        //    falls back across all embedded multilingual fonts instead of rendering .notdef squares!
        let sym_only =
            FontVec::try_from_vec(crate::theme::FONT_NOTO_SYMBOLS2.to_vec()).expect("sym font");
        assert_eq!(sym_only.glyph_id('A'), GlyphId(0));
        let world_sample = [
            'A', 'é', 'Ω', 'Ж', 'ệ', 'こ', 'カ', '世', '繁', '안', '한', 'م', 'ש', 'न', 'ব', 'ส',
            'த', 'త', 'ಕ', 'ગ', 'ਪ', 'ଓ', 'മ', 'ස', 'ក', 'ສ', 'မ', 'ა', 'Ա', 'ሰ', '∑', '∞', '←',
            '🔥',
        ];
        for ch in world_sample {
            let (resolved_font, gid) = resolve_glyph_for_char(&sym_only, ch);
            assert_ne!(
                gid,
                GlyphId(0),
                "multilingual fallback must supply a real glyph for {:?} (U+{:04X})",
                ch,
                ch as u32
            );
            assert!(
                resolved_font.outline_glyph(gid.with_scale(24.0)).is_some(),
                "multilingual fallback glyph for {:?} (U+{:04X}) must have a vector outline",
                ch,
                ch as u32
            );
        }
    }

    #[test]
    fn resizing_freeform_text_never_changes_caption_size() {
        let mut catalog = FontCatalog::discover();
        let font = catalog.resolve_font(&FontChoice::Builtin(BuiltinFont::ModernBold));

        let mut cfg = CaptionConfig::default();
        cfg.switch_mode(CaptionMode::AboveContent);
        cfg.above_enabled = true;
        cfg.caption_text = "Top Banner Caption".to_string();
        cfg.top_bottom_enabled = true;
        cfg.top_text = "Top Meme Line".to_string();
        cfg.free_enabled = true;
        cfg.free_text = "Floating Label".to_string();
        cfg.size_scale = 1.0;
        cfg.free_size_scale = 1.0;

        let base = render_caption_preview_at(&cfg, &font, 480, 270, None, 0.0).expect("base");
        let base_banner = base.banner.as_ref().expect("banner").clone();
        let base_free_area = base.floating_boxes[0].w_norm * base.floating_boxes[0].h_norm;

        // Increase primary freeform text size 2.5x — banner pixels must remain byte-for-byte identical,
        // while freeform text box grows substantially!
        cfg.free_size_scale = 2.5;
        let grown = render_caption_preview_at(&cfg, &font, 480, 270, None, 0.0).expect("grown");
        let grown_banner = grown.banner.as_ref().expect("banner");
        assert_eq!(
            base_banner.dimensions(),
            grown_banner.dimensions(),
            "Banner caption dimensions must not change when resizing freeform text"
        );
        assert_eq!(
            base_banner.as_raw(),
            grown_banner.as_raw(),
            "Banner caption pixels must stay identical when resizing freeform text"
        );
        let grown_free_area = grown.floating_boxes[0].w_norm * grown.floating_boxes[0].h_norm;
        assert!(
            grown_free_area > base_free_area * 3.0,
            "Freeform text area should grow independently ({} -> {})",
            base_free_area,
            grown_free_area
        );

        // And changing Caption Size (size_scale) must not resize freeform text!
        let free_w_before_cap = grown.floating_boxes[0].w_norm;
        let free_h_before_cap = grown.floating_boxes[0].h_norm;
        cfg.size_scale = 2.0;
        let cap_grown =
            render_caption_preview_at(&cfg, &font, 480, 270, None, 0.0).expect("cap_grown");
        assert!(
            (cap_grown.floating_boxes[0].w_norm - free_w_before_cap).abs() < 1e-4
                && (cap_grown.floating_boxes[0].h_norm - free_h_before_cap).abs() < 1e-4,
            "Changing caption size_scale must not resize freeform text"
        );

        // Setting start/end timestamps on freeform text immediately exposes it on the timeline
        let mut timed_cfg = CaptionConfig::default();
        timed_cfg.switch_mode(CaptionMode::OnContent);
        timed_cfg.free_enabled = true;
        timed_cfg.free_text = "Timed Freeform".to_string();
        assert!(!timed_cfg.has_any_timed_text());
        timed_cfg.free_primary_start_secs = Some(1.0);
        timed_cfg.free_primary_end_secs = Some(3.0);
        assert!(
            timed_cfg.has_any_timed_text(),
            "Freeform text with start/end bounds must appear on the timeline"
        );
    }

    #[test]
    fn v2_wild_fonts_emoji_styles_banner_positions_and_outline_emojis() {
        // Every embedded built-in font must parse cleanly with FontVec and render Latin outlines
        assert_eq!(BuiltinFont::ALL.len(), 29);
        for bf in BuiltinFont::ALL {
            let fv = FontVec::try_from_vec(bf.bytes().to_vec()).unwrap_or_else(|e| {
                panic!("Failed to load built-in font {}: {e}", bf.label())
            });
            for ch in ['A', 'E', 'S'] {
                let gid = fv.glyph_id(ch);
                assert!(
                    gid != GlyphId(0) && fv.outline_glyph(gid.with_scale(28.0)).is_some(),
                    "Built-in font {} failed to resolve outline for '{ch}'",
                    bf.label()
                );
            }
        }

        // OpenMoji black-ink vector font + all 3 real color emoji atlases (Noto 3D, Noto Color 2D, Twemoji) must load & decode 🔥
        assert!(openmoji_font().is_some(), "OpenMoji font must load");
        assert_eq!(EmojiStyle::ALL.len(), 5);
        for style in [EmojiStyle::Color3D, EmojiStyle::NotoColor2D, EmojiStyle::Twemoji] {
            let atlas = color_emoji_atlas(style).expect("color atlas must load");
            let &(gid, _) = atlas
                .sequences
                .get(&vec![0x1F525])
                .unwrap_or_else(|| panic!("{} missing 🔥", style.label()));
            let img = atlas.decode_glyph(gid).expect("decode 🔥 webp");
            assert!(img.width() >= 32 && img.height() >= 32);
        }

        // BannerPosition Left/Right produce vertical side banners matching video height
        let font = FontVec::try_from_vec(BuiltinFont::Creepster.bytes().to_vec()).unwrap();
        let mut cfg = CaptionConfig::default();
        cfg.switch_mode(CaptionMode::AboveContent);
        cfg.above_enabled = true;
        cfg.caption_text = "SIDE BANNER TEST".to_string();
        cfg.banner_position = BannerPosition::Left;
        cfg.above_block_style.text_align = TextAlign::Left;
        cfg.above_outline.enabled = true;
        cfg.above_outline.outline_emojis = false;
        let side = render_caption_preview_at(&cfg, &font, 640, 360, None, 0.0)
            .expect("side preview")
            .banner
            .expect("side banner");
        assert_eq!(side.height(), 360);
        assert!(side.width() % 2 == 0 && side.width() < 640);
    }

    #[test]
    fn v2_bg_box_animations_and_per_block_style_render_distinctly() {
        let font = FontVec::try_from_vec(BuiltinFont::CondensedBold.bytes().to_vec()).unwrap();
        let pose = EvaluatedOverlayPose {
            pos_x: 0.5,
            pos_y: 0.5,
            scale: 1.0,
            rotation_deg: 0.0,
            opacity: 1.0,
        };
        let (p_slam, _) = apply_text_animation(TextAnimationKind::SlamTop, 0.5, 0.0, pose, "HELLO");
        assert!(p_slam.pos_y < 0.0, "SlamTop should start above target");
        assert!(p_slam.scale > 1.3, "SlamTop should rush in oversized for heavy impact, got {}", p_slam.scale);
        let (p_slam_imp, _) = apply_text_animation(TextAnimationKind::SlamTop, 1.0, 0.62, pose, "HELLO");
        assert!(
            p_slam_imp.rotation_deg.abs() > 0.1 || (p_slam_imp.scale - 1.0).abs() > 0.01,
            "SlamTop should exhibit impact recoil/squash after hitting target"
        );
        let (p_slide_top, _) = apply_text_animation(TextAnimationKind::SlideTop, 1.0, 0.0, pose, "HELLO");
        assert!(p_slide_top.pos_y < 0.0 && (p_slide_top.scale - 1.0).abs() < 1e-4, "SlideTop should slide smoothly with constant scale");
        // Duration > 10s must NOT clamp to 10s
        let (p_slow_12, _) = apply_text_animation(TextAnimationKind::SlideLeft, 25.0, 12.5, pose, "HELLO");
        let (p_slow_25, _) = apply_text_animation(TextAnimationKind::SlideLeft, 25.0, 25.0, pose, "HELLO");
        assert!(p_slow_12.pos_x < p_slow_25.pos_x - 0.05, "25s transition must still be animating at t=12.5s");
        let (p_end, t_end) =
            apply_text_animation(TextAnimationKind::Typewriter, 0.5, 0.5, pose, "HELLO");
        assert_eq!(t_end, "HELLO");
        assert!((p_end.pos_y - 0.5).abs() < 1e-4);

        // Live preview cache key MUST advance across timestamps for animated freeform text!
        let mut anim_cfg = CaptionConfig::default();
        anim_cfg.switch_mode(CaptionMode::OnContent);
        anim_cfg.free_enabled = true;
        anim_cfg.free_text = "HELLO WORLD".to_string();
        anim_cfg.free_primary_anim = TextAnimationKind::Typewriter;
        anim_cfg.free_primary_anim_duration = 1.0;
        let k0 = anim_cfg.render_key_at(640, 360, Some(0.1), 5.0);
        let k1 = anim_cfg.render_key_at(640, 360, Some(0.6), 5.0);
        assert_ne!(k0, k1, "Typewriter preview render_key_at must change over time");
        anim_cfg.free_primary_anim = TextAnimationKind::SlamTop;
        let s0 = anim_cfg.render_key_at(640, 360, Some(0.05), 5.0);
        let s1 = anim_cfg.render_key_at(640, 360, Some(0.40), 5.0);
        assert_ne!(s0, s1, "SlamTop preview render_key_at must change over time");
        let (_, t_mid) =
            apply_text_animation(TextAnimationKind::Typewriter, 1.0, 0.25, pose, "HELLO WORLD");
        assert!(t_mid.len() < "HELLO WORLD".len() && !t_mid.is_empty());

        let mut cfg = CaptionConfig::default();
        cfg.switch_mode(CaptionMode::OnContent);
        cfg.free_enabled = true;
        cfg.free_text = "BOXED".to_string();
        cfg.free_primary_bg.enabled = true;
        cfg.free_primary_bg.color = [255, 0, 0];
        cfg.free_primary_bg.opacity = 0.85;
        cfg.free_primary_bg.padding_px = 12.0;
        let with_bg = render_caption_preview_at(&cfg, &font, 480, 270, Some(0.0), 3.0)
            .expect("with_bg")
            .on_video
            .expect("on_video");

        cfg.free_primary_bg.enabled = false;
        let no_bg = render_caption_preview_at(&cfg, &font, 480, 270, Some(0.0), 3.0)
            .expect("no_bg")
            .on_video
            .expect("on_video");
        assert_ne!(with_bg.as_raw(), no_bg.as_raw(), "Background box must alter pixels");
    }

    #[test]
    fn delete_free_primary_and_top_bottom_fully_clear_timeline_and_promote_extra() {
        // 1) Single timed + animated FreePrimary with legacy free_position=true
        let mut cfg = CaptionConfig::default();
        cfg.switch_mode(CaptionMode::OnContent);
        cfg.free_position = true;
        cfg.free_enabled = true;
        cfg.free_text = "HELLO".to_string();
        cfg.free_primary_timed = true;
        cfg.free_primary_start_secs = Some(1.0);
        cfg.free_primary_end_secs = Some(4.0);
        cfg.free_primary_anim = TextAnimationKind::SlamTop;
        assert!(cfg.is_free_enabled());
        assert!(cfg.has_any_timed_text());

        cfg.delete_free_primary();
        assert!(!cfg.is_free_enabled(), "Free Floating must disable completely when last block is deleted");
        assert!(!cfg.has_any_timed_text(), "Deleted freeform text must disappear from timeline");
        assert!(!cfg.has_free_primary_motion(), "Deleted freeform text must clear animation/motion");
        assert!(cfg.free_text.is_empty());

        // 2) Deleting primary when an extra block exists promotes the extra block into #1 (no empty ghost!)
        let mut multi = CaptionConfig::default();
        multi.switch_mode(CaptionMode::OnContent);
        multi.free_position = true;
        multi.free_enabled = true;
        multi.free_text = "FIRST".to_string();
        multi.free_primary_timed = true;
        multi.free_primary_start_secs = Some(0.5);
        multi.extra_free_texts.push(FloatingTextItem {
            id: 2,
            text: "SECOND".to_string(),
            pos_x: 0.25,
            pos_y: 0.75,
            size_scale: 1.5,
            rotation_deg: 15.0,
            opacity: 0.9,
            text_color: [255, 200, 0],
            outline: TextOutlineSettings::on_default(),
            enabled: true,
            wrap: true,
            style: TextStyleFlags::default(),
            timed: true,
            start_secs: Some(2.0),
            end_secs: Some(5.0),
            keyframes: Vec::new(),
            applied_transforms: Vec::new(),
            fade_in_secs: 0.0,
            fade_out_secs: 0.0,
            visual_fx: TextVisualFx::default(),
            item_effects: Vec::new(),
            block_style: TextBlockStyle::default(),
            background: TextBackgroundSettings::default(),
            animation: TextAnimationKind::PopIn,
            anim_duration_secs: 1.2,
        });

        multi.delete_free_primary();
        assert!(multi.is_free_enabled());
        assert!(multi.extra_free_texts.is_empty());
        assert_eq!(multi.free_text, "SECOND");
        assert_eq!(multi.free_primary_start_secs, Some(2.0));
        assert_eq!(multi.free_primary_anim, TextAnimationKind::PopIn);

        // Now deleting the promoted primary leaves nothing behind
        multi.delete_free_primary();
        assert!(!multi.is_free_enabled());
        assert!(!multi.has_any_timed_text());

        // 3) Deleting timed Top/Bottom fully clears it from timeline
        let mut tb = CaptionConfig::default();
        tb.switch_mode(CaptionMode::OnContent);
        tb.top_bottom_enabled = true;
        tb.top_text = "TOP".to_string();
        tb.top_bottom_timed = true;
        tb.top_bottom_start_secs = Some(1.0);
        tb.top_bottom_end_secs = Some(3.0);
        assert!(tb.has_any_timed_text());
        tb.delete_top_bottom();
        assert!(!tb.is_top_bottom_enabled());
        assert!(!tb.has_any_timed_text());
    }

    #[test]
    fn demotivational_poster_frame_renders_border_matte_and_title_subtitle() {
        let font = load_font_choice(&FontChoice::Builtin(BuiltinFont::ClassicSerif)).expect("font");
        let mut cfg = CaptionConfig::default();
        cfg.mode = CaptionMode::OnContent;
        cfg.poster_enabled = true;
        cfg.poster_title = "MOTIVATION".to_string();
        cfg.poster_subtitle = "If you want to generate memes, you must first try.".to_string();
        assert!(cfg.is_poster_enabled());
        assert!(cfg.is_active());
        assert!(!cfg.is_top_bottom_enabled(), "Enabling only Demotivational must not turn on Top/Bottom");

        let frame = render_demotivational_frame(&cfg, &font, 640, 360).expect("poster frame");
        assert!(frame.image.width() > 640 && frame.image.width() % 2 == 0);
        assert!(frame.image.height() > 360 && frame.image.height() % 2 == 0);
        assert_eq!(frame.vid_w, 640);
        assert_eq!(frame.vid_h, 360);
        assert!(frame.vid_x > 20 && frame.vid_y > 15);

        // Outer corner must be matte black [0, 0, 0]
        let corner = frame.image.get_pixel(2, 2);
        assert_eq!([corner[0], corner[1], corner[2]], [0, 0, 0]);

        // Bottom matte area below the border must contain bright white text pixels from Title + Subtitle
        let bottom_start_y = frame.vid_y + frame.vid_h + 15;
        let bright_text_px = (bottom_start_y..frame.image.height())
            .flat_map(|y| (0..frame.image.width()).map(move |x| (x, y)))
            .filter(|&(x, y)| {
                let p = frame.image.get_pixel(x, y);
                p[0] > 180 && p[1] > 180 && p[2] > 180
            })
            .count();
        assert!(
            bright_text_px > 200,
            "Demotivational poster bottom area should render visible Title + Subtitle pixels (got {bright_text_px})"
        );
    }

    #[test]
    fn la_mulana_and_egyptian_hieroglyphs_fonts_load_and_render_outlines() {
        // 1) La-Mulana font loads and resolves ASCII letters with real vector outlines
        let la_font = load_font_choice(&FontChoice::Builtin(BuiltinFont::LaMulana))
            .expect("La-Mulana font must load");
        for ch in "LA MULANA 0123".chars().filter(|c| !c.is_whitespace()) {
            let (rf, gid) = resolve_glyph_for_char(&la_font, ch);
            assert_ne!(gid, GlyphId(0), "La-Mulana missing glyph for {ch:?}");
            assert!(
                rf.outline_glyph(gid.with_scale(32.0)).is_some(),
                "La-Mulana glyph {ch:?} must have an outline"
            );
        }

        // 2) Egyptian Hieroglyphs font transliterates ASCII A-Z/0-9/!? into real hieroglyphs AND renders Unicode hieroglyphs
        let h_font = load_font_choice(&FontChoice::Builtin(BuiltinFont::EgyptianHieroglyphs))
            .expect("Egyptian Hieroglyphs font must load");
        for ch in "ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789!?𓀀𓂀𓋹".chars() {
            let (rf, gid) = resolve_glyph_for_char(&h_font, ch);
            assert_ne!(gid, GlyphId(0), "Hieroglyphs missing glyph for {ch:?}");
            assert!(
                rf.outline_glyph(gid.with_scale(32.0)).is_some(),
                "Hieroglyphs glyph {ch:?} must have an outline"
            );
            if ch.is_ascii_alphanumeric() {
                let raw_ascii_gid = h_font.glyph_id(ch);
                assert_ne!(
                    gid, raw_ascii_gid,
                    "Egyptian Hieroglyphs font should map ASCII {ch:?} to a hieroglyph glyph, not plain Latin"
                );
            }
        }

        // 3) Unicode hieroglyphs pasted into any other font (e.g. ImpactBlack) resolve via fallback with zero tofu
        let impact = load_font_choice(&FontChoice::Builtin(BuiltinFont::ImpactBlack))
            .expect("ImpactBlack font must load");
        for ch in ['𓀀', '𓂀', '𓋹', '𓅓'] {
            let (rf, gid) = resolve_glyph_for_char(&impact, ch);
            assert_ne!(gid, GlyphId(0), "Fallback missing hieroglyph {ch:?}");
            assert!(
                rf.outline_glyph(gid.with_scale(32.0)).is_some(),
                "Fallback hieroglyph {ch:?} must have an outline"
            );
        }
    }

    #[test]
    fn free_floating_text_respects_left_and_right_alignment() {
        let font = load_font_choice(&FontChoice::Builtin(BuiltinFont::ImpactBlack))
            .expect("ImpactBlack font must load");

        let avg_bottom_line_x = |align: TextAlign| -> f32 {
            let mut cfg = CaptionConfig::default();
            cfg.mode = CaptionMode::OnContent;
            cfg.free_position = true;
            cfg.free_enabled = true;
            cfg.free_text = "WWWWWWWW\nI".to_string();
            cfg.free_wrap = false;
            cfg.free_primary_block_style.text_align = align;
            let rendered = render_caption_image(&cfg, &font, 640, 360)
                .expect("free floating text must render");
            let img = &rendered.image;
            // Find bounding Y of all visible pixels, then average X in the bottom 35% (second line "I")
            let mut min_y = u32::MAX;
            let mut max_y = 0u32;
            for y in 0..img.height() {
                for x in 0..img.width() {
                    if img.get_pixel(x, y)[3] > 80 {
                        min_y = min_y.min(y);
                        max_y = max_y.max(y);
                    }
                }
            }
            assert!(max_y > min_y + 10);
            let split_y = min_y + ((max_y - min_y) as f32 * 0.65) as u32;
            let mut sum_x = 0.0f64;
            let mut count = 0u64;
            for y in split_y..=max_y {
                for x in 0..img.width() {
                    if img.get_pixel(x, y)[3] > 80 {
                        sum_x += x as f64;
                        count += 1;
                    }
                }
            }
            assert!(count > 0, "second line must have visible pixels");
            (sum_x / count as f64) as f32
        };

        let left_x = avg_bottom_line_x(TextAlign::Left);
        let right_x = avg_bottom_line_x(TextAlign::Right);
        assert!(
            right_x - left_x > 80.0,
            "Right-aligned second line ({right_x:.1}) must sit significantly right of left-aligned ({left_x:.1})"
        );
    }
}
