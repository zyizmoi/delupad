//! The system fonts the Android text system loads, and when.
//!
//! `fontdb` 0.23's `load_system_fonts()` has no Android branch, so the platform walks Android's
//! font directories itself. Small faces load at startup: the default sans, which the fallback
//! stack asks for, and the symbol fonts. The CJK collections are 26 to 33 MB each and the colour
//! emoji face is over 20 MB, so both load the first time a line needs them (`text_system.rs`),
//! the way the Apple backend gets its CJK fallback faces from CoreText lazily (patch 0080): a
//! Latin-only library never pays for them, and a library without emoji never pays for the emoji
//! face's resident bytes (patch 0148).
//!
//! Delu Pad still bundles its own Latin families (`delu_fonts.rs`); nothing is bundled for CJK
//! while the system has a face for it.

use std::borrow::Cow;
use std::path::Path;

use gpui::PlatformTextSystem;

/// Directories Android puts system fonts in.
const FONT_DIRS: &[&str] = &["/system/fonts", "/system/font", "/data/fonts", "/product/fonts"];

/// The system fonts worth loading at startup: the default sans (what the fallback stack asks
/// for) and the symbol fonts. Not the other 200, and not the colour emoji face (lazy, below).
const SYSTEM_FONT_ALLOWLIST: &[&str] = &[
    "Roboto-Regular.ttf",
    "NotoSansSymbols-Regular-Subsetted.ttf",
    "NotoSansSymbols-Regular-Subsetted2.ttf",
    "DroidSansMono.ttf",
];

/// The colour emoji face, loaded on first need (patch 0148): at over 20 MB resident it was the
/// largest single font byte-range at startup, paid by every launch including emoji-free ones.
const EMOJI_FONT: &str = "NotoColorEmoji.ttf";

/// Family file stems whose regular faces cover Chinese, Japanese and Korean. Android ships the
/// collections as `.ttc` (`NotoSansCJK-Regular.ttc`); phones with a per-locale build ship
/// `NotoSansSC`, `NotoSansTC`, `NotoSansJP` or `NotoSansKR`.
const CJK_FONT_STEMS: &[&str] = &[
    "NotoSansCJK",
    "NotoSansSC",
    "NotoSansTC",
    "NotoSansJP",
    "NotoSansKR",
    "DroidSansFallback",
];

/// The serif CJK families, read only on a system with no sans CJK face: the app's fallback
/// stack is sans, and each collection is 26 to 33 MB of resident heap (repo review V02-05).
const CJK_SERIF_FONT_STEMS: &[&str] = &[
    "NotoSerifCJK",
    "NotoSerifSC",
    "NotoSerifTC",
    "NotoSerifJP",
    "NotoSerifKR",
];

/// Weights and styles besides regular: loading them all would multiply the collections' bytes for
/// a fallback face that only needs one weight. A name with none of these is taken as regular, so
/// a build that names no weight at all (`NotoSansCJK.ttc`) still counts.
const NON_REGULAR: &[&str] = &[
    "Bold",
    "Black",
    "Light",
    "Medium",
    "Thin",
    "DemiLight",
    "ExtraLight",
    "SemiBold",
    "Italic",
];

/// Whether a system font file is a CJK face worth loading as a fallback: a known sans family
/// stem and a regular weight. Unit-tested; the emulator's `NotoSansCJK-Regular.ttc` passes.
pub(super) fn is_cjk_system_font(name: &str) -> bool {
    is_regular_of(CJK_FONT_STEMS, name)
}

/// Whether a system font file is a regular serif CJK face, the fallback's fallback.
pub(super) fn is_cjk_serif_font(name: &str) -> bool {
    is_regular_of(CJK_SERIF_FONT_STEMS, name)
}

fn is_regular_of(stems: &[&str], name: &str) -> bool {
    stems.iter().any(|stem| name.starts_with(stem))
        && !NON_REGULAR.iter().any(|weight| name.contains(weight))
}

/// Whether a character needs the CJK fallback: Han (radicals, unified ideographs, compatibility),
/// kana, Hangul syllables and jamo, CJK and full-width punctuation. Delu's Apple patch (0080)
/// uses the same set plus Hangul, which Korean text needs.
pub(super) fn is_cjk_char(ch: char) -> bool {
    matches!(ch,
        '\u{1100}'..='\u{11FF}'
        | '\u{2E80}'..='\u{9FFF}'
        | '\u{AC00}'..='\u{D7AF}'
        | '\u{F900}'..='\u{FAFF}'
        | '\u{FE10}'..='\u{FE1F}'
        | '\u{FE30}'..='\u{FE4F}'
        | '\u{FF00}'..='\u{FFEF}')
}

/// Whether a line (or any text) contains a character the Latin faces cannot draw.
pub(super) fn is_cjk_text(text: &str) -> bool {
    text.chars().any(is_cjk_char)
}

/// Load the allowlisted startup faces into `text_system`.
pub(super) fn load_system_fonts(text_system: &gpui_renderer_wgpu::CosmicTextSystem) {
    let (bytes, count) = read_font_files(|name| SYSTEM_FONT_ALLOWLIST.contains(&name));
    if bytes.is_empty() {
        log::warn!(
            "No fonts found in {}; text rendering will fail until fonts are added manually",
            FONT_DIRS.join(", ")
        );
        return;
    }
    register(text_system, bytes, count, "Android system");
}

/// Load the system's regular CJK faces, the first time a line needs them. Returns how many files
/// were read (0 when the system has no CJK face, in which case the app's bundled Latin faces show
/// tofu as before; nothing is shipped for it).
pub(super) fn load_cjk_fonts(text_system: &gpui_renderer_wgpu::CosmicTextSystem) -> usize {
    let (mut bytes, mut count) = read_font_files(|name| is_cjk_system_font(&name));
    if bytes.is_empty() {
        (bytes, count) = read_font_files(|name| is_cjk_serif_font(&name));
    }
    if bytes.is_empty() {
        log::info!("No Android CJK system font found; CJK text has no fallback face");
        return 0;
    }
    register(text_system, bytes, count, "Android CJK");
    count
}

/// Whether a character wants the colour emoji face: the emoji planes (pictographs, emoticons,
/// transport, supplemental symbols, regional indicators, skin tones) and the text-presentable
/// symbol blocks whose emoji presentation needs it (miscellaneous symbols, dingbats, misc.
/// symbols and pictographs arrows-stars range). Ordinary punctuation and Coptic/Greek/Cyrillic
/// text never match, so a plain library's first line still skips the 20 MB face (patch 0148).
pub(super) fn is_emoji_char(ch: char) -> bool {
    matches!(ch,
        '\u{1F000}'..='\u{1FAFF}'
        | '\u{2600}'..='\u{27BF}'
        | '\u{2300}'..='\u{23FF}'
        | '\u{2B00}'..='\u{2BFF}')
}

/// Whether a line (or any text) contains a character that wants the colour emoji face.
pub(super) fn is_emoji_text(text: &str) -> bool {
    text.chars().any(is_emoji_char)
}

/// Load the system's colour emoji face, the first time a line needs it. Returns how many files
/// were read (0 when the system has no such face; emoji then show tofu as before).
pub(super) fn load_emoji_fonts(text_system: &gpui_renderer_wgpu::CosmicTextSystem) -> usize {
    let (bytes, count) = read_font_files(|name| name == EMOJI_FONT);
    if bytes.is_empty() {
        log::info!("No Android colour emoji font found; emoji have no colour face");
        return 0;
    }
    register(text_system, bytes, count, "Android emoji");
    count
}

/// Read the font files under [`FONT_DIRS`] whose file name `select` accepts.
fn read_font_files(select: impl Fn(&str) -> bool) -> (Vec<Cow<'static, [u8]>>, usize) {
    let mut bytes = Vec::new();
    let mut count = 0;
    for dir in FONT_DIRS {
        let Ok(entries) = std::fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !is_font_file(&path) {
                continue;
            }
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
            if !select(name) {
                continue;
            }
            match std::fs::read(&path) {
                Ok(data) => {
                    bytes.push(Cow::Owned(data));
                    count += 1;
                }
                Err(error) => log::warn!("Failed to read system font {}: {error}", path.display()),
            }
        }
    }
    (bytes, count)
}

fn is_font_file(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .is_some_and(|ext| matches!(ext.as_str(), "ttf" | "ttc" | "otf" | "otc"))
}

fn register(
    text_system: &gpui_renderer_wgpu::CosmicTextSystem,
    bytes: Vec<Cow<'static, [u8]>>,
    count: usize,
    what: &str,
) {
    if let Err(error) = text_system.add_fonts(bytes) {
        log::error!("Failed to register {what} fonts: {error:#}");
    } else {
        log::info!("Loaded {count} {what} fonts");
    }
}

#[cfg(test)]
mod tests {
    use super::{
        is_cjk_char, is_cjk_serif_font, is_cjk_system_font, is_cjk_text, is_emoji_char,
        is_emoji_text,
    };

    #[test]
    fn the_cjk_allowlist_takes_the_regular_collections_and_not_the_weights() {
        for name in [
            "NotoSansCJK-Regular.ttc",
            "NotoSansSC-Regular.otf",
            "NotoSansJP-Regular.otf",
            "NotoSansKR-Regular.otf",
            "NotoSansCJK.ttc",
            "DroidSansFallbackFull.ttf",
        ] {
            assert!(is_cjk_system_font(name), "{name} should be a CJK fallback");
        }
        for name in [
            "Roboto-Regular.ttf",
            "NotoColorEmoji.ttf",
            "NotoSansSymbols-Regular-Subsetted.ttf",
            "NotoSansCJK-Bold.ttc",
            "NotoSansCJK-Medium.ttc",
            "NotoSerifCJK-Light.ttc",
            "NotoSansCJK-Italic.ttc",
            // Serif is read only when no sans CJK face exists (repo review V02-05).
            "NotoSerifCJK-Regular.ttc",
            "NotoSerifSC-Regular.otf",
        ] {
            assert!(!is_cjk_system_font(name), "{name} should not be loaded");
        }
    }

    #[test]
    fn serif_cjk_is_the_fallback_only_for_regular_serif_faces() {
        assert!(is_cjk_serif_font("NotoSerifCJK-Regular.ttc"));
        assert!(is_cjk_serif_font("NotoSerifJP-Regular.otf"));
        assert!(!is_cjk_serif_font("NotoSerifCJK-Bold.ttc"));
        assert!(!is_cjk_serif_font("NotoSansCJK-Regular.ttc"));
    }

    #[test]
    fn cjk_text_covers_han_kana_hangul_and_full_width_punctuation() {
        assert!(!is_cjk_text("A plain English line, avec des accents: naïve."));
        assert!(!is_cjk_char('é'));
        for text in ["中文排版", "日本語の文章", "한국어 문장", "！？。，"] {
            assert!(is_cjk_text(text), "{text} should load the CJK fallback");
        }
    }

    #[test]
    fn emoji_text_covers_pictographs_and_symbol_blocks_but_not_plain_prose() {
        assert!(!is_emoji_text("A plain English line, avec des accents: naïve."));
        assert!(!is_emoji_text("中文排版")); // CJK loads its own faces, not emoji.
        assert!(!is_emoji_char('—'));
        for text in ["hello 🦥", "a ❤️ b", "★ star", "⌚ watch"] {
            assert!(is_emoji_text(text), "{text} should load the emoji face");
        }
    }
}
