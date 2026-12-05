//! The Arabic and Hebrew fallback faces of the web build.
//!
//! The browser cannot enumerate system fonts, so a note's Arabic or Hebrew text would draw as
//! tofu: GPUI's Canvas fallback is offered emoji and CJK graphemes only (vendor patch
//! 0029/`gpui_web/canvas_fallback.rs`), because Arabic joins and cannot be drawn one grapheme at
//! a time. These two SIL OFL faces (a 400 weight static instance, subset to each script; 127 KB
//! and 15 KB) fill that gap through the text system's own shaping, the way the native builds use
//! CoreText's, DirectWrite's or fontconfig's fallback (vendor patch 0080 keeps CoreText's faces).
//!
//! They are embedded for wasm only and registered when a note first shows a character of the
//! script, never at startup: a Latin page parses neither face. `loaded_families` tells the
//! editor's `font_for` to list them after that, so every later block can fall back to them.

#[cfg(target_family = "wasm")]
use std::borrow::Cow;
use std::sync::atomic::{AtomicBool, Ordering};

/// (asset path, family name) of each face.
const ARABIC: (&str, &str) = ("fonts/script/DeluArabic.ttf", "Delu Arabic");
const HEBREW: (&str, &str) = ("fonts/script/DeluHebrew.ttf", "Delu Hebrew");

/// The face was asked for (once only), and the text system accepted it.
#[cfg(target_family = "wasm")]
static ARABIC_TRIED: AtomicBool = AtomicBool::new(false);
static ARABIC_READY: AtomicBool = AtomicBool::new(false);
#[cfg(target_family = "wasm")]
static HEBREW_TRIED: AtomicBool = AtomicBool::new(false);
static HEBREW_READY: AtomicBool = AtomicBool::new(false);

/// Whether `text` holds a character of each script (Arabic, Hebrew), scanning once and stopping
/// as soon as both are found.
#[cfg(any(target_family = "wasm", test))]
pub(crate) fn scripts(text: &str) -> (bool, bool) {
    let (mut arabic, mut hebrew) = (false, false);
    for ch in text.chars() {
        let c = ch as u32;
        if !hebrew && matches!(c, 0x0590..=0x05FF | 0xFB1D..=0xFB4F) {
            hebrew = true;
        } else if !arabic
            && matches!(
                c,
                0x0600..=0x06FF
                    | 0x0750..=0x077F
                    | 0x0870..=0x089F
                    | 0x08A0..=0x08FF
                    | 0xFB50..=0xFDFF
                    | 0xFE70..=0xFEFF
            )
        {
            arabic = true;
        }
        if arabic && hebrew {
            break;
        }
    }
    (arabic, hebrew)
}

/// Registers the faces `text` needs, once. Returns whether one was just added (the caller redraws
/// so blocks already shaped this frame pick the fallback up).
#[cfg(target_family = "wasm")]
pub(crate) fn ensure(text: &str, cx: &gpui::App) -> bool {
    if text.is_ascii()
        || (ARABIC_READY.load(Ordering::Relaxed) && HEBREW_READY.load(Ordering::Relaxed))
    {
        return false;
    }
    let (arabic, hebrew) = scripts(text);
    let mut added = false;
    if arabic {
        added |= load(ARABIC, &ARABIC_TRIED, &ARABIC_READY, cx);
    }
    if hebrew {
        added |= load(HEBREW, &HEBREW_TRIED, &HEBREW_READY, cx);
    }
    added
}

/// Native platforms lay these scripts out with the system's fallback faces: nothing to load.
#[cfg(not(target_family = "wasm"))]
pub(crate) fn ensure(_text: &str, _cx: &gpui::App) -> bool {
    false
}

#[cfg(target_family = "wasm")]
fn load(
    (path, family): (&str, &str),
    tried: &AtomicBool,
    ready: &AtomicBool,
    cx: &gpui::App,
) -> bool {
    if tried.swap(true, Ordering::Relaxed) {
        return false;
    }
    let Some(bytes) = crate::assets::get(path) else {
        log::warn!("script fonts: {path} is not embedded");
        return false;
    };
    if let Err(e) = cx.text_system().add_fonts(vec![Cow::Borrowed(bytes)]) {
        log::warn!("script fonts: {family}: {e}");
        return false;
    }
    ready.store(true, Ordering::Relaxed);
    // Shaped rows cached before this face existed used the missing-glyph boxes; the generation is
    // part of the editor's layout key, so bumping it re-shapes them on the frame this asks for.
    crate::themes::touch();
    true
}

/// The family names the text system has, for the editor's fallback list (none before first sight).
pub(crate) fn loaded_families() -> impl Iterator<Item = &'static str> {
    [
        (ARABIC.1, ARABIC_READY.load(Ordering::Relaxed)),
        (HEBREW.1, HEBREW_READY.load(Ordering::Relaxed)),
    ]
    .into_iter()
    .filter_map(|(family, on)| on.then_some(family))
}

#[cfg(test)]
mod tests {
    use super::scripts;

    #[test]
    fn the_two_script_blocks_are_told_apart() {
        assert_eq!(scripts("a plain note"), (false, false));
        assert_eq!(scripts("مرحبا بالعالم"), (true, false));
        assert_eq!(scripts("שלום עולם"), (false, true));
        assert_eq!(scripts("مرحبا שלום"), (true, true));
        // Latin, accents and CJK are not these scripts (CJK has its own Canvas path).
        assert_eq!(scripts("café 周末"), (false, false));
    }
}
