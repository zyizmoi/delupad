//! The phone bottom bar (design-notes 11.3): search, the plain notes pill, the
//! New note pen, Check me.
//!
//! 48 px controls, 8 px above and the safe area below. While the reader works the pill says
//! "reading ¶6"; there is no animation at rest.

use crate::window_frame::RoundWindow as _;
use std::rc::Rc;

use gpui::{
    App, AvailableSpace, InteractiveElement, IntoElement, ParentElement, Pixels,
    StatefulInteractiveElement, Styled, Window, canvas, div, prelude::FluentBuilder, px, size,
};

use crate::delu_theme::{self as delu, Token};
use crate::ui::TipExt;

/// Control height.
pub(crate) const CONTROL: f32 = 48.;

/// The dock mic (Speak a note): part of voice capture, so it rides the `voice` feature
/// (the old `dock-mic` flag folded in) and is off in every build, dev recipes included.
pub(crate) const DOCK_MIC: bool = cfg!(feature = "voice");

/// The pill's text: the comment count first, then the short state word when
/// the reader has one: "9 comments · will read", "9 comments · reading",
/// "9 comments · stopped", "4 comments" at rest. With no comments the
/// pill names Delu instead of counting zero: "Delu · nothing new",
/// "Delu · will read" (PO-FINDINGS 47). The hold is the banner's news,
/// never the dock's. Detached notes (their text gone) add their segment
/// after the count — "4 comments · 1 detached" — so the pill says when
/// the sheet's last group is waiting; the state word follows it.
pub(crate) fn pill_text(count: usize, word: &str, detached: usize) -> String {
    let mut text = match count {
        0 => "Delu".to_owned(),
        1 => "1 comment".to_owned(),
        n => format!("{n} comments"),
    };
    if detached > 0 {
        text.push_str(&match detached {
            1 => " \u{b7} 1 detached".to_owned(),
            n => format!(" \u{b7} {n} detached"),
        });
    }
    if !word.is_empty() {
        text.push_str(&format!(" \u{b7} {word}"));
    }
    text
}

/// The design's phone frame: below it the dock gives up its marks before its words.
const NARROW_BELOW: f32 = 390.;
/// Below this the Check me pill shows its glyph alone.
const TIGHT_BELOW: f32 = 360.;
/// At and above this width the Search pill carries its word; below it the pill is the
/// 48 px icon circle (aria-labelled). The Search word is the first thing the dock gives up,
/// never the notes label: under 430 it left a phone's pill too little for "4 comments".
const SEARCH_LABEL_MIN: f32 = 430.;

/// What the notes pill can say beside Delu's face, longest first. The pill shows the first
/// that fits whole, never a cut word; the last is the number alone ("Delu" with no comments).
/// The state word outlasts "comments", so a check is seen to run and to end; a detached count
/// outranks it, and the everything-off word ("nothing switched on") shortens to "all off".
pub(crate) fn dock_labels(count: usize, word: &str, detached: usize) -> Vec<String> {
    let number = if count == 0 {
        "Delu".to_owned()
    } else {
        count.to_string()
    };
    let mut labels = vec![pill_text(count, word, detached)];
    if detached > 0 && count > 0 && word != "nothing switched on" {
        labels.push(pill_text(count, "", detached));
        labels.push(format!("{count} \u{b7} {detached} detached"));
    }
    if !word.is_empty() {
        let word = if word == "nothing switched on" {
            "all off"
        } else {
            word
        };
        // with no comments the face already says Delu
        labels.push(if count == 0 {
            word.to_owned()
        } else {
            format!("{count} \u{b7} {word}")
        });
    }
    labels.push(pill_text(count, "", 0));
    labels.push(number);
    labels.dedup();
    labels
}

/// Delu's face and the first of `labels` that fits whole in the room the dock leaves the pill.
/// The room is only known at layout, so the words are chosen there.
fn pill_words(face: &'static str, width: f32, labels: Vec<String>) -> impl IntoElement {
    let narrow = width < NARROW_BELOW;
    let words = move |label: String, height: Pixels| {
        div()
            .h(height)
            .flex()
            .items_center()
            .gap(px(if narrow { 8. } else { 4. }))
            .font_family(crate::theme::UI_FONT)
            .text_size(px(14.))
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .text_color(delu::color(Token::Ink))
            .whitespace_nowrap()
            .child(
                div()
                    .flex_none()
                    .when(cfg!(test), |d| d.debug_selector(|| "bb-notes-mark".into()))
                    .child(crate::design::icon(
                        face,
                        if narrow { 18. } else { 16. },
                        delu::color(Token::Ink),
                    )),
            )
            .child(
                div()
                    .flex_none()
                    .when(cfg!(test), |d| d.debug_selector(|| "bb-notes-label".into()))
                    .child(label),
            )
            .into_any_element()
    };
    canvas(
        move |bounds, window, cx| {
            let space = size(
                AvailableSpace::MaxContent,
                AvailableSpace::Definite(bounds.size.height),
            );
            let last = labels.len().saturating_sub(1);
            for (i, label) in labels.into_iter().enumerate() {
                let mut el = words(label, bounds.size.height);
                if el.layout_as_root(space, window, cx).width <= bounds.size.width || i == last {
                    el.prepaint_at(bounds.origin, window, cx);
                    return Some(el);
                }
            }
            None
        },
        |_, el, window, cx| {
            if let Some(mut el) = el {
                el.paint(window, cx);
            }
        },
    )
    .flex_1()
    .min_w_0()
    .h_full()
}

/// The width the dock lays out for: the window's, less what the system's text size takes. The
/// labels grow with the text, so at 200 % a 412 pt phone lays out like a 206 pt one and the dock
/// gives up its words (Search, Check me, the comment count) for their marks, as it does at 320.
pub(crate) fn dock_width(window_width: f32) -> f32 {
    window_width / crate::themes::system_text_scale().max(1.)
}

pub(crate) fn bar_pad(width: f32) -> f32 {
    if width < NARROW_BELOW { 10. } else { 14. }
}

/// The dock's search button: a labelled pill where the width allows, the 48 px
/// icon circle below it. Shared by the note dock and the phone quick pages
/// (item 45 round 3: Today, Inbox and Pinned carry this same button in this
/// same place, so a phone page is never searchless).
pub(crate) fn phone_search_button(
    width: f32,
    s: Rc<dyn Fn(&mut Window, &mut App)>,
) -> impl IntoElement {
    crate::design::focus::focusable(
        div()
            .id("bb-search")
            .debug_selector(|| "bb-search".into())
            .aria_label(crate::settings::tr("搜索", "Search"))
            .relative()
            .flex_none()
            .h(px(CONTROL))
            .when(width >= SEARCH_LABEL_MIN, |d| d.px(px(14.)).gap(px(6.)))
            .when(width < SEARCH_LABEL_MIN, |d| {
                d.w(px(CONTROL)).justify_center()
            })
            .rounded_full()
            .border_1()
            .border_color(delu::color(Token::Rule2))
            .bg(delu::color(Token::Raised))
            .flex()
            .items_center()
            .cursor_pointer()
            .text_size(px(14.))
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .text_color(delu::color(Token::Ink))
            .on_click(move |_, w, cx| s(w, cx))
            .child(crate::design::icon("search", 20., delu::color(Token::Ink)))
            .when(width >= SEARCH_LABEL_MIN, |d| {
                d.child(
                    div()
                        .debug_selector(|| "bb-search-label".into())
                        .flex_none()
                        .whitespace_nowrap()
                        .child(crate::settings::tr("搜索", "Search")),
                )
            }),
        CONTROL / 2.,
    )
}

/// The dock's New note pen: a plain 48 px circle. Shared by the note dock and
/// the phone quick pages (item 2 round 4), beside the search button there.
pub(crate) fn phone_new_note_button(
    tip: String,
    nn: Rc<dyn Fn(&mut Window, &mut App, usize)>,
) -> impl IntoElement {
    crate::design::focus::focusable(
        div()
            .id("phone-new-note")
            .debug_selector(|| "phone-new-note".into())
            .aria_label(tip.clone())
            .relative()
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
            .tip(&tip, None)
            .on_click(move |ev: &gpui::ClickEvent, w, cx| nn(w, cx, ev.click_count()))
            .child(crate::design::icon(
                "pen-line",
                20.,
                delu::color(Token::Ink),
            )),
        24.,
    )
}

/// The bar's callbacks.
pub(crate) struct BottomBarActions {
    /// Search button.
    pub(crate) search: Rc<dyn Fn(&mut Window, &mut App)>,
    /// The notes pill: opens the reader sheet.
    pub(crate) notes: Rc<dyn Fn(&mut Window, &mut App)>,
    /// New note (⌘N): the pen circle's tap, with its click count for the
    /// double-press guard.
    pub(crate) new_note: Rc<dyn Fn(&mut Window, &mut App, usize)>,
    /// The pen's tooltip and aria label: "New note in Essays" (its ⌘N folder).
    pub(crate) new_note_tip: String,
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
    /// The pill opens the permission review (the banner is up and there is
    /// no comment to show), so a screen reader is told that.
    pub(crate) review: bool,
}

/// The bar.
pub(crate) fn phone_bottom_bar(
    count: usize,
    reading: Option<usize>,
    word: &str,
    detached: usize,
    pill_focus: Option<&gpui::FocusHandle>,
    width: f32,
    check_dy: f32,
    check_pressed: bool,
    check_paint: super::TouchTarget,
    a: BottomBarActions,
) -> impl IntoElement + use<> {
    let (s, n, nn, c, sp, sp_up, listening) = (
        a.search,
        a.notes,
        a.new_note,
        a.check,
        a.speak,
        a.speak_up,
        a.listening,
    );
    let nn_tip = a.new_note_tip;
    let review = a.review;
    let delu_mark = crate::delu_face::mark(a.troubled);
    let sp_up2 = sp_up.clone();
    let labels = dock_labels(count, word, detached);
    let spoken = if review {
        "Delu needs your permission. Review".to_owned()
    } else {
        pill_text(count, word, detached)
    };
    div()
        .w_full()
        .flex_none()
        .flex()
        .items_center()
        .gap(px(8.))
        .px(px(bar_pad(width)))
        .pt(px(8.))
        .pb(px(super::insets::page_foot(8.)))
        .bg(delu::color(Token::Paper))
        .round_page_bottom()
        .border_t_1()
        .border_color(delu::color(Token::Rule))
        .font_family(crate::theme::UI_FONT)
        // Labelled pill where the width allows, icon circle below it (aria-labelled):
        // the notes pill is the dock's only flexible child, so a labelled Search at
        // 360-390 px starved it into truncation (review B1).
        .child(phone_search_button(width, s))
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
                .cursor_pointer()
                .role(gpui::Role::Button)
                .aria_label(spoken)
                .when_some(pill_focus, |d, f| d.track_focus(f))
                .focus_visible(|s| {
                    s.border_2()
                        .border_color(crate::design::color::focus_ring())
                })
                .on_click(move |_, w, cx| n(w, cx))
                .child(pill_words(delu_mark, width, labels)),
        )
        // The New note pen (§11.3): a plain 48 px circle between the notes pill
        // and Check me -- one tap from any open note, never the pear accent. The
        // phone's top bar keeps its folder title whole instead of spending it here.
        .child(phone_new_note_button(nn_tip, nn))
        .when(DOCK_MIC, |d| {
            d.child(
                div()
                    .id("bb-speak")
                    .aria_label("Speak")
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
                        crate::design::icon("dl-mic", 20., delu::color(Token::Ink))
                            .into_any_element()
                    }),
            )
        })
        .child(crate::design::focus::focusable(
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
                // only the tick fits
                .when(width < TIGHT_BELOW, |d| {
                    d.w(px(CONTROL)).aria_label("Check me")
                })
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
                // tap is never synthesized and the layer runs the check on release). The hitbox
                // is what lets a layer painted over the dock take the press first.
                .child(
                    canvas(
                        move |b, window, _| check_paint.record(b, window),
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .inset_0(),
                ),
            CONTROL / 2.,
        ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pill_text_counts_and_reads() {
        assert_eq!(pill_text(4, "", 0), "4 comments");
        assert_eq!(pill_text(1, "", 0), "1 comment");
        assert_eq!(pill_text(9, "will read", 0), "9 comments \u{b7} will read");
        assert_eq!(pill_text(9, "reading", 0), "9 comments \u{b7} reading");
        assert_eq!(pill_text(9, "stopped", 0), "9 comments \u{b7} stopped");
        assert_eq!(
            pill_text(9, "nothing new", 0),
            "9 comments \u{b7} nothing new"
        );
        assert_eq!(pill_text(0, "", 0), "Delu");
        assert_eq!(pill_text(0, "nothing new", 0), "Delu \u{b7} nothing new");
        assert_eq!(pill_text(0, "will read", 0), "Delu \u{b7} will read");
        assert_eq!(pill_text(2, "", 0), "2 comments");
        assert_eq!(pill_text(5, "", 0), "5 comments");
        assert_eq!(pill_text(4, "", 1), "4 comments \u{b7} 1 detached");
        assert_eq!(pill_text(4, "", 3), "4 comments \u{b7} 3 detached");
        assert_eq!(
            pill_text(4, "will read", 2),
            "4 comments \u{b7} 2 detached \u{b7} will read"
        );
        assert_eq!(
            pill_text(0, "nothing new", 1),
            "Delu \u{b7} 1 detached \u{b7} nothing new"
        );
    }

    #[test]
    fn the_pills_words_shorten_whole_never_cut() {
        assert_eq!(
            dock_labels(4, "reading", 0),
            [
                "4 comments \u{b7} reading",
                "4 \u{b7} reading",
                "4 comments",
                "4"
            ]
        );
        assert_eq!(dock_labels(4, "", 0), ["4 comments", "4"]);
        assert_eq!(
            dock_labels(0, "nothing new", 0),
            ["Delu \u{b7} nothing new", "nothing new", "Delu"]
        );
        assert_eq!(dock_labels(0, "", 0), ["Delu"]);
        assert_eq!(
            dock_labels(3, "nothing switched on", 0),
            [
                "3 comments \u{b7} nothing switched on",
                "3 \u{b7} all off",
                "3 comments",
                "3"
            ]
        );
        assert_eq!(
            dock_labels(4, "", 1),
            [
                "4 comments \u{b7} 1 detached",
                "4 \u{b7} 1 detached",
                "4 comments",
                "4"
            ]
        );
    }

    /// The hold is the banner's news; the dock and its pill keep stating the count.
    #[test]
    fn the_dock_shows_the_count_while_held() {
        assert_eq!(pill_text(5, "", 0), "5 comments");
        assert_eq!(pill_text(0, "", 0), "Delu");
    }
}
