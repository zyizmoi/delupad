//! The glyph gutter (design-notes 11.4): one kind glyph per note at the top of its block, a 26 px
//! tile with a 48 px hit area, 32 px wide on a phone and 44 px on a tablet. Your own notes show
//! the pear tile.

use std::rc::Rc;

use delu_annot::Kind;
use gpui::{
    AnyElement, App, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement,
    Styled, Window, div, px,
};

use crate::delu_reader::kinds;
use crate::delu_theme::{self as delu, Token};

/// Drawn tile size.
pub(crate) const TILE: f32 = 26.;
/// Space between two tiles of one gutter (the mockup's `.gl` gap).
pub(crate) const GAP: f32 = 6.;
/// Hit area.
pub(crate) const HIT: f32 = 48.;
/// Gutter width on a phone.
pub(crate) const WIDTH_COMPACT: f32 = 32.;
/// Gutter width on a tablet.
pub(crate) const WIDTH_MEDIUM: f32 = 44.;

/// What a glyph stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum GlyphKind {
    /// A note from Delu.
    Reader(Kind),
    /// Your own note or highlight: the pear tile.
    Own,
}

/// One glyph: its id, the y of the top of its block (gutter-relative) and its look.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct GutterItem {
    /// The annotation id.
    pub(crate) id: String,
    /// Top of the block that holds the anchor.
    pub(crate) y: f32,
    /// What it shows.
    pub(crate) kind: GlyphKind,
    /// Whether its note is open.
    pub(crate) selected: bool,
}

/// Pushes glyphs down so that no two tiles overlap (6 px apart), keeping the order of `ys`.
/// `above` is one tile already drawn above the gutter (its top, such as the comments' failure
/// marker): the first glyph keeps the same 6 px from it, and the ones too close to that glyph
/// follow. `None` leaves every `y` where it is.
pub(crate) fn stack_below(ys: &[f32], above: Option<f32>) -> Vec<f32> {
    let mut out: Vec<f32> = Vec::with_capacity(ys.len());
    let mut last = above;
    for y in ys {
        let min = last.map_or(f32::MIN, |p| p + TILE + GAP);
        out.push(y.max(min));
        last = out.last().copied();
    }
    out
}

/// The gutter width for a size class.
pub(crate) fn width_for(compact: bool) -> f32 {
    if compact { WIDTH_COMPACT } else { WIDTH_MEDIUM }
}

fn tile(item: &GutterItem) -> AnyElement {
    let (bg, line, glyph) = match item.kind {
        GlyphKind::Reader(k) => {
            let s = kinds::style(k);
            let h = s.hue();
            (h.tint, h.line, Some(s.glyph))
        }
        // design: `.dev .kg.k-you { background: var(--hl-mark) }`. Item 12: the
        // writer's own tile carries the pen-line glyph its kinds use, so it reads
        // as a note of yours, not a blank yellow square.
        GlyphKind::Own => (
            delu::color(Token::HlMark),
            delu::color(Token::HlInk),
            Some("pen-line"),
        ),
    };
    let mut d = div()
        .size(px(TILE))
        .rounded(px(6.))
        .bg(bg)
        .flex()
        .items_center()
        .justify_center();
    if item.selected {
        d = d.border_2().border_color(line);
    }
    match glyph {
        Some(g) => d
            .child(crate::design::icon(g, 16., line))
            .into_any_element(),
        None => d.into_any_element(),
    }
}

/// The gutter: a column `width` wide whose glyphs sit at their blocks' tops. `below` is a tile
/// already drawn above them (the comments' failure marker) that the first glyph clears by the
/// stacking rule. `on_pick` gets the id of the tapped one.
pub(crate) fn glyph_gutter(
    items: &[GutterItem],
    width: f32,
    below: Option<f32>,
    on_pick: Rc<dyn Fn(&str, &mut Window, &mut App)>,
) -> impl IntoElement {
    let ys = stack_below(&items.iter().map(|i| i.y).collect::<Vec<_>>(), below);
    let mut col = div().relative().flex_none().w(px(width)).h_full();
    for (n, (item, y)) in items.iter().zip(ys).enumerate() {
        let (id, p) = (item.id.clone(), on_pick.clone());
        // the 48 px hit area is centred on the 26 px tile and may stick out of the gutter
        col = col.child(
            div()
                .id(("glyph", n))
                .debug_selector(|| "glyph-hit".into())
                .absolute()
                .top(px(y - (HIT - TILE) / 2.))
                .left(px((width - HIT) / 2.))
                .w(px(HIT))
                .h(px(HIT))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                // the hit area sticks out over the text: a press on a glyph is not a press there
                .block_mouse_except_scroll()
                .on_click(move |_, window, cx| p(&id, window, cx))
                // the tile's own box, for a test that measures it against its block
                .child(
                    div()
                        .debug_selector({
                            let id = item.id.clone();
                            move || format!("glyph-tile-{id}")
                        })
                        .child(tile(item)),
                ),
        );
    }
    col
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stacking_keeps_order_and_clears_overlaps() {
        assert_eq!(stack_below(&[0., 10., 100.], None), vec![0., 32., 100.]);
        assert_eq!(stack_below(&[], None), Vec::<f32>::new());
        assert_eq!(stack_below(&[50.], None), vec![50.]);
    }

    #[test]
    fn a_marker_above_moves_only_the_tiles_it_reaches() {
        // the marker's tile top 11: a tile under it starts at 11 + 26 + 6
        assert_eq!(stack_below(&[10., 60.], Some(11.)), vec![43., 75.]);
        // a tile already clear of it keeps its block's top
        assert_eq!(stack_below(&[50.], Some(11.)), vec![50.]);
        // no marker: nothing moves
        assert_eq!(stack_below(&[10., 60.], None), vec![10., 60.]);
    }

    #[test]
    fn widths() {
        assert_eq!(width_for(true), 32.);
        assert_eq!(width_for(false), 44.);
    }
}
