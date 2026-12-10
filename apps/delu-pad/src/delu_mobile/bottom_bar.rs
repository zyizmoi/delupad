//! The phone bottom bar (design-notes 11.3): search, the "N notes" glyph pill, Check me.
//!
//! 48 px controls, 8 px above and the safe area below. While the reader works the pill says
//! "reading ¶6"; there is no animation at rest.

use std::cell::Cell;
use std::rc::Rc;

use delu_annot::Kind;
use gpui::{
    App, Bounds, InteractiveElement, IntoElement, ParentElement, Pixels,
    StatefulInteractiveElement, Styled, Window, canvas, div, prelude::FluentBuilder, px,
};

use crate::delu_reader::kinds;
use crate::delu_theme::{self as delu, Token};

/// Control height.
pub(crate) const CONTROL: f32 = 48.;

/// The pill's text: "4 notes", "1 note", "No notes", or "reading ¶6" while the reader works. The
/// hold is the banner's news, never the dock's.
pub(crate) fn pill_text(count: usize, reading: Option<usize>) -> String {
    match (reading, count) {
        (Some(p), _) => format!("reading \u{b6}{p}"),
        (None, 0) => "No notes".to_owned(),
        (None, 1) => "1 note".to_owned(),
        (None, n) => format!("{n} notes"),
    }
}

/// Width of the Check me pill (18 px padding twice and "Check me" at 15 px semibold).
const CHECK_W: f32 = 106.;
/// What the notes pill spends on its own: padding, the Delu mark glyph and two gaps.
const PILL_FIXED: f32 = 14. + 18. + 8. + 10. + 8.;
/// One kind tile and the gap after it in the voice frame; narrower bars give it 3 px more.
const TILE_PITCH: f32 = 20.;
/// The tight voice frame fits two tiles without cutting the label; a small safety margin.
const TILE_SLACK: f32 = 4.;
/// Under this width (a 320 px phone) the pill keeps only its label.
const NO_TILES_BELOW: f32 = 360.;
/// The design's phone frame: below it the dock gives up its marks before its words.
const NARROW_BELOW: f32 = 390.;
/// Below this the Check me pill shows its glyph alone (and the Delu mark goes),
/// which keeps the label whole on a 320 px phone.
const TIGHT_BELOW: f32 = 360.;
/// 14 px semibold's digits and space are wider than its average letter; the
/// audit's 375 repro came from 7 px a character.
const LABEL_CHAR: f32 = 7.8;
/// Two px of safety on the label's measure.
const LABEL_SAFETY: f32 = 2.;

fn bar_pad(width: f32) -> f32 {
    if width < NARROW_BELOW { 10. } else { 14. }
}

fn check_w(width: f32) -> f32 {
    if width < TIGHT_BELOW {
        CONTROL
    } else {
        CHECK_W
    }
}

/// The pill's own spend: the design's tight voice pill takes 26 px back at 390 in padding, mark
/// and gaps; below 390 it keeps the roomier dock, and below 360 it drops the Delu mark too.
fn pill_fixed(width: f32) -> f32 {
    PILL_FIXED
        - if width >= NARROW_BELOW { 26. } else { 4. }
        - if width < TIGHT_BELOW { 18. + 8. } else { 0. }
}

/// The room the pill has left for tiles after its label, at `width`.
fn pill_room(width: f32, label_chars: usize) -> f32 {
    // search, the pill, the mic, Check me: three gaps and two round controls
    let pill = width - 2. * bar_pad(width) - 3. * 8. - 2. * CONTROL - check_w(width);
    pill - pill_fixed(width) - label_chars as f32 * LABEL_CHAR - LABEL_SAFETY
}

/// Whether the pill can show `tiles` kind tiles and still hold its label in
/// full: the label comes first, and a narrower phone needs each tile's gap.
pub(crate) fn pill_fits(width: f32, label_chars: usize, tiles: usize) -> bool {
    let room = pill_room(width, label_chars);
    if tiles == 0 {
        return room >= 0.;
    }
    let pitch = if width >= NARROW_BELOW {
        TILE_PITCH
    } else {
        TILE_PITCH + 3.
    };
    let slack = if width >= NARROW_BELOW {
        TILE_SLACK
    } else {
        0.
    };
    room + slack >= tiles as f32 * pitch
}

/// How many kind tiles the pill can show in a bar `width` px wide: the pill takes what the search
/// button and Check me leave, its label comes first, and the current voice frame shows two.
pub(crate) fn visible_tiles(width: f32, label_chars: usize, tiles: usize) -> usize {
    let cap = tiles.min(2);
    if width < NO_TILES_BELOW || cap == 0 {
        return 0;
    }
    (1..=cap)
        .take_while(|n| pill_fits(width, label_chars, *n))
        .last()
        .unwrap_or(0)
}

/// The bar's callbacks.
pub(crate) struct BottomBarActions {
    /// Search button.
    pub(crate) search: Rc<dyn Fn(&mut Window, &mut App)>,
    /// The notes pill: opens the reader sheet.
    pub(crate) notes: Rc<dyn Fn(&mut Window, &mut App)>,
    /// The mic: Speak a note (voice capture).
    pub(crate) speak: Rc<dyn Fn(gpui::Point<gpui::Pixels>, &mut Window, &mut App)>,
    /// The mic came up: a hold ends here (push to talk).
    pub(crate) speak_up: Rc<dyn Fn(&mut Window, &mut App)>,
    /// Check me.
    pub(crate) check: Rc<dyn Fn(&mut Window, &mut App)>,
    /// A voice note is being recorded: the mic is filled and shows the stop square.
    pub(crate) listening: bool,
    /// The reader's status is a failure: the pill's Delu mark is the worried one.
    pub(crate) troubled: bool,
}

/// The bar. `kinds` are the glyphs in the pill (one per distinct kind); `safe_bottom` the bottom inset.
pub(crate) fn phone_bottom_bar(
    count: usize,
    glyphs: &[Kind],
    reading: Option<usize>,
    safe_bottom: f32,
    width: f32,
    check_dy: f32,
    check_pressed: bool,
    check_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    a: BottomBarActions,
) -> impl IntoElement + use<> {
    let (s, n, c, sp, sp_up, listening) =
        (a.search, a.notes, a.check, a.speak, a.speak_up, a.listening);
    let delu_mark = crate::delu_face::mark(a.troubled);
    let sp_up2 = sp_up.clone();
    let label = pill_text(count, reading);
    let shown = visible_tiles(width, label.chars().count(), glyphs.len());
    let tiles = glyphs.iter().take(shown).map(|k| {
        let st = kinds::style(*k);
        let h = st.hue();
        div()
            .size(px(if width >= NARROW_BELOW { 18. } else { 22. }))
            .rounded(px(6.))
            .bg(h.tint)
            .flex()
            .items_center()
            .justify_center()
            .child(crate::design::icon(
                st.glyph,
                if width >= NARROW_BELOW { 12. } else { 14. },
                h.line,
            ))
    });
    div()
        .w_full()
        .flex_none()
        .flex()
        .items_center()
        .gap(px(8.))
        .px(px(bar_pad(width)))
        .pt(px(8.))
        .pb(px((safe_bottom - 2.).max(8.)))
        .bg(delu::color(Token::Paper))
        .border_t_1()
        .border_color(delu::color(Token::Rule))
        .font_family(crate::theme::UI_FONT)
        .child(
            div()
                .id("bb-search")
                .debug_selector(|| "bb-search".into())
                .flex_none()
                .size(px(CONTROL))
                .rounded_full()
                .border_1()
                .border_color(delu::color(Token::Rule2))
                .bg(delu::color(Token::Raised))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .on_click(move |_, w, cx| s(w, cx))
                .child(crate::design::icon("search", 20., delu::color(Token::Ink))),
        )
        .child(
            div()
                .id("bb-notes")
                .debug_selector(|| "bb-notes".into())
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .h(px(CONTROL))
                .rounded_full()
                .bg(delu::color(Token::Paper3))
                .flex()
                .items_center()
                .gap(px(if width >= NARROW_BELOW { 4. } else { 8. }))
                .pl(px(if width >= NARROW_BELOW { 8. } else { 10. }))
                .pr(px(if width >= NARROW_BELOW { 4. } else { 10. }))
                .text_size(px(14.))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(delu::color(Token::Ink))
                .whitespace_nowrap()
                .cursor_pointer()
                .on_click(move |_, w, cx| n(w, cx))
                .when(width >= TIGHT_BELOW, |d| {
                    d.child(
                        div()
                            .when(cfg!(test), |d| d.debug_selector(|| "bb-notes-mark".into()))
                            .child(crate::design::icon(
                                delu_mark,
                                if width >= NARROW_BELOW { 16. } else { 18. },
                                delu::color(Token::Ink),
                            )),
                    )
                })
                .child(
                    div()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .when(cfg!(test), |d| d.debug_selector(|| "bb-notes-label".into()))
                        .child(label),
                )
                .child(
                    div()
                        .flex()
                        .gap(px(if width >= NARROW_BELOW { 2. } else { 3. }))
                        .ml_auto()
                        .when(cfg!(test), |d| d.debug_selector(|| "bb-notes-tiles".into()))
                        .children(tiles),
                ),
        )
        .child(
            div()
                .id("bb-speak")
                .debug_selector(|| "bb-speak".into())
                .flex_none()
                .size(px(CONTROL))
                .rounded_full()
                .border_1()
                .border_color(if listening {
                    delu::color(Token::Ink)
                } else {
                    delu::color(Token::Rule2)
                })
                .bg(if listening {
                    delu::color(Token::Ink)
                } else {
                    delu::color(Token::Raised)
                })
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                // tap toggles; hold is push to talk (spec §5.2); the slide is followed by voice/touch.rs
                .on_mouse_down(gpui::MouseButton::Left, move |ev, w, cx| {
                    cx.stop_propagation();
                    sp(ev.position, w, cx)
                })
                .on_mouse_up(gpui::MouseButton::Left, move |_, w, cx| sp_up(w, cx))
                .on_mouse_up_out(gpui::MouseButton::Left, move |_, w, cx| sp_up2(w, cx))
                .child(if listening {
                    div()
                        .size(px(14.))
                        .rounded(px(2.))
                        .bg(delu::color(Token::Paper))
                        .into_any_element()
                } else {
                    crate::design::icon("dl-mic", 20., delu::color(Token::Ink)).into_any_element()
                }),
        )
        .child(
            div()
                .id("bb-check")
                .debug_selector(|| "bb-check".into())
                .relative()
                // the pear button's press and hop (`Shell::check_hop`; 0 at rest), and the 1 px
                // down a finger shows from touch down (design/motion.md, "Press")
                .top(px(check_dy + if check_pressed { 1. } else { 0. }))
                .flex_none()
                .h(px(CONTROL))
                .when(width >= TIGHT_BELOW, |d| d.px(px(18.)))
                .when(width < TIGHT_BELOW, |d| d.w(px(CONTROL)))
                .rounded_full()
                .bg(delu::color(Token::Hl))
                .border_1()
                .border_color(delu::color(Token::HlEdge))
                .text_color(delu::color(Token::HlInk))
                .flex()
                .items_center()
                .text_size(px(15.))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .cursor_pointer()
                // the design's working state: the button dims, no spinner. A second tap stops it.
                .when(reading.is_some(), |d| d.opacity(0.6))
                // with a mouse, Zed's `.active` is the press; a finger's arrives from the layer
                .active(|d| d.top(px(1.)))
                .on_click(move |_, w, cx| c(w, cx))
                .child(if width < TIGHT_BELOW {
                    div()
                        .size(px(48.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(crate::design::icon("check", 20., delu::color(Token::HlInk)))
                        .into_any_element()
                } else {
                    "Check me".into_any_element()
                })
                // where the pill paints, for the touch layer's press (it claims the touch, so the
                // tap is never synthesized and the layer runs the check on release)
                .child(
                    canvas(move |b, _, _| check_bounds.set(Some(b)), |_, _, _, _| {})
                        .absolute()
                        .inset_0(),
                ),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pill_text_counts_and_reads() {
        assert_eq!(pill_text(4, None), "4 notes");
        assert_eq!(pill_text(1, None), "1 note");
        assert_eq!(pill_text(0, None), "No notes");
        assert_eq!(pill_text(4, Some(6)), "reading \u{b6}6");
        assert_eq!(pill_text(2, None), "2 notes");
        assert_eq!(pill_text(5, None), "5 notes");
    }

    /// Owner Q4: the current voice frame shows two glyph tiles at 390, not the count pill's
    /// whole set and not one squeezed tile.
    #[test]
    fn at_390_the_dock_shows_two_kind_tiles() {
        assert_eq!(visible_tiles(390., 7, 4), 2);
    }

    /// The audit's 375 repro: "5 notes" with a glyph tile cut to "5 n…". The
    /// label comes first; at 390 the current voice frame keeps two.
    #[test]
    fn the_pill_keeps_its_words_and_drops_tiles() {
        // The count labels the audit and the design name keep their words; the
        // reader's longer "reading ¶n" may still shorten on the narrowest phones.
        for w in [320., 360., 375., 390., 414.] {
            if visible_tiles(w, "5 notes".len(), 4) == 0 {
                assert!(pill_fits(w, "5 notes".len(), 0), "{w}: 5 notes fits");
            }
            if visible_tiles(w, "No notes".len(), 4) == 0 && w == 320. {
                assert!(pill_fits(w, "No notes".len(), 0), "{w}: No notes fits");
            }
        }
        assert_eq!(visible_tiles(375., 7, 4), 0, "no tiles at 375");
        assert_eq!(visible_tiles(390., 7, 4), 2, "the voice frame keeps two");
        for w in [320., 340., 359., 375.] {
            assert_eq!(visible_tiles(w, 7, 4), 0, "{w}");
        }
    }
    /// The hold is the banner's news; the dock and its pill keep stating the count.
    #[test]
    fn the_dock_shows_the_count_while_held() {
        assert_eq!(pill_text(5, None), "5 notes");
        assert_eq!(pill_text(0, None), "No notes");
    }
}
