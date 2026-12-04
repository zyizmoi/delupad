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
pub(crate) fn pill_text(count: usize, reading: Option<usize>) -> String {
    match (reading, count) {
        (Some(p), _) => format!("reading \u{b6}{p}"),
        (None, 0) => "No notes".to_owned(),
        (None, 1) => "1 note".to_owned(),
        (None, n) => format!("{n} notes"),
    }
}

/// The bar's callbacks.
pub(crate) struct BottomBarActions {
    /// Search button.
    pub(crate) search: Rc<dyn Fn(&mut Window, &mut App)>,
    /// The notes pill: opens the reader sheet.
    pub(crate) notes: Rc<dyn Fn(&mut Window, &mut App)>,
    /// Check me.
    pub(crate) check: Rc<dyn Fn(&mut Window, &mut App)>,
}

/// The bar. `kinds` are the glyphs in the pill (one per distinct kind); `safe_bottom` the bottom inset.
pub(crate) fn phone_bottom_bar(
    count: usize,
    glyphs: &[Kind],
    reading: Option<usize>,
    safe_bottom: f32,
    check_dy: f32,
    a: BottomBarActions,
) -> impl IntoElement + use<> {
    let (s, n, c) = (a.search, a.notes, a.check);
    let tiles = glyphs.iter().map(|k| {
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
                .child(crate::design::icon("glasses", 18., delu::color(Token::Ink)))
                .child(pill_text(count, reading))
                .child(div().flex().gap(px(3.)).ml_auto().children(tiles)),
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
        assert_eq!(pill_text(4, None), "4 notes");
        assert_eq!(pill_text(1, None), "1 note");
        assert_eq!(pill_text(0, None), "No notes");
        assert_eq!(pill_text(4, Some(6)), "reading \u{b6}6");
    }
}
