//! The 48 px keyboard accessory toolbar (design-notes 11.8).
//!
//! It scrolls sideways with a fixed right-hand group. Two modes: [`ToolbarMode::Full`] in the
//! note, and [`ToolbarMode::Reduced`] (bold, italic, link, undo, redo, Done) in a reply or in your
//! own margin note. It is anchored to the bottom of `fully_visible_bounds()`, so it sits on the
//! on-screen keyboard when there is one and above the home indicator when there is not.

use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    AnyElement, App, Bounds, InteractiveElement, IntoElement, ParentElement, Pixels,
    StatefulInteractiveElement, Styled, Window, canvas, div, prelude::FluentBuilder, px,
};

use super::CheckUi;
use crate::delu_theme::{self as delu, Token};

/// Toolbar height.
pub(crate) const HEIGHT: f32 = 48.;

/// Which keys the toolbar shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub(crate) enum ToolbarMode {
    /// In the note: blocks, inline marks, structure, history, Check me.
    Full,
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
    /// Highlight the selection in pear.
    Highlight,
    /// Wikilink `[[`.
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

/// The scrolling keys of a mode, in order.
pub(crate) fn scrolling(mode: ToolbarMode) -> Vec<Slot> {
    use ToolKey::{
        AddBlock, Bold, Highlight, Italic, MoveDown, MoveUp, Nest, Redo, Todo, TurnInto, Undo,
        Unnest, WikiLink,
    };
    let keys: &[&[ToolKey]] = match mode {
        ToolbarMode::Full => &[
            &[AddBlock, TurnInto],
            &[Bold, Italic, Highlight, WikiLink, Todo],
            &[Unnest, Nest, MoveUp, MoveDown],
            &[Undo, Redo],
        ],
        ToolbarMode::Reduced => &[&[Bold, Italic, WikiLink], &[Undo, Redo]],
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
        ToolbarMode::Full => vec![ToolKey::CheckMe, ToolKey::HideKeyboard],
        ToolbarMode::Reduced => vec![ToolKey::Done, ToolKey::HideKeyboard],
    }
}

/// The y of the toolbar's top edge in window coordinates: its bottom sits on the bottom of the
/// visible bounds.
pub(crate) fn top_for(visible_bottom: f32) -> f32 {
    visible_bottom - HEIGHT
}

/// A key's icon asset, when it has one (the others draw letters).
fn icon_of(k: ToolKey) -> Option<&'static str> {
    Some(match k {
        ToolKey::AddBlock => "plus",
        ToolKey::TurnInto => "text-search",
        ToolKey::Highlight => "marker",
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
        .flex_none()
        .w(px(44.))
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
        ToolKey::WikiLink => b
            .font_family(crate::theme::MONO_FONT)
            .font_weight(gpui::FontWeight::MEDIUM)
            .text_size(px(14.))
            .child("[["),
        ToolKey::Highlight => b.child(
            div()
                .size(px(28.))
                .rounded(px(8.))
                .bg(delu::color(Token::Hl))
                .flex()
                .items_center()
                .justify_center()
                .child(crate::design::icon(
                    "marker",
                    18.,
                    delu::color(Token::HlInk),
                )),
        ),
        other => match icon_of(other) {
            Some(i) => b.child(crate::design::icon(i, 20., ink)),
            None => b,
        },
    };
    b.into_any_element()
}

/// The check key's state: what the reader is doing, whether a finger is on it (the touch layer
/// tracks that; GPUI reports a whole tap on release), and where it painted, so the layer can find
/// the press.
#[derive(Default)]
pub(crate) struct CheckKey {
    pub(crate) ui: CheckUi,
    pub(crate) pressed: bool,
    pub(crate) bounds: Option<Rc<Cell<Option<Bounds<Pixels>>>>>,
}

/// The toolbar for `mode`. `dim` lists keys that cannot act right now (redo with nothing to
/// redo); `check` is the Check me key's state; `press` runs a key.
pub(crate) fn toolbar(
    mode: ToolbarMode,
    dim: &[ToolKey],
    check: CheckKey,
    press: Rc<dyn Fn(ToolKey, &mut Window, &mut App)>,
) -> impl IntoElement {
    let scroll = scrolling(mode).into_iter().map(|s| match s {
        Slot::Key(k) => key_button(k, dim.contains(&k), &press),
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
            let record = check.bounds.clone();
            div()
                .id("tb-check")
                .debug_selector(|| "tb-check".into())
                .relative()
                .flex_none()
                .w(px(44.))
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
                        canvas(move |b, _, _| cell.set(Some(b)), |_, _, _, _| {})
                            .absolute()
                            .inset_0(),
                    )
                })
                .into_any_element()
        }
        ToolKey::CheckMe => {
            let p = press.clone();
            div()
                .id("tb-check")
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
        other => key_button(other, false, &press),
    });
    div()
        .id("kb-toolbar")
        .debug_selector(|| "kb-toolbar".into())
        .occlude()
        .w_full()
        .h(px(HEIGHT))
        .flex()
        .items_center()
        .bg(delu::color(Token::Paper2))
        .border_t_1()
        .border_color(delu::color(Token::Rule))
        .child(
            div()
                .id("kb-toolbar-scroll")
                .flex()
                .items_center()
                .flex_1()
                .min_w_0()
                .overflow_x_scroll()
                .pl(px(2.))
                .children(scroll),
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
                AddBlock, TurnInto, Bold, Italic, Highlight, WikiLink, Todo, Unnest, Nest, MoveUp,
                MoveDown, Undo, Redo
            ]
        );
        assert_eq!(fixed(ToolbarMode::Full), vec![CheckMe, HideKeyboard]);
    }

    #[test]
    fn reduced_mode_is_bold_italic_link_undo_redo_done() {
        use ToolKey::*;
        assert_eq!(
            keys(ToolbarMode::Reduced),
            vec![Bold, Italic, WikiLink, Undo, Redo]
        );
        assert_eq!(fixed(ToolbarMode::Reduced), vec![Done, HideKeyboard]);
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
}
