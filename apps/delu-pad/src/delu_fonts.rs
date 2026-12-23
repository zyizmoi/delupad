//! Delupad's bundled typefaces (SIL OFL, licences beside them in assets/fonts/delu).
//!
//! Static instances cut from the official variable fonts, Latin subset, so startup stays
//! light and weight selection is the same on every platform (design notes, section 9):
//! Bricolage Grotesque 400 / 500 / 550 / 600 / 650 / 700 / 750 / 800, Newsreader 370 / 400 / 400 italic / 600 /
//! 600 italic,
//! Geist Mono 400 / 500 (the extra weights are what the mockups' CSS asks for; each is about 69 KB).
//! They are embedded in the binary (and in the wasm for the web build); other scripts fall
//! back to the platform's fonts.

use gpui::App;
use std::borrow::Cow;

/// Font files under `assets/`, in the order they are registered.
const FILES: [&str; 16] = [
    "fonts/delu/BricolageGrotesque-Regular.ttf",
    "fonts/delu/BricolageGrotesque-Medium.ttf",
    "fonts/delu/BricolageGrotesque-SemiBold.ttf",
    "fonts/delu/BricolageGrotesque-Bold.ttf",
    "fonts/delu/Newsreader-Regular.ttf",
    "fonts/delu/Newsreader-Italic.ttf",
    "fonts/delu/Newsreader-SemiBold.ttf",
    "fonts/delu/Newsreader-SemiBoldItalic.ttf",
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
        let ts = gpui_renderer_wgpu::CosmicTextSystem::new_without_system_fonts("sans-serif");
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
        let italic = |weight: f32| {
            let mut font = gpui::font("Newsreader".to_string()).italic();
            font.weight = FontWeight(weight);
            ts.font_id(&font).unwrap()
        };
        assert_ne!(
            italic(600.),
            italic(400.),
            "bold italic is not plain italic"
        );
        assert_ne!(italic(600.), id("Newsreader", 600.), "nor upright bold");
        // Delu Symbols has no Latin letters, so cosmic-text's primary-font check (a face
        // must draw 'm') refused it and every key hint fell back to the UI face on the web
        // (QA console warning). It resolves as its own face now, at the hint's weight too.
        assert_ne!(
            id("Delu Symbols", 500.),
            id("Bricolage Grotesque", 500.),
            "the symbol face is a face of its own, not the UI fallback"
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

    /// Every non-ASCII glyph a key hint can draw must be in the exact faces the hint asks for:
    /// Delu Symbols, or its one explicit Geist Mono fallback for letters and digits.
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
        // The hint's font is the only source of truth; if it changes, this guard follows it.
        let hint = crate::design::badge::key_hint_font();
        let hint_faces: Vec<ttf_parser::Face> = FILES
            .iter()
            .zip(embedded())
            .filter(|(path, _)| path.contains("GeistMono") || path.contains("DeluSymbols"))
            .filter_map(|(_, bytes)| ttf_parser::Face::parse(bytes, 0).ok())
            .collect();
        assert_eq!(hint_faces.len(), 3, "the mono and symbol faces are bundled");
        assert_eq!(hint.family, crate::theme::SYMBOL_FONT);
        for c in glyphs.into_iter().filter(|c| !c.is_ascii()) {
            assert!(
                hint_faces.iter().any(|f| f.glyph_index(c).is_some()),
                "U+{:04X} {c} is in neither hint face",
                c as u32
            );
        }
    }

    /// The re-cut keeps every fallback symbol inside a mono cell and on the same line box.
    #[test]
    fn every_symbol_key_fits_the_hint_cell() {
        let bytes = crate::assets::get("fonts/delu/DeluSymbols.ttf").expect("symbol face");
        let face = ttf_parser::Face::parse(bytes, 0).expect("a TrueType face");
        let upem = face.units_per_em() as f32;
        for c in "⌘⌥⌃⇧↩↵⎋⌫⌦⇥←↑→↓".chars() {
            let id = face.glyph_index(c).expect("the glyph is bundled");
            let advance = face.glyph_hor_advance(id).expect("a horizontal advance") as f32 / upem;
            assert!(
                advance <= 0.6,
                "U+{:04X} {c} is {advance} em wide",
                c as u32
            );
        }
    }

    /// No caller may hand a key string straight to the numeral or interface face: the hint
    /// helper is the only way in, on every platform.
    #[cfg(not(target_family = "wasm"))]
    #[test]
    fn key_strings_only_use_the_hint_helper() {
        fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
            for entry in std::fs::read_dir(dir).expect("the app's source directory") {
                let path = entry.expect("an entry").path();
                if path.is_dir() {
                    walk(&path, out);
                } else if path.extension().is_some_and(|e| e == "rs") {
                    out.push(path);
                }
            }
        }
        let mut files = Vec::new();
        walk(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
            &mut files,
        );
        let forbidden = ["NUMERAL_", "UI_FONT", "SYSTEM_FONT"];
        let keys = ['⌘', '⇧', '⌥', '⌃'];
        for path in files {
            if path.file_name().is_some_and(|n| n == "delu_fonts.rs") {
                continue; // this guard's own literals
            }
            let source = std::fs::read_to_string(&path).expect("a Rust source file");
            for (i, line) in source.lines().enumerate() {
                if keys.iter().any(|k| line.contains(*k))
                    && forbidden.iter().any(|f| line.contains(f))
                {
                    panic!(
                        "{}:{} hands a key string to a non-hint face",
                        path.display(),
                        i + 1
                    );
                }
            }
        }
    }

    /// Bold and italic together need a face of their own: without one the run was drawn as plain
    /// italic on every platform. Both looks write bold at 600 (`strong.weight`).
    #[test]
    fn the_prose_face_comes_upright_and_italic_in_regular_and_bold() {
        let mut found: Vec<(u16, bool)> = embedded()
            .filter_map(|bytes| ttf_parser::Face::parse(bytes, 0).ok())
            .filter(|face| {
                let family = face.names().into_iter().filter(|n| {
                    n.name_id == ttf_parser::name_id::TYPOGRAPHIC_FAMILY
                        || n.name_id == ttf_parser::name_id::FAMILY
                });
                let mut family = family.filter_map(|n| n.to_string());
                family.any(|name| name == crate::theme::PROSE_FONT)
            })
            .map(|face| (face.weight().to_number(), face.is_italic()))
            .collect();
        found.sort_unstable();
        assert_eq!(
            found,
            [
                (370, false),
                (400, false),
                (400, true),
                (600, false),
                (600, true)
            ]
        );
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
