//! Delu Pad's bundled typefaces (SIL OFL, licences beside them in assets/fonts/delu).
//!
//! Static instances cut from the official variable fonts, Latin subset, so startup stays
//! light and weight selection is the same on every platform (design notes, section 9):
//! Bricolage Grotesque 400 / 500 / 650 / 750, Newsreader 400 / 400 italic / 600, Geist Mono 400 / 500.
//! They are embedded in the binary (and in the wasm for the web build); other scripts fall
//! back to the platform's fonts.

use gpui::App;
use std::borrow::Cow;

/// Font files under `assets/`, in the order they are registered.
const FILES: [&str; 9] = [
    "fonts/delu/BricolageGrotesque-Regular.ttf",
    "fonts/delu/BricolageGrotesque-Medium.ttf",
    "fonts/delu/BricolageGrotesque-SemiBold.ttf",
    "fonts/delu/BricolageGrotesque-Bold.ttf",
    "fonts/delu/Newsreader-Regular.ttf",
    "fonts/delu/Newsreader-Italic.ttf",
    "fonts/delu/Newsreader-SemiBold.ttf",
    "fonts/delu/GeistMono-Regular.ttf",
    "fonts/delu/GeistMono-Medium.ttf",
];

/// The embedded font files that are present (all of them in a normal build).
fn embedded() -> impl Iterator<Item = &'static [u8]> {
    FILES.iter().filter_map(|path| crate::assets::get(path))
}

/// Register the bundled families with the text system. Safe to call before any window exists.
pub fn load(cx: &App) {
    let fonts: Vec<Cow<'static, [u8]>> = embedded().map(Cow::Borrowed).collect();
    if let Err(e) = cx.text_system().add_fonts(fonts) {
        log::warn!("delu fonts: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_font_is_embedded_and_a_truetype_file() {
        assert_eq!(embedded().count(), FILES.len());
        for bytes in embedded() {
            // TrueType scaler type 0x00010000, or 'true'
            assert!(bytes.starts_with(&[0, 1, 0, 0]) || bytes.starts_with(b"true"));
        }
    }

    #[test]
    fn licences_ship_with_the_fonts() {
        for name in ["OFL-Bricolage.txt", "OFL-Newsreader.txt", "OFL-Geist.txt"] {
            let text = crate::assets::get(&format!("fonts/delu/{name}")).expect(name);
            assert!(
                std::str::from_utf8(text).is_ok_and(|t| t.contains("SIL OPEN FONT LICENSE")),
                "{name}"
            );
        }
    }
}
