//! How each annotation kind looks: label, glyph, underline style and hue (design-notes §3, §5).

use delu_annot::Kind;
use gpui::Hsla;

/// How a span is underlined.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Underline {
    /// 2 px line.
    Solid,
    /// 2.5 px dots.
    Dotted,
    /// 1.5 px wave ("spellcheck for logic").
    Wavy,
    /// 2 px dashes.
    Dashed,
    /// Two 1.5 px lines.
    Double,
}

/// A kind's colours: line (underline, glyph), tint (glyph tile) and ink (label text).
#[derive(Debug, Clone, Copy)]
pub(crate) struct Hue {
    pub(crate) line: Hsla,
    pub(crate) tint: Hsla,
    pub(crate) ink: Hsla,
}

/// Everything the margin and the underline pass need to draw a kind.
#[derive(Debug, Clone, Copy)]
pub(crate) struct KindStyle {
    pub(crate) label: &'static str,
    pub(crate) glyph: &'static str,
    pub(crate) underline: Underline,
    pub(crate) thickness: f32,
    hue: Hex3,
}

/// (light, dark) as (line, tint, ink) sRGB hex.
type Hex3 = ([u32; 3], [u32; 3]);

// Measured values: design/design-notes.md §3, "Annotation kinds" table (OKLCH hues 240, 158, 30,
// 62, 330; the hex there is their sRGB conversion).
const AZURE: Hex3 = (
    [0x007cbd, 0xddf0fe, 0x004776],
    [0x5cb4ef, 0x0f293a, 0x9ed5fd],
);
const GREEN: Hex3 = (
    [0x048b56, 0xdbf4e4, 0x004b2a],
    [0x61c28e, 0x142c1f, 0x9be0b7],
);
const VERMILION: Hex3 = (
    [0xda4433, 0xffe6e2, 0x8d1c11],
    [0xf87966, 0x3b1c17, 0xfebbaf],
);
const AMBER: Hex3 = (
    [0xd27908, 0xfee9d0, 0x713a00],
    [0xeea753, 0x37240e, 0xf9cb92],
);
const PLUM: Hex3 = (
    [0xa53d9f, 0xf9e6f7, 0x6b1f68],
    [0xdc82d4, 0x351c33, 0xf0bfea],
);

// Two relations between notes have a hue of their own (DESIGN.md §3.2, "Relation hues").
const TEAL: Hex3 = (
    [0x015a66, 0xddf1f5, 0x004046],
    [0x71d9eb, 0x0e2b2f, 0x9adfe7],
);
const INDIGO: Hex3 = (
    [0x6148d1, 0xe9e9fe, 0x3a2786],
    [0x8d82f8, 0x242142, 0xc4c4fd],
);

fn hsla(hex: u32) -> Hsla {
    gpui::rgb(hex).into()
}

/// Agrees between two notes (`--r-agrees`): never a comment, a status or a button.
pub(crate) fn agrees() -> Hue {
    hue_of(&TEAL)
}

/// Same question in two notes (`--r-asks`): never a comment, a status or a button.
pub(crate) fn asks() -> Hue {
    hue_of(&INDIGO)
}

/// The colours for the window's current look. Under Paper mode's ink every hue is black on
/// white (line and ink black, tint white): the label, glyph and line style already tell the
/// kinds apart, so colour carries nothing there.
fn hue_of(hex: &Hex3) -> Hue {
    if crate::design::paper::ink() && !crate::theme::dark() {
        let black: Hsla = gpui::rgb(0x000000).into();
        return Hue {
            line: black,
            tint: gpui::rgb(0xffffff).into(),
            ink: black,
        };
    }
    let h = if crate::theme::dark() { hex.1 } else { hex.0 };
    Hue {
        line: hsla(h[0]),
        tint: hsla(h[1]),
        ink: hsla(h[2]),
    }
}

impl KindStyle {
    /// The hue for the window's current look.
    pub(crate) fn hue(&self) -> Hue {
        hue_of(&self.hue)
    }
}

/// The style of `kind`. Questions, evidence gaps and ambiguity share the
/// question glyph and a solid azure underline (DESIGN.md, "Underline
/// styles": solid, 1.5, azure line), so the reader's presence is in the
/// text at rest like every other kind (PO-FINDINGS 82).
pub(crate) fn style(kind: Kind) -> KindStyle {
    let s = |label, glyph, underline, thickness, hue| KindStyle {
        label,
        glyph,
        underline,
        thickness,
        hue,
    };
    match kind {
        Kind::Counterpoint => s(
            "Counterpoint",
            "kind-counterpoint",
            Underline::Solid,
            2.,
            AZURE,
        ),
        Kind::Steelman => s(
            "Strongest opposing view",
            "diamond",
            Underline::Dotted,
            2.5,
            GREEN,
        ),
        Kind::Fallacy => s("Fallacy", "kind-fallacy", Underline::Wavy, 1.5, VERMILION),
        Kind::Assumption => s(
            "Unstated assumption",
            "kind-assumption",
            Underline::Dashed,
            2.,
            AMBER,
        ),
        Kind::Contradiction => s(
            "Contradicts an earlier note",
            "kind-contradiction",
            Underline::Double,
            1.5,
            PLUM,
        ),
        Kind::EvidenceGap => s(
            "Evidence gap",
            "circle-question",
            Underline::Solid,
            1.5,
            AZURE,
        ),
        Kind::Ambiguity => s("Ambiguity", "circle-question", Underline::Solid, 1.5, AZURE),
        Kind::Highlight => s("Highlight", "pen-line", Underline::Solid, 1.5, AMBER),
        Kind::Comment => s("Your note", "pen-line", Underline::Solid, 2., AMBER),
        _ => s("Question", "circle-question", Underline::Solid, 1.5, AZURE),
    }
}

/// `hasty_generalisation` as "Hasty generalisation".
pub(crate) fn humanise(name: &str) -> String {
    let spaced = name.replace(['_', '-'], " ");
    let mut c = spaced.trim().chars();
    c.next()
        .map_or_else(String::new, |f| f.to_uppercase().chain(c).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_humanised() {
        assert_eq!(humanise("hasty_generalisation"), "Hasty generalisation");
        assert_eq!(humanise("ad_hominem"), "Ad hominem");
        assert_eq!(humanise(""), "");
    }

    #[test]
    fn five_hues_five_looks() {
        let k = [
            Kind::Counterpoint,
            Kind::Steelman,
            Kind::Fallacy,
            Kind::Assumption,
            Kind::Contradiction,
        ];
        let mut seen: Vec<_> = k.iter().map(|k| style(*k).underline).collect();
        seen.dedup();
        assert_eq!(seen.len(), 5);
    }

    /// DESIGN.md §12: a relation's line reads on the page as a mark (3:1), and its sign on its
    /// tile as text (4.5:1), in both looks.
    #[test]
    fn relation_hues_read_on_the_page_and_on_their_tile() {
        use crate::theme::contrast;
        for (name, hex) in [("disagrees", PLUM), ("agrees", TEAL), ("asks", INDIGO)] {
            let paper = crate::delu_theme::Token::Paper;
            let (light, dark) = (
                crate::delu_theme::light(paper),
                crate::delu_theme::dark(paper),
            );
            for (h, page) in [(hex.0, light), (hex.1, dark)] {
                let [line, tint, ink] = h.map(hsla);
                assert!(contrast(line, page) >= 3., "{name} line on the page");
                assert!(contrast(ink, tint) >= 4.5, "{name} sign on its tile");
            }
        }
    }

    #[test]
    fn every_underlined_kind_has_a_visible_underline() {
        for k in [
            Kind::Counterpoint,
            Kind::Steelman,
            Kind::Fallacy,
            Kind::Assumption,
            Kind::Contradiction,
        ] {
            assert!(style(k).thickness >= 1.5, "{k:?} underline too thin");
        }
    }

    #[test]
    fn question_kinds_carry_the_solid_azure_underline() {
        // DESIGN.md "Underline styles": Question, evidence gap and
        // ambiguity are solid 1.5 in the azure line (PO-FINDINGS 82).
        for k in [Kind::Question, Kind::EvidenceGap, Kind::Ambiguity] {
            assert_eq!(style(k).underline, Underline::Solid);
            assert_eq!(style(k).thickness, 1.5);
            assert_eq!(style(k).glyph, "circle-question");
        }
    }
}
