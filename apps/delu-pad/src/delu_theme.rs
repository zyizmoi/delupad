//! Delupad's "paper & ink" palette (design/design-notes.md, section 3).
//!
//! Tokens are authored in OKLCH, as in the design notes, and converted to sRGB
//! here; each carries a light and a dark value. The hue stays fixed between the
//! themes, only lightness and chroma move. Surfaces are opaque: no pure black or
//! white, no translucency.
//!
//! `color(token)` gives the colour for the current look (`theme::dark()`).
//! `dark_of` maps a light token colour that older code authored as a hex value
//! to its exact dark counterpart, so `theme::adapt` keeps the palette exact.

// The whole token table is kept, ahead of the components that will use each token (as design/mod.rs does).

use gpui::{Hsla, Rgba};
use std::sync::LazyLock;

/// A colour in OKLCH: lightness 0..1, chroma, hue in degrees.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Oklch {
    /// Perceptual lightness, 0 (black) to 1 (white).
    pub l: f32,
    /// Chroma, 0 for grey.
    pub c: f32,
    /// Hue angle in degrees.
    pub h: f32,
}

impl Oklch {
    /// An OKLCH colour from the percentages the design notes use (`91%` is `0.91`).
    pub const fn pct(l_percent: f32, c: f32, h: f32) -> Self {
        Self {
            l: l_percent / 100.,
            c,
            h,
        }
    }

    /// The sRGB colour, clipped to the gamut. Reuses the OKLab matrices of `theme`.
    ///
    /// ```ignore
    /// let paper = Oklch::pct(97.5, 0.008, 85.).to_hsla(); // #f9f6f1
    /// ```
    pub fn to_hsla(self) -> Hsla {
        let rad = self.h.to_radians();
        crate::theme::srgb(self.l, self.c * rad.cos(), self.c * rad.sin(), 1.)
    }

    /// The same colour as 8-bit sRGB (for comparing with the hex values in the notes).
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "test-only: the colour tests compare Oklch against hex values"
        )
    )]
    pub fn to_rgb8(self) -> [u8; 3] {
        let Rgba { r, g, b, .. } = Rgba::from(self.to_hsla());
        [r, g, b].map(|v| (v * 255.).round() as u8)
    }
}

/// The design tokens (`--paper`, `--ink` and so on in the notes).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Token {
    /// Editor surface.
    Paper,
    /// Sidebar and status strips.
    Paper2,
    /// Hover, selected row, wikilink chip.
    Paper3,
    /// Callouts, quoted earlier notes, code.
    Well,
    /// Popovers, open note, inputs.
    Raised,
    /// Hairline dividers.
    Rule,
    /// Borders of buttons and popovers.
    Rule2,
    /// Borders that identify a control.
    Rule3,
    /// Text and the primary button fill.
    Ink,
    /// Secondary text.
    Ink2,
    /// Meta text, icons, placeholders.
    Ink3,
    /// Disabled and decorative only.
    Ink4,
    /// The brand highlighter (pear).
    Hl,
    /// Highlighter border and hover.
    HlEdge,
    /// The writer's highlight fill in text.
    HlMark,
    /// Text on the highlighter.
    HlInk,
    /// Text caret.
    Caret,
    /// Focus ring.
    Focus,
    /// Text selection and a selected block: neutral, never pear (pear means "already highlighted").
    Sel,
}

impl Token {
    /// Every token, in table order (the converted colour table is built from it).
    pub const ALL: [Token; 19] = [
        Token::Paper,
        Token::Paper2,
        Token::Paper3,
        Token::Well,
        Token::Raised,
        Token::Rule,
        Token::Rule2,
        Token::Rule3,
        Token::Ink,
        Token::Ink2,
        Token::Ink3,
        Token::Ink4,
        Token::Hl,
        Token::HlEdge,
        Token::HlMark,
        Token::HlInk,
        Token::Caret,
        Token::Focus,
        Token::Sel,
    ];

    /// The (light, dark) OKLCH values, copied from the notes' token table.
    pub const fn oklch(self) -> (Oklch, Oklch) {
        use Oklch as O;
        match self {
            Token::Paper => (O::pct(97.5, 0.008, 85.), O::pct(18.5, 0.008, 80.)),
            Token::Paper2 => (O::pct(95., 0.010, 85.), O::pct(15.5, 0.008, 80.)),
            Token::Paper3 => (O::pct(91.6, 0.013, 85.), O::pct(28.5, 0.010, 80.)),
            Token::Well => (O::pct(95., 0.010, 85.), O::pct(22.5, 0.010, 80.)),
            Token::Raised => (O::pct(99., 0.005, 85.), O::pct(22.5, 0.010, 80.)),
            Token::Rule => (O::pct(89., 0.012, 85.), O::pct(26.5, 0.010, 80.)),
            Token::Rule2 => (O::pct(80., 0.014, 85.), O::pct(36., 0.012, 80.)),
            Token::Rule3 => (O::pct(62.5, 0.014, 82.), O::pct(52., 0.012, 80.)),
            Token::Ink => (O::pct(21., 0.012, 70.), O::pct(93., 0.008, 85.)),
            Token::Ink2 => (O::pct(37., 0.012, 70.), O::pct(80., 0.008, 85.)),
            Token::Ink3 => (O::pct(49.5, 0.012, 75.), O::pct(66., 0.010, 85.)),
            Token::Ink4 => (O::pct(68., 0.012, 80.), O::pct(48., 0.010, 85.)),
            Token::Hl => (O::pct(91., 0.17, 108.), O::pct(88., 0.16, 108.)),
            Token::HlEdge => (O::pct(80., 0.17, 108.), O::pct(88., 0.16, 108.)),
            Token::HlMark => (O::pct(92.5, 0.14, 106.), O::pct(44., 0.095, 108.)),
            Token::HlInk => (O::pct(27., 0.05, 108.), O::pct(24., 0.05, 108.)),
            Token::Caret => (O::pct(21., 0.012, 70.), O::pct(88., 0.16, 108.)),
            Token::Focus => (O::pct(21., 0.012, 70.), O::pct(88., 0.16, 108.)),
            Token::Sel => (O::pct(86., 0.022, 85.), O::pct(35., 0.018, 80.)),
        }
    }
}
/// The token in the Paper mode ink set: black on white,
/// surfaces parted by rules not tints, secondary text black too (e-ink greys dither), one grey
/// for meta. Measured colours, cited to the spec's contrast table; the tests compute the
/// ratios from these values.
pub fn paper(t: Token) -> Hsla {
    let hex = match t {
        Token::Paper | Token::Paper2 | Token::Well | Token::Raised | Token::HlInk => 0xffffff,
        Token::Paper3 => 0xececec,
        Token::Ink
        | Token::Ink2
        | Token::Rule3
        | Token::Caret
        | Token::Focus
        | Token::Hl
        | Token::HlEdge => 0x000000,
        Token::Ink3 => 0x555555,
        Token::Ink4 | Token::Rule2 => 0x767676,
        Token::Rule => 0x999999,
        Token::Sel => 0xbdbdbd,
        Token::HlMark => 0xe0e0e0,
    };
    gpui::rgb(hex).into()
}

/// The token in the black dark style (paper-mode spec section 9.5): the two page surfaces
/// pure black, every other token its warm dark value (elevation still reads as a lighter
/// surface, and fills that scroll with text stay grey on purpose).
pub fn black(t: Token) -> Hsla {
    match t {
        Token::Paper | Token::Paper2 => gpui::rgb(0x000000).into(),
        _ => dark(t),
    }
}

/// The token `color` draws: Paper mode's ink (paper in the light look, black in the dark
/// one) over the black dark style over the look's own value.
fn pick(is_dark: bool, ink: bool, black_style: bool, t: Token) -> Hsla {
    if ink && !is_dark {
        paper(t)
    } else if is_dark {
        if (ink || black_style) && matches!(t, Token::Paper | Token::Paper2) {
            black(t)
        } else {
            dark(t)
        }
    } else {
        light(t)
    }
}

/// Every token's light and dark colour, converted from OKLCH once rather than on every paint
/// (A06-13). Indexed like [`Token::ALL`].
static CONVERTED: std::sync::LazyLock<Vec<(Hsla, Hsla)>> = std::sync::LazyLock::new(|| {
    Token::ALL
        .iter()
        .map(|t| {
            let (l, d) = t.oklch();
            (l.to_hsla(), d.to_hsla())
        })
        .collect()
});

fn converted(t: Token) -> (Hsla, Hsla) {
    Token::ALL
        .iter()
        .position(|x| *x == t)
        .and_then(|i| CONVERTED.get(i).copied())
        .unwrap_or_else(|| {
            let (l, d) = t.oklch();
            (l.to_hsla(), d.to_hsla())
        })
}

/// The token in the light look.
pub fn light(t: Token) -> Hsla {
    converted(t).0
}
/// The token in the dark look.
pub fn dark(t: Token) -> Hsla {
    converted(t).1
}
/// The token in the look the window draws (`theme::dark()`): the paper ink set under Paper
/// mode, black page surfaces under the black dark style.
pub fn color(t: Token) -> Hsla {
    pick(
        crate::theme::dark(),
        crate::design::paper::ink(),
        crate::theme::black_dark(),
        t,
    )
}

/// The link colour: an olive on the highlighter's hue (OKLCH 42% 0.11 108 in the light look, so it
/// reads as a link beside ink), the highlighter itself in the dark look. Paper mode: black
/// (links are told apart by their underline there, never by colour alone).
pub fn link() -> Hsla {
    if crate::design::paper::ink() && !crate::theme::dark() {
        paper(Token::Ink)
    } else if crate::theme::dark() {
        dark(Token::Hl)
    } else {
        Oklch::pct(42., 0.11, 108.).to_hsla()
    }
}

/// `t` at opacity `a`.
pub fn alpha(t: Token, a: f32) -> Hsla {
    let mut c = color(t);
    c.a = a;
    c
}

/// Tokens whose light value identifies them (the others share a light value with one of these).
const MAPPED: [Token; 14] = [
    Token::Paper,
    Token::Paper2,
    Token::Paper3,
    Token::Raised,
    Token::Rule,
    Token::Rule2,
    Token::Rule3,
    Token::Ink,
    Token::Ink2,
    Token::Ink3,
    Token::Ink4,
    Token::Hl,
    Token::HlEdge,
    Token::HlMark,
];

static PAIRS: LazyLock<Vec<(Rgba, Hsla)>> = LazyLock::new(|| {
    MAPPED
        .iter()
        .map(|t| (Rgba::from(light(*t)), dark(*t)))
        .collect()
});

/// The dark counterpart of `c` when `c` is a light token colour (to within one 8-bit step,
/// since older code writes them as hex); its opacity is kept. `None` for any other colour.
pub fn dark_of(c: Hsla) -> Option<Hsla> {
    const EPS: f32 = 1.5 / 255.;
    let x = Rgba::from(c);
    PAIRS
        .iter()
        .find(|(l, _)| {
            (l.r - x.r).abs() < EPS && (l.g - x.g).abs() < EPS && (l.b - x.b).abs() < EPS
        })
        .map(|(_, d)| Hsla { a: c.a, ..*d })
}

static PAPER_PAIRS: LazyLock<Vec<(Rgba, Hsla)>> = LazyLock::new(|| {
    MAPPED
        .iter()
        .map(|t| (Rgba::from(light(*t)), paper(*t)))
        .collect()
});

/// The paper-ink counterpart of `c` when `c` is a light token colour; its opacity is kept.
/// `None` for any other colour (the caller then judges by lightness, `theme::adapt`).
pub fn paper_of(c: Hsla) -> Option<Hsla> {
    const EPS: f32 = 1.5 / 255.;
    let x = Rgba::from(c);
    PAPER_PAIRS
        .iter()
        .find(|(l, _)| {
            (l.r - x.r).abs() < EPS && (l.g - x.g).abs() < EPS && (l.b - x.b).abs() < EPS
        })
        .map(|(_, d)| Hsla { a: c.a, ..*d })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The sRGB hex values from the notes' token table: (token, light, dark).
    const HEX: [(Token, u32, u32); 17] = [
        (Token::Paper, 0xf9f6f1, 0x15120f),
        (Token::Paper2, 0xf1eee7, 0x0e0c08),
        (Token::Paper3, 0xe7e3da, 0x2d2a25),
        (Token::Well, 0xf1eee7, 0x1e1b17),
        (Token::Raised, 0xfdfcf8, 0x1e1b17),
        (Token::Rule, 0xdedad2, 0x282520),
        (Token::Rule2, 0xc2bdb4, 0x403d36),
        (Token::Rule3, 0x8c877e, 0x6d6861),
        (Token::Ink, 0x1c1712, 0xeae7e2),
        (Token::Ink2, 0x443f39, 0xc0bdb8),
        (Token::Ink3, 0x66615a, 0x95928b),
        (Token::Ink4, 0x9c9890, 0x605d57),
        (Token::Hl, 0xede94e, 0xe2df50),
        (Token::HlEdge, 0xc9c510, 0xe2df50),
        (Token::HlMark, 0xf3ec76, 0x585600),
        (Token::HlInk, 0x292807, 0x222101),
        (Token::Sel, 0xd8d0c1, 0x403a30),
    ];

    fn rgb8(hex: u32) -> [i32; 3] {
        [
            (hex >> 16) as i32 & 255,
            (hex >> 8) as i32 & 255,
            hex as i32 & 255,
        ]
    }

    #[test]
    fn oklch_matches_the_published_hex() {
        for (t, l, d) in HEX {
            let (ol, od) = t.oklch();
            for (got, want) in [(ol.to_rgb8(), l), (od.to_rgb8(), d)] {
                let w = rgb8(want);
                assert!(
                    got.iter()
                        .zip(w)
                        .all(|(g, w)| (i32::from(*g) - w).abs() <= 2),
                    "{t:?}: {got:?} vs {want:06x}"
                );
            }
        }
    }

    #[test]
    fn light_tokens_map_to_their_dark_values() {
        for t in MAPPED {
            let d = dark_of(light(t)).expect("mapped");
            assert_eq!(Rgba::from(d), Rgba::from(dark(t)), "{t:?}");
        }
        assert!(dark_of(gpui::rgb(0x3a85f7).into()).is_none());
        let mut faded = light(Token::Ink);
        faded.a = 0.4;
        assert_eq!(dark_of(faded).map(|c| c.a), Some(0.4));
    }
    /// F7: a closed contradiction's citation is mono 11 `--ink-3` on `--well`. The published
    /// tokens clear AA without a fade (light 5.30:1, dark 5.52:1); a 0.9 group fade dropped
    /// light to 4.32:1. The card no longer dims; this test pins the token floor.
    #[test]
    fn ink3_on_well_passes_aa_without_a_fade() {
        fn luminance(hex: u32) -> f64 {
            let channel = |shift: u32| {
                let c = f64::from((hex >> shift) & 255) / 255.;
                if c <= 0.04045 {
                    c / 12.92
                } else {
                    ((c + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0)
        }
        let ratio = |fg: u32, bg: u32| {
            let (a, b) = (luminance(fg), luminance(bg));
            (a.max(b) + 0.05) / (a.min(b) + 0.05)
        };
        let light = ratio(0x66615a, 0xf1eee7);
        let dark = ratio(0x95928b, 0x1e1b17);
        assert!((light - 5.30).abs() < 0.01, "light: {light}");
        assert!((dark - 5.52).abs() < 0.01, "dark: {dark}");
        assert!(light >= 4.5 && dark >= 4.5);
    }

    /// F10 (desktop audit, DESIGN §12): secondary text (`--ink-2`, `--ink-3`: timestamps,
    /// "Show all", the status bar, captions) clears WCAG AA 4.5:1 on every surface it sits
    /// on, in both looks. `--ink-4` (2.8:1 dark) is for disabled marks only.
    #[test]
    fn secondary_text_clears_aa_on_every_surface() {
        fn luminance(hex: u32) -> f64 {
            let channel = |shift: u32| {
                let c = f64::from((hex >> shift) & 255) / 255.;
                if c <= 0.04045 {
                    c / 12.92
                } else {
                    ((c + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0)
        }
        let ratio = |fg: u32, bg: u32| {
            let (a, b) = (luminance(fg), luminance(bg));
            (a.max(b) + 0.05) / (a.min(b) + 0.05)
        };
        // (surface light, surface dark) for Paper, Paper2, Paper3, Raised.
        let surfaces = [
            (0xf9f6f1, 0x15120f),
            (0xf1eee7, 0x0e0c08),
            (0xe7e3da, 0x2d2a25),
            (0xfdfcf8, 0x1e1b17),
        ];
        for (bg_l, bg_d) in surfaces {
            for (fg_l, fg_d, name) in [(0x443f39, 0xc0bdb8, "ink-2"), (0x66615a, 0x95928b, "ink-3")]
            {
                let l = ratio(fg_l, bg_l);
                let d = ratio(fg_d, bg_d);
                assert!(l >= 4.5, "{name} light {l:.2} on {bg_l:06x}");
                assert!(d >= 4.5, "{name} dark {d:.2} on {bg_d:06x}");
            }
        }
        assert!(
            ratio(0xc0bdb8, 0x15120f) >= 7.0,
            "ink-2 dark on paper keeps the 7:1 target"
        );
    }

    #[test]
    fn all_lists_every_token_once() {
        let mut v = Token::ALL.to_vec();
        v.dedup();
        assert_eq!(v.len(), 19);
    }

    /// The paper set's published values (spec section 4), every token.
    const PAPER_HEX: [(Token, u32); 19] = [
        (Token::Paper, 0xffffff),
        (Token::Paper2, 0xffffff),
        (Token::Paper3, 0xececec),
        (Token::Well, 0xffffff),
        (Token::Raised, 0xffffff),
        (Token::Rule, 0x999999),
        (Token::Rule2, 0x767676),
        (Token::Rule3, 0x000000),
        (Token::Ink, 0x000000),
        (Token::Ink2, 0x000000),
        (Token::Ink3, 0x555555),
        (Token::Ink4, 0x767676),
        (Token::Hl, 0x000000),
        (Token::HlEdge, 0x000000),
        (Token::HlMark, 0xe0e0e0),
        (Token::HlInk, 0xffffff),
        (Token::Caret, 0x000000),
        (Token::Focus, 0x000000),
        (Token::Sel, 0xbdbdbd),
    ];

    fn hex_of(c: Hsla) -> u32 {
        let Rgba { r, g, b, .. } = Rgba::from(c);
        let q = |v: f32| (v * 255.).round() as u32;
        (q(r) << 16) | (q(g) << 8) | q(b)
    }

    #[test]
    fn the_paper_set_is_the_published_table() {
        for (t, want) in PAPER_HEX {
            assert_eq!(hex_of(paper(t)), want, "{t:?}");
        }
    }

    /// The paper set against DESIGN section 12's targets, computed from the values above
    /// (not trusted from the spec's table): text 4.5:1, the edge that identifies a control
    /// 3:1 (spec section 4).
    #[test]
    fn the_paper_set_clears_contrast() {
        fn luminance(hex: u32) -> f64 {
            let channel = |shift: u32| {
                let c = f64::from((hex >> shift) & 255) / 255.;
                if c <= 0.04045 {
                    c / 12.92
                } else {
                    ((c + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0)
        }
        let ratio = |fg: Token, bg: Token| {
            let (a, b) = (luminance(hex_of(paper(fg))), luminance(hex_of(paper(bg))));
            (a.max(b) + 0.05) / (a.min(b) + 0.05)
        };
        for fg in [Token::Ink, Token::Ink2, Token::Ink3, Token::Ink4] {
            assert!(ratio(fg, Token::Paper) >= 4.5, "{fg:?} on paper");
        }
        assert!(ratio(Token::Ink3, Token::Paper3) >= 4.5, "ink3 on paper3");
        assert!(ratio(Token::Ink, Token::Paper3) >= 4.5, "ink on paper3");
        assert!(ratio(Token::Ink, Token::Sel) >= 4.5, "ink on the selection");
        assert!(
            ratio(Token::Ink, Token::HlMark) >= 4.5,
            "ink on the highlight"
        );
        assert!(
            ratio(Token::HlInk, Token::Hl) >= 4.5,
            "ink on the highlighter fill"
        );
        for fg in [Token::Rule3, Token::Rule2, Token::Caret, Token::Focus] {
            assert!(ratio(fg, Token::Paper) >= 3.0, "{fg:?} identifying edge");
        }
    }

    #[test]
    fn converted_tokens_match_a_fresh_conversion() {
        for t in Token::ALL {
            let (l, d) = t.oklch();
            assert_eq!(Rgba::from(light(t)), Rgba::from(l.to_hsla()), "{t:?}");
            assert_eq!(Rgba::from(dark(t)), Rgba::from(d.to_hsla()), "{t:?}");
        }
    }

    #[test]
    fn pick_uses_paper_only_in_the_light_look_under_ink() {
        assert_eq!(
            Rgba::from(pick(false, true, false, Token::Paper)),
            Rgba::from(paper(Token::Paper))
        );
        assert_eq!(
            Rgba::from(pick(false, false, false, Token::Paper)),
            Rgba::from(light(Token::Paper))
        );
        assert_eq!(
            Rgba::from(pick(true, false, false, Token::Paper)),
            Rgba::from(dark(Token::Paper))
        );
        // The black dark style and Paper ink in the dark look both turn only the two page
        // surfaces black; every other token keeps its warm dark value.
        for ink in [false, true] {
            for style in [false, true] {
                let want_black = ink || style;
                for t in Token::ALL {
                    let want = if want_black && matches!(t, Token::Paper | Token::Paper2) {
                        black(t)
                    } else {
                        dark(t)
                    };
                    assert_eq!(
                        Rgba::from(pick(true, ink, style, t)),
                        Rgba::from(want),
                        "{t:?} ink={ink} style={style}"
                    );
                }
            }
        }
        // Black changes only Paper and Paper2.
        for t in Token::ALL {
            if !matches!(t, Token::Paper | Token::Paper2) {
                assert_eq!(Rgba::from(black(t)), Rgba::from(dark(t)), "{t:?}");
            }
        }
    }

    /// Section 9.5's contrast table, computed: every text ink on pure black clears AA, and
    /// the identifying edge clears 3:1 (today's warm-dark values on `#15120f` in brackets in
    /// the spec; each black ratio is at least today's).
    #[test]
    fn the_black_set_clears_contrast_on_black() {
        fn luminance(hex: u32) -> f64 {
            let channel = |shift: u32| {
                let c = f64::from((hex >> shift) & 255) / 255.;
                if c <= 0.04045 {
                    c / 12.92
                } else {
                    ((c + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0)
        }
        fn lum(c: Hsla) -> f64 {
            let Rgba { r, g, b, .. } = Rgba::from(c);
            let q = |v: f32| (v * 255.).round() as u32;
            luminance((q(r) << 16) | (q(g) << 8) | q(b))
        }
        let on_black = |fg: Hsla| {
            let l = lum(fg);
            (l + 0.05) / 0.05
        };
        for fg in [Token::Ink, Token::Ink2, Token::Ink3] {
            assert!(on_black(dark(fg)) >= 4.5, "{fg:?} on black");
        }
        assert!(on_black(dark(Token::Rule3)) >= 3.0, "rule3 on black");
        assert!(on_black(dark(Token::Caret)) >= 3.0, "caret (pear) on black");
        let ratio = |fg: Hsla, bg: Hsla| {
            let (a, b) = (lum(fg), lum(bg));
            (a.max(b) + 0.05) / (a.min(b) + 0.05)
        };
        assert!(
            ratio(dark(Token::Ink), dark(Token::Sel)) >= 4.5,
            "ink on sel"
        );
        assert!(
            ratio(dark(Token::Ink), dark(Token::HlMark)) >= 4.5,
            "ink on the highlight fill"
        );
    }

    /// Palette search text in the light look, computed (beta.2 QA 14): typed text
    /// is Ink and the placeholder the Ink3 placeholder ink, both on the palette's
    /// Raised surface; both clear AA (Ink4, the disabled ink, measured 2.8:1).
    #[test]
    fn palette_search_text_clears_aa_in_light() {
        fn luminance(hex: u32) -> f64 {
            let channel = |shift: u32| {
                let c = f64::from((hex >> shift) & 255) / 255.;
                if c <= 0.04045 {
                    c / 12.92
                } else {
                    ((c + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0)
        }
        fn lum(c: Hsla) -> f64 {
            let Rgba { r, g, b, .. } = Rgba::from(c);
            let q = |v: f32| (v * 255.).round() as u32;
            luminance((q(r) << 16) | (q(g) << 8) | q(b))
        }
        let ratio = |fg: Token, bg: Token| {
            let (a, b) = (lum(light(fg)), lum(light(bg)));
            (a.max(b) + 0.05) / (a.min(b) + 0.05)
        };
        assert!(
            ratio(Token::Ink, Token::Raised) >= 4.5,
            "typed search text (Ink) on Raised"
        );
        assert!(
            ratio(Token::Ink3, Token::Raised) >= 4.5,
            "search placeholder (Ink3) on Raised"
        );
    }

    /// The chosen row of a menu or the palette is `--paper-3` on `--raised`: Enter runs it, so it
    /// is told apart in both looks (the dark one was 1.04 to 1).
    #[test]
    fn the_chosen_row_shows_on_a_raised_surface() {
        let lum = |c: Hsla| {
            let Rgba { r, g, b, .. } = Rgba::from(c);
            let ch = |v: f32| {
                if v <= 0.04045 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * ch(r) + 0.7152 * ch(g) + 0.0722 * ch(b)
        };
        for look in [light, dark] {
            let (a, b) = (lum(look(Token::Paper3)), lum(look(Token::Raised)));
            let ratio = (a.max(b) + 0.05) / (a.min(b) + 0.05);
            assert!(ratio >= 1.19, "{ratio:.2}");
        }
    }

    #[test]
    fn paper_of_maps_light_tokens_and_keeps_alpha() {
        for t in MAPPED {
            let p = paper_of(light(t)).expect("mapped");
            assert_eq!(Rgba::from(p), Rgba::from(paper(t)), "{t:?}");
        }
        let mut faded = light(Token::Ink);
        faded.a = 0.4;
        assert_eq!(paper_of(faded).map(|c| c.a), Some(0.4));
        assert!(paper_of(gpui::rgb(0x3a85f7).into()).is_none());
    }
}
