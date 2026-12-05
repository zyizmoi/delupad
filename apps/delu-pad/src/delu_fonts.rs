//! Delu Pad's bundled typefaces (SIL OFL, licences beside them in assets/fonts/delu).
//!
//! Static instances cut from the official variable fonts, Latin subset, so startup stays
//! light and weight selection is the same on every platform (design notes, section 9):
//! Bricolage Grotesque 400 / 500 / 550 / 600 / 650 / 700 / 750 / 800, Newsreader 370 / 400 / 400 italic / 600,
//! Geist Mono 400 / 500 (the extra weights are what the mockups' CSS asks for; each is about 69 KB).
//! They are embedded in the binary (and in the wasm for the web build); other scripts fall
//! back to the platform's fonts.

use gpui::App;
use std::borrow::Cow;

/// Font files under `assets/`, in the order they are registered.
const FILES: [&str; 15] = [
    "fonts/delu/BricolageGrotesque-Regular.ttf",
    "fonts/delu/BricolageGrotesque-Medium.ttf",
    "fonts/delu/BricolageGrotesque-SemiBold.ttf",
    "fonts/delu/BricolageGrotesque-Bold.ttf",
    "fonts/delu/Newsreader-Regular.ttf",
    "fonts/delu/Newsreader-Italic.ttf",
    "fonts/delu/Newsreader-SemiBold.ttf",
    // Weights the mockups use between the first four (550, 600, 700, 800) and the dark prose (370).
    "fonts/delu/BricolageGrotesque-W550.ttf",
    "fonts/delu/BricolageGrotesque-W600.ttf",
    "fonts/delu/BricolageGrotesque-W700.ttf",
    "fonts/delu/BricolageGrotesque-W800.ttf",
    "fonts/delu/Newsreader-W370.ttf",
    "fonts/delu/GeistMono-Regular.ttf",
    "fonts/delu/GeistMono-Medium.ttf",
    // ⌘ ⌥ ⌃ ⇧ ↩ ⎋ ⌫ ⌦ ⇥ and the arrows, which none of the faces above carries (3 KB, cut from Inter).
    "fonts/delu/DeluSymbols.ttf",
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

    /// QA 54 G: the document's bold is a face of its own, not the regular drawn again. The web's
    /// text system is fontdb (gpui_wgpu): it must pick a different face for the bold weight, and
    /// for the prose weights the design asks for (the dark look's 370 too).
    #[cfg(target_os = "linux")]
    #[test]
    fn every_bundled_weight_is_a_face_of_its_family() {
        use gpui::{FontWeight, PlatformTextSystem as _};
        let ts = gpui_wgpu::CosmicTextSystem::new_without_system_fonts("sans-serif");
        ts.add_fonts(embedded().map(Cow::Borrowed).collect())
            .unwrap();
        let id = |family: &str, weight: f32| {
            let mut font = gpui::font(family.to_string());
            font.weight = FontWeight(weight);
            ts.font_id(&font).unwrap()
        };
        for (family, regular, bold) in [
            ("Newsreader", 400., 600.),
            ("Bricolage Grotesque", 400., 700.),
        ] {
            assert_ne!(
                id(family, regular),
                id(family, bold),
                "{family}: the bold weight is a face of its own"
            );
        }
        assert_ne!(
            id("Newsreader", 370.),
            id("Newsreader", 400.),
            "the dark look's prose weight is a face of its own"
        );
        assert_ne!(
            id("Newsreader", 400.),
            id("Newsreader", 600.),
            "the semibold face is chosen for 600"
        );
    }

    #[test]
    fn every_font_is_embedded_and_a_truetype_file() {
        assert_eq!(embedded().count(), FILES.len());
        for bytes in embedded() {
            // TrueType scaler type 0x00010000, or 'true'
            assert!(bytes.starts_with(&[0, 1, 0, 0]) || bytes.starts_with(b"true"));
        }
    }

    /// Every key-cap glyph the shortcut hints draw must be in a bundled face: the web build
    /// has no system fonts to fall back on, so a missing one shows as a box.
    #[test]
    fn every_shortcut_glyph_is_in_a_bundled_font() {
        let mut glyphs: Vec<char> = "⌘⌥⌃⇧↩↵⎋⌫⌦⇥←↑→↓".chars().collect();
        if crate::shortcuts::mac() {
            let all = crate::shortcuts::strokes("cmd-alt-ctrl-shift-enter");
            assert!(all[0].iter().any(|k| k == "⌘"), "{all:?}");
            for key in [
                "backspace",
                "delete",
                "tab",
                "up",
                "down",
                "left",
                "right",
                "escape",
            ] {
                for stroke in crate::shortcuts::strokes(&format!("cmd-{key}")) {
                    glyphs.extend(stroke.iter().flat_map(|k| k.chars()));
                }
            }
            glyphs.extend(all.iter().flatten().flat_map(|k| k.chars()));
        }
        let faces: Vec<ttf_parser::Face> = embedded()
            .filter_map(|b| ttf_parser::Face::parse(b, 0).ok())
            .collect();
        for c in glyphs.into_iter().filter(|c| !c.is_ascii()) {
            assert!(
                faces.iter().any(|f| f.glyph_index(c).is_some()),
                "U+{:04X} {c} is in no bundled font",
                c as u32
            );
        }
    }

    #[test]
    fn licences_ship_with_the_fonts() {
        for name in [
            "OFL-Bricolage.txt",
            "OFL-Newsreader.txt",
            "OFL-Geist.txt",
            "OFL-Inter.txt",
        ] {
            let text = crate::assets::get(&format!("fonts/delu/{name}")).expect(name);
            assert!(
                std::str::from_utf8(text).is_ok_and(|t| t.contains("SIL OPEN FONT LICENSE")),
                "{name}"
            );
        }
    }
}
