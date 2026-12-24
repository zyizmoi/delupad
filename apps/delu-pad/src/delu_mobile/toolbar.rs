//! The 48 px keyboard accessory toolbar (design-notes 11.8).
//!
//! It scrolls sideways with a fixed right-hand group. Two modes: [`ToolbarMode::Full`] in the
//! note, and [`ToolbarMode::Reduced`] (bold, italic, link, redo, then undo and Done) in a reply or in your
//! own margin note. It is anchored to the bottom of `fully_visible_bounds()`, so it sits on the
//! on-screen keyboard when there is one and above the home indicator when there is not.

use std::rc::Rc;

use gpui::{
    AnyElement, App, Bounds, InteractiveElement, IntoElement, ParentElement, Pixels, ScrollHandle,
    StatefulInteractiveElement, Styled, Window, canvas, div, fill, linear_color_stop,
    linear_gradient, point, prelude::FluentBuilder, px, size,
};

use super::CheckUi;
use crate::delu_theme::{self as delu, Token};

/// Toolbar height.
pub(crate) const HEIGHT: f32 = 48.;

/// How wide a key draws on a bar `bar` wide: narrower under 380, so that + Aa B I and Link stay
/// whole beside the pinned keys at 360. The 48 touch floor is the same.
pub(crate) fn key_width(bar: f32) -> f32 {
    if bar < 380. { 40. } else { 44. }
}

/// Which keys the toolbar shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub(crate) enum ToolbarMode {
    /// In the note: blocks, inline marks, structure, history, Check me.
    Full,
    #[cfg_attr(
        all(target_family = "wasm", not(feature = "dev-seed"), not(test)),
        expect(
            dead_code,
            reason = "web-only: the reduced reply toolbar is shown by the phone demo (A12-10)"
        )
    )]
    /// In a reply or your own margin note: bold, italic, link, undo, redo, Done.
    Reduced,
}

/// What a key does. Each maps to an existing editor command (see the layer's `press`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub(crate) enum ToolKey {
    /// Opens the slash menu.
    AddBlock,
    /// "Turn into": the block menu.
    TurnInto,
    /// Bold.
    Bold,
    /// Italic.
    Italic,
    /// Link to a note (the picker).
    WikiLink,
    /// To-do.
    Todo,
    /// Un-nest.
    Unnest,
    /// Nest.
    Nest,
    /// Move the block up.
    MoveUp,
    /// Move the block down.
    MoveDown,
    /// Undo.
    Undo,
    /// Redo.
    Redo,
    /// Check me.
    CheckMe,
    /// Done: leave the note being written.
    Done,
    /// Hide the on-screen keyboard.
    HideKeyboard,
}

/// A separator or a key, in the scrolling part.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Slot {
    /// A key.
    Key(ToolKey),
    /// A hairline between groups.
    Sep,
}

/// The scrolling keys of a mode, in order. Full has no Highlight key: with a selection
/// the selection bar is its home, and a collapsed caret keeps ⌘⇧Y where a keyboard exists.
/// Undo is not among them: it is pinned ([`fixed`]), where it never scrolls away.
pub(crate) fn scrolling(mode: ToolbarMode) -> Vec<Slot> {
    use ToolKey::{
        AddBlock, Bold, Italic, MoveDown, MoveUp, Nest, Redo, Todo, TurnInto, Unnest, WikiLink,
    };
    let keys: &[&[ToolKey]] = match mode {
        ToolbarMode::Full => &[
            &[AddBlock, TurnInto],
            &[Bold, Italic, WikiLink, Todo],
            &[Unnest, Nest, MoveUp, MoveDown],
            &[Redo],
        ],
        ToolbarMode::Reduced => &[&[Bold, Italic, WikiLink], &[Redo]],
    };
    let mut out = Vec::new();
    for (i, g) in keys.iter().enumerate() {
        if i > 0 {
            out.push(Slot::Sep);
        }
        out.extend(g.iter().map(|k| Slot::Key(*k)));
    }
    out
}

/// The fixed right-hand keys of a mode.
pub(crate) fn fixed(mode: ToolbarMode) -> Vec<ToolKey> {
    match mode {
        ToolbarMode::Full => vec![ToolKey::Undo, ToolKey::CheckMe, ToolKey::HideKeyboard],
        ToolbarMode::Reduced => vec![ToolKey::Undo, ToolKey::Done, ToolKey::HideKeyboard],
    }
}

/// The keys that cannot act right now, drawn dimmed: Undo with nothing to undo, the link from a
/// selection that starts in the title or a code block, the formatting keys with all of it in one
/// of those (plain text), and in the title the keys that turn or move a block (a title stays
/// where it is).
pub(crate) fn dimmed(
    can_undo: bool,
    from_plain: bool,
    all_plain: bool,
    in_title: bool,
) -> Vec<ToolKey> {
    use ToolKey::*;
    let mut dim = Vec::new();
    if !can_undo {
        dim.push(Undo);
    }
    if from_plain {
        dim.push(WikiLink);
    }
    if in_title {
        dim.extend([TurnInto, Bold, Italic, Todo, Unnest, Nest, MoveUp, MoveDown]);
    } else if all_plain {
        dim.extend([Bold, Italic]);
    }
    dim
}

/// The y of the toolbar's top edge in window coordinates: its bottom sits on the bottom of the
/// visible bounds.
pub(crate) fn top_for(visible_bottom: f32) -> f32 {
    visible_bottom - HEIGHT
}

/// What a screen reader calls a key: most draw only a picture.
fn name_of(k: ToolKey) -> &'static str {
    match k {
        ToolKey::AddBlock => "Add a block",
        ToolKey::TurnInto => "Turn into",
        ToolKey::Bold => "Bold",
        ToolKey::Italic => "Italic",
        ToolKey::WikiLink => "Link to a note",
        ToolKey::Todo => "To-do",
        ToolKey::Unnest => "Outdent",
        ToolKey::Nest => "Indent",
        ToolKey::MoveUp => "Move up",
        ToolKey::MoveDown => "Move down",
        ToolKey::Undo => "Undo",
        ToolKey::Redo => "Redo",
        ToolKey::CheckMe => "Check me",
        ToolKey::Done => "Done",
        ToolKey::HideKeyboard => "Hide keyboard",
    }
}

/// A key's icon asset, when it has one (the others draw letters).
fn icon_of(k: ToolKey) -> Option<&'static str> {
    Some(match k {
        ToolKey::AddBlock => "plus",
        ToolKey::TurnInto => "text-search",
        ToolKey::Todo => "list-todo",
        ToolKey::Unnest => "indent-decrease",
        ToolKey::Nest => "indent-increase",
        ToolKey::MoveUp => "arrow-up",
        ToolKey::MoveDown => "arrow-down",
        ToolKey::Undo => "arrow-undo",
        ToolKey::Redo => "arrow-redo",
        ToolKey::HideKeyboard => "keyboard",
        _ => return None,
    })
}

fn key_button(
    k: ToolKey,
    width: f32,
    dim: bool,
    press: &Rc<dyn Fn(ToolKey, &mut Window, &mut App)>,
) -> AnyElement {
    let ink = if dim {
        delu::color(Token::Ink4)
    } else {
        delu::color(Token::Ink)
    };
    let press = press.clone();
    let mut b = div()
        .id(("tb", k as usize))
        .aria_label(name_of(k))
        .flex_none()
        .w(px(width))
        .h(px(HEIGHT))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .font_family(crate::theme::UI_FONT)
        .text_color(ink)
        .font_weight(gpui::FontWeight::BOLD)
        .text_size(px(17.))
        .on_click(move |_, window, cx| press(k, window, cx));
    match k {
        ToolKey::HideKeyboard => b = b.debug_selector(|| "tb-hide".into()),
        ToolKey::WikiLink => b = b.debug_selector(|| "tb-link".into()),
        ToolKey::Undo => b = b.debug_selector(|| "tb-undo".into()),
        _ => {}
    }
    b = match k {
        ToolKey::Bold => b.child("B"),
        ToolKey::Italic => b
            .font_family(crate::theme::PROSE_FONT)
            .italic()
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .text_size(px(19.))
            .child("I"),
        // the phone's "Aa" (the tablet names the block type instead)
        ToolKey::TurnInto if super::metrics::current() == super::Layout::Compact => b.child("Aa"),
        // The link key names itself: chain icon over a tiny label, where a
        // mono "[[" glyph used to ask the writer to read brackets.
        ToolKey::WikiLink => b.child(
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(1.))
                .child(crate::design::icon("link-chain", 18., ink))
                .child(div().text_size(px(9.)).line_height(px(10.)).child("Link")),
        ),
        other => match icon_of(other) {
            Some(i) => b.child(crate::design::icon(i, 20., ink)),
            None => b,
        },
    };
    // The shared 48dp touch floor (`focus::touch_target`): these keys paint 40 or 44 wide.
    crate::design::focus::touch_target(b).into_any_element()
}

/// The check key's state: what the reader is doing, whether a finger is on it (the touch layer
/// tracks that; GPUI reports a whole tap on release), and where it painted, so the layer can find
/// the press.
#[derive(Default)]
pub(crate) struct CheckKey {
    pub(crate) ui: CheckUi,
    pub(crate) pressed: bool,
    pub(crate) paint: Option<super::TouchTarget>,
}

/// Which edges of the scrolling part still have keys beyond them (design-notes 11.8): `offset`
/// is how far the content is scrolled from its start in px, `max` the most it can scroll.
/// Past 1 px counts (the Graph chips row's threshold); a part that fits without scrolling
/// (`max` 0) fades neither edge.
pub(crate) fn fade_sides(offset: f32, max: f32) -> (bool, bool) {
    (offset > 1., max - offset > 1.)
}

/// The fades at the edges of the scrolling keys: from the toolbar's colour to nothing, over
/// the keys, where more of them lie beyond. Read at paint, after the scroller has laid out,
/// so the first frame is right too (the Graph chips row's pattern).
fn edge_fades(scroll: ScrollHandle) -> impl IntoElement {
    const W: f32 = 24.;
    canvas(
        |_, _, _| (),
        move |b, _, window, _| {
            let off = -f32::from(scroll.offset().x);
            let (left, right) = fade_sides(off, f32::from(scroll.max_offset().x));
            if !left && !right {
                return;
            }
            let (from, to) = (
                delu::color(Token::Paper2),
                delu::color(Token::Paper2).opacity(0.),
            );
            let strip = |x: Pixels| Bounds::new(point(x, b.origin.y), size(px(W), b.size.height));
            if left {
                window.paint_quad(fill(
                    strip(b.origin.x),
                    linear_gradient(90., linear_color_stop(from, 0.), linear_color_stop(to, 1.)),
                ));
            }
            if right {
                window.paint_quad(fill(
                    strip(b.right() - px(W)),
                    linear_gradient(90., linear_color_stop(to, 0.), linear_color_stop(from, 1.)),
                ));
            }
        },
    )
    // Pinned to all four edges: a canvas with `size_full` takes no size from its parent as an
    // absolute child and paints nothing.
    .absolute()
    .top_0()
    .left_0()
    .right_0()
    .bottom_0()
}

/// The toolbar for `mode`, on a bar `width` wide. `dim` lists keys that cannot act right now
/// (see [`dimmed`]); `check` is the Check me key's state; `press` runs a key; `scroll_handle` tracks
/// the scrolling part so its edges can fade where keys remain beyond them (11.8).
pub(crate) fn toolbar(
    mode: ToolbarMode,
    width: f32,
    dim: &[ToolKey],
    check: CheckKey,
    press: Rc<dyn Fn(ToolKey, &mut Window, &mut App)>,
    scroll_handle: ScrollHandle,
) -> impl IntoElement {
    let key_w = key_width(width);
    let scroll_keys = scrolling(mode).into_iter().map(|s| match s {
        Slot::Key(k) => key_button(k, key_w, dim.contains(&k), &press),
        Slot::Sep => div()
            .flex_none()
            .w(px(1.))
            .h(px(22.))
            .mx(px(4.))
            .bg(delu::color(Token::Rule2))
            .into_any_element(),
    });
    let fixed_keys = fixed(mode).into_iter().map(|k| match k {
        // phone: the Delu mark alone, as the dock's peek has them
        ToolKey::CheckMe if super::metrics::current() == super::Layout::Compact => {
            let p = press.clone();
            let ink = delu::color(Token::Ink);
            // A read is out: the mark thinks (Ponder's held pose, still) and the key dims, the
            // design's working state; a failed read keeps the worried mark. A finger's press is
            // 1 px down, the design's press for every button.
            let face = if check.ui.troubled {
                crate::design::icon(crate::delu_face::mark(true), 20., ink).into_any_element()
            } else if check.ui.reading {
                div()
                    .debug_selector(|| "tb-check-thinking".into())
                    .child(crate::delu_face::thinking_at(
                        20.,
                        crate::delu_face::Coat::Mono {
                            ink,
                            through: delu::color(Token::Paper2),
                        },
                    ))
                    .into_any_element()
            } else {
                crate::design::icon("delu-mark", 20., ink).into_any_element()
            };
            let record = check.paint.clone();
            // the same 48 touch floor as the keys beside it
            crate::design::focus::touch_target(
                div()
                    .id("tb-check")
                    .aria_label(name_of(ToolKey::CheckMe))
                    .debug_selector(|| "tb-check".into())
                    .relative()
                    .flex_none()
                    .w(px(key_w))
                    .h(px(HEIGHT))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .when(check.pressed, |d| d.top(px(1.)))
                    .when(check.ui.reading, |d| d.opacity(0.6))
                    .on_click(move |_, window, cx| p(ToolKey::CheckMe, window, cx))
                    .child(face)
                    .when_some(record, |d, cell| {
                        d.child(
                            canvas(move |b, window, _| cell.record(b, window), |_, _, _, _| {})
                                .absolute()
                                .inset_0(),
                        )
                    }),
            )
            .into_any_element()
        }
        ToolKey::CheckMe => {
            let p = press.clone();
            div()
                .id("tb-check")
                .aria_label(name_of(ToolKey::CheckMe))
                .debug_selector(|| "tb-check".into())
                .flex_none()
                .h(px(36.))
                .mx(px(6.))
                .px(px(14.))
                .rounded_full()
                .flex()
                .items_center()
                .border_1()
                .border_color(delu::color(Token::HlEdge))
                .bg(delu::color(Token::Hl))
                .text_color(delu::color(Token::HlInk))
                .font_family(crate::theme::UI_FONT)
                .text_size(px(13.5))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .cursor_pointer()
                .on_click(move |_, window, cx| p(ToolKey::CheckMe, window, cx))
                .child("Check me")
                .into_any_element()
        }
        ToolKey::Done => {
            let p = press.clone();
            div()
                .id("tb-done")
                .flex_none()
                .h(px(HEIGHT))
                .px(px(12.))
                .flex()
                .items_center()
                .text_color(delu::color(Token::Ink))
                .font_family(crate::theme::UI_FONT)
                .text_size(px(14.))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .cursor_pointer()
                .on_click(move |_, window, cx| p(ToolKey::Done, window, cx))
                .child("Done")
                .into_any_element()
        }
        other => key_button(other, key_w, dim.contains(&other), &press),
    });
    div()
        .id("kb-toolbar")
        .debug_selector(|| "kb-toolbar".into())
        .occlude()
        .w_full()
        .h(px(HEIGHT))
        .flex()
        .items_center()
        // on its side the bar runs under the cutout and a side bar; the keys stay clear of them
        .pl(px(super::insets::safe().left))
        .pr(px(super::insets::safe().right))
        .bg(delu::color(Token::Paper2))
        .border_t_1()
        .border_color(delu::color(Token::Rule))
        .child(
            div()
                .relative()
                .flex_1()
                .min_w_0()
                .h_full()
                .child(
                    div()
                        .id("kb-toolbar-scroll")
                        .debug_selector(|| "tb-scroll".into())
                        .flex()
                        .items_center()
                        .h_full()
                        .w_full()
                        .overflow_x_scroll()
                        .track_scroll(&scroll_handle)
                        .pl(px(2.))
                        .children(scroll_keys),
                )
                .child(edge_fades(scroll_handle)),
        )
        .child(
            div()
                .flex_none()
                .h_full()
                .flex()
                .items_center()
                .border_l_1()
                .border_color(delu::color(Token::Rule2))
                .px(px(2.))
                .children(fixed_keys),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(mode: ToolbarMode) -> Vec<ToolKey> {
        scrolling(mode)
            .into_iter()
            .filter_map(|s| if let Slot::Key(k) = s { Some(k) } else { None })
            .collect()
    }

    #[test]
    fn full_mode_has_every_key_of_the_design() {
        use ToolKey::*;
        assert_eq!(
            keys(ToolbarMode::Full),
            vec![
                AddBlock, TurnInto, Bold, Italic, WikiLink, Todo, Unnest, Nest, MoveUp, MoveDown,
                Redo
            ]
        );
        assert_eq!(fixed(ToolbarMode::Full), vec![Undo, CheckMe, HideKeyboard]);
    }

    #[test]
    fn reduced_mode_is_bold_italic_link_undo_redo_done() {
        use ToolKey::*;
        assert_eq!(
            keys(ToolbarMode::Reduced),
            vec![Bold, Italic, WikiLink, Redo]
        );
        assert_eq!(fixed(ToolbarMode::Reduced), vec![Undo, Done, HideKeyboard]);
    }

    #[test]
    fn a_title_dims_every_key_it_cannot_take() {
        use ToolKey::*;
        assert_eq!(dimmed(true, false, false, false), Vec::<ToolKey>::new());
        assert_eq!(dimmed(false, false, false, false), vec![Undo]);
        // from plain text into the body: the body takes formatting, no link starts in the title
        assert_eq!(dimmed(true, true, false, false), vec![WikiLink]);
        // a code block takes no link or bold, and is still turned and moved
        assert_eq!(
            dimmed(true, true, true, false),
            vec![WikiLink, Bold, Italic]
        );
        let dim = dimmed(true, true, true, true);
        assert_eq!(
            dim,
            vec![
                WikiLink, TurnInto, Bold, Italic, Todo, Unnest, Nest, MoveUp, MoveDown
            ]
        );
        assert!(!dim.contains(&AddBlock), "+ writes under the title");
    }

    #[test]
    fn keys_draw_narrower_only_under_380() {
        assert_eq!(key_width(360.), 40.);
        assert_eq!(key_width(379.), 40.);
        assert_eq!(key_width(380.), 44.);
        assert_eq!(key_width(412.), 44.);
    }

    #[test]
    fn groups_are_separated_by_hairlines() {
        let seps = scrolling(ToolbarMode::Full)
            .iter()
            .filter(|s| **s == Slot::Sep)
            .count();
        assert_eq!(seps, 3);
    }

    #[test]
    fn sits_on_the_visible_bottom() {
        assert_eq!(top_for(844. - 291.), 553. - 48.);
    }

    #[test]
    fn fade_sides_follow_what_lies_beyond_each_edge() {
        // (offset, max) -> (left, right): fits without scrolling fades nothing; at the
        // start only the right edge hides keys; in the middle both do; at the end only
        // the left (design-notes 11.8).
        let table = [
            ((0., 0.), (false, false)),
            ((0., 50.), (false, true)),
            ((25., 50.), (true, true)),
            ((50., 50.), (true, false)),
            // 1 px is the threshold: a sliver either way shows no fade.
            ((1., 2.), (false, false)),
            ((2., 3.), (true, false)),
        ];
        for ((off, max), want) in table {
            assert_eq!(fade_sides(off, max), want, "offset={off} max={max}");
        }
    }
}
