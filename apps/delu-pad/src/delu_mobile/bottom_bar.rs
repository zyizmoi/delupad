//! The phone bottom bar (design-notes 11.3): search, the "N notes" glyph pill, Check me.
//!
//! 48 px controls, 8 px above and the safe area below. While the reader works the pill says
//! "reading ¶6"; there is no animation at rest.

use std::rc::Rc;

use delu_annot::Kind;
use gpui::{
    App, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled,
    Window, div, px,
};

use crate::delu_reader::kinds;
use crate::delu_theme::{self as delu, Token};

/// Control height.
pub(crate) const CONTROL: f32 = 48.;

/// The pill's text: "4 notes", "1 note", "No notes", or "reading ¶6" while the reader works.
pub(crate) fn pill_text(count: usize, reading: Option<usize>, held: bool) -> String {
    if held {
        return "held".to_owned();
    }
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
/// One kind tile and the gap after it.
const TILE_PITCH: f32 = 25.;
/// The design's 390 px frame lets the last tile touch the pill's edge; this much overhang is kept.
const TILE_SLACK: f32 = 15.;
/// Under this width (a 320 px phone) the pill keeps only its label.
const NO_TILES_BELOW: f32 = 340.;

/// How many kind tiles the pill can show in a bar `width` px wide: the pill takes what the search
/// button and Check me leave, and its label comes first. Never more than `tiles`.
pub(crate) fn visible_tiles(width: f32, label_chars: usize, tiles: usize) -> usize {
    if width < NO_TILES_BELOW {
        return 0;
    }
    // search, the pill, the mic, Check me: three gaps and two round controls
    let pill = width - 2. * 14. - 3. * 8. - 2. * CONTROL - CHECK_W;
    let room = pill - PILL_FIXED - label_chars as f32 * 7.;
    let fit = ((room + TILE_SLACK) / TILE_PITCH).floor().max(0.) as usize;
    fit.min(tiles)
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
    held: bool,
    safe_bottom: f32,
    width: f32,
    check_dy: f32,
    a: BottomBarActions,
) -> impl IntoElement + use<> {
    let (s, n, c, sp, sp_up, listening) =
        (a.search, a.notes, a.check, a.speak, a.speak_up, a.listening);
    let delu_mark = crate::delu_face::mark(a.troubled);
    let sp_up2 = sp_up.clone();
    let label = pill_text(count, reading, held);
    let shown = visible_tiles(width, label.chars().count(), glyphs.len());
    let tiles = glyphs.iter().take(shown).map(|k| {
        let st = kinds::style(*k);
        let h = st.hue();
        div()
            .size(px(22.))
            .rounded(px(7.))
            .bg(h.tint)
            .flex()
            .items_center()
            .justify_center()
            .child(crate::design::icon(st.glyph, 14., h.line))
    });
    div()
        .w_full()
        .flex_none()
        .flex()
        .items_center()
        .gap(px(8.))
        .px(px(14.))
        .pt(px(8.))
        .pb(px((safe_bottom - 2.).max(8.)))
        .bg(delu::color(Token::Paper))
        .border_t_1()
        .border_color(delu::color(Token::Rule))
        .font_family(crate::theme::UI_FONT)
        .child(
            div()
                .id("bb-search")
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
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .h(px(CONTROL))
                .rounded_full()
                .bg(delu::color(Token::Paper3))
                .flex()
                .items_center()
                .gap(px(8.))
                .pl(px(14.))
                .pr(px(10.))
                .text_size(px(14.))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(delu::color(Token::Ink))
                .whitespace_nowrap()
                .cursor_pointer()
                .on_click(move |_, w, cx| n(w, cx))
                .child(crate::design::icon(delu_mark, 18., delu::color(Token::Ink)))
                .child(
                    div()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(label),
                )
                .child(div().flex().gap(px(3.)).ml_auto().children(tiles)),
        )
        .child(
            div()
                .id("bb-speak")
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
                .relative()
                // the pear button's press and hop (`Shell::check_hop`; 0 at rest)
                .top(px(check_dy))
                .flex_none()
                .h(px(CONTROL))
                .px(px(18.))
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
                .on_click(move |_, w, cx| c(w, cx))
                .child("Check me"),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pill_text_counts_and_reads() {
        assert_eq!(pill_text(4, None, false), "4 notes");
        assert_eq!(pill_text(1, None, false), "1 note");
        assert_eq!(pill_text(0, None, false), "No notes");
        assert_eq!(pill_text(4, Some(6), false), "reading \u{b6}6");
        assert_eq!(pill_text(4, Some(6), true), "held");
    }

    #[test]
    fn tiles_fit_the_pill_from_320_up() {
        // with the mic in the dock (design/voice/phone-entry-dock.png) the pill keeps what is left
        assert_eq!(visible_tiles(390., 7, 4), 1);
        assert_eq!(visible_tiles(320., 7, 4), 0);
        for w in (320..=1200).step_by(5) {
            let w = w as f32;
            for chars in [7, 8, 12] {
                let n = visible_tiles(w, chars, 5);
                assert!(n <= 5);
                let pill = w - 28. - 24. - 2. * CONTROL - CHECK_W;
                assert!(pill > 0., "{w}");
                // what is drawn never pushes the pill's content past its edge by more than the slack
                if n > 0 {
                    assert!(
                        PILL_FIXED + chars as f32 * 7. + n as f32 * TILE_PITCH - pill
                            <= TILE_SLACK + 1.,
                        "{w} {chars} {n}"
                    );
                }
            }
        }
        assert!(visible_tiles(360., 7, 4) <= visible_tiles(390., 7, 4));
    }
}
