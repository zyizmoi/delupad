//! Layout-only reflow for the text drag: units (words with their trailing
//! spaces), their advances from the shaped line, and a greedy row break at a
//! width. No shaping, no document edit: the drag paints these positions and
//! drops through `Core::move_range` when the pointer is released.
//!
//! This is the first-pass geometry for left-to-right paragraphs on one hard
//! line. A soft break, an inline object, bidirectional text or a paragraph that
//! already wraps differently from this greedy pass is left to the caller to
//! recognise; it then keeps the plain lift without the live reflow.

use gpui::{LineLayout, Pixels, Point, px};
use std::ops::Range;

/// One paint unit: a word and the spaces after it, or the spaces alone. A
/// selection boundary splits a word, so a partial selection is exact.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Unit {
    /// Byte range in the block's text.
    pub range: Range<usize>,
    /// Advance of the unit in the shaped line, spaces included.
    pub width: Pixels,
    /// Row in the layout that last placed it.
    pub row: u16,
    /// Top-left of the unit in the paragraph, before the element origin.
    pub at: Point<Pixels>,
}

/// Split `text` into units at spaces and at the selection edges. Widths come
/// from the already-shaped `line` (`x_for_index`): no shaping per frame.
pub(super) fn units(text: &str, line: &LineLayout, selection: Range<usize>) -> Vec<Unit> {
    let start_x = |i: usize| line.x_for_index(i.min(text.len()));
    ranges(text, selection)
        .into_iter()
        .map(|range| Unit {
            width: start_x(range.end) - start_x(range.start),
            range,
            row: 0,
            at: Point::default(),
        })
        .collect()
}

/// The byte ranges of the units: a boundary at every whitespace transition and
/// at both selection edges, so a partially selected word is split exactly.
pub(super) fn ranges(text: &str, selection: Range<usize>) -> Vec<Range<usize>> {
    let mut bounds = vec![
        0,
        text.len(),
        selection.start.min(text.len()),
        selection.end.min(text.len()),
    ];
    let mut prev_space = true;
    for (i, c) in text.char_indices() {
        let space = c.is_whitespace();
        if i > 0 && space != prev_space {
            bounds.push(i);
        }
        prev_space = space;
    }
    bounds.sort_unstable();
    bounds.dedup();
    bounds
        .windows(2)
        .filter(|w| w[0] < w[1])
        .map(|w| w[0]..w[1])
        .collect()
}

/// The unit indices the selection covers. The selection is exact in the unit
/// boundaries from [`units`], so these are whole units.
pub(super) fn run(units: &[Unit], selection: Range<usize>) -> Range<usize> {
    let start = units
        .iter()
        .position(|u| u.range.end > selection.start)
        .unwrap_or(units.len());
    let end = units
        .iter()
        .position(|u| u.range.start >= selection.end)
        .unwrap_or(units.len());
    start..end.max(start)
}

/// Where the insertion at `offset` goes among the units without the run:
/// before the unit that contains or follows the offset.
pub(super) fn insertion(units: &[Unit], offset: usize) -> usize {
    units
        .iter()
        .position(|u| u.range.end > offset)
        .unwrap_or(units.len())
}

/// Greedy break of `units` at `width`, in place, returning the row count.
/// Spaces at a wrap are dropped at the line end (they take no room) and kept
/// mid-line, as the editor's wrapper does for Latin text.
pub(super) fn place(units: &mut [Unit], width: Pixels, line_height: Pixels) -> usize {
    let mut row = 0usize;
    let mut x = px(0.);
    for u in units {
        if x > px(0.) && x + u.width > width {
            row += 1;
            x = px(0.);
        }
        u.row = row as u16;
        u.at = Point::new(x, px(row as f32 * f32::from(line_height)));
        x += u.width;
    }
    row + 1
}

/// The target unit sequence: the run removed from its old place and put at
/// `at` among the remaining units.
pub(super) fn target(units: &[Unit], run: Range<usize>, at: usize) -> Vec<Unit> {
    let mut out = Vec::with_capacity(units.len());
    let mut inserted = false;
    for (i, u) in units.iter().enumerate() {
        if i == at {
            out.extend_from_slice(&units[run.clone()]);
            inserted = true;
        }
        if run.contains(&i) {
            continue;
        }
        out.push(u.clone());
    }
    if !inserted {
        out.extend_from_slice(&units[run]);
    }
    out
}

/// The block range the lifted run hides from the paragraph: from the first
/// run unit's start to the last run unit's end.
pub(super) fn hidden(units: &[Unit], run: Range<usize>) -> Range<usize> {
    match (units.get(run.start), units.get(run.end.saturating_sub(1))) {
        (Some(a), Some(b)) if run.start < run.end => a.range.start..b.range.end,
        _ => 0..0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unit(range: Range<usize>, width: f32) -> Unit {
        Unit {
            range,
            width: px(width),
            row: 0,
            at: Point::default(),
        }
    }

    #[test]
    fn units_split_at_spaces_and_the_selection() {
        let text = "one  two three";
        assert_eq!(
            ranges(text, 6..9),
            vec![0..3, 3..5, 5..6, 6..8, 8..9, 9..15]
        );
        assert_eq!(ranges("中文 字", 0..0), vec![0..6, 6..7, 7..10]);
    }

    #[test]
    fn the_greedy_break_wraps_and_keeps_advances() {
        let mut u = vec![
            unit(0..4, 40.),
            unit(4..8, 40.),
            unit(8..12, 40.),
            unit(12..16, 40.),
        ];
        assert_eq!(place(&mut u, px(100.), px(20.)), 2);
        assert_eq!(u[0].at, Point::new(px(0.), px(0.)));
        assert_eq!(u[1].at, Point::new(px(40.), px(0.)));
        assert_eq!(u[2].at, Point::new(px(0.), px(20.)));
        assert_eq!(u[3].at, Point::new(px(40.), px(20.)));
    }

    #[test]
    fn the_run_moves_to_the_insertion() {
        let u: Vec<Unit> = (0..4).map(|i| unit(i * 4..i * 4 + 4, 10.)).collect();
        let run = 1..2;
        let base: Vec<Unit> = [&u[0], &u[2], &u[3]].into_iter().cloned().collect();
        let at = insertion(&base, 8);
        assert_eq!(at, 1);
        let t = target(&u, run.clone(), at);
        assert_eq!(
            t.iter().map(|x| x.range.start).collect::<Vec<_>>(),
            vec![0, 4, 8, 12]
        );
        assert_eq!(hidden(&u, run), 4..8);
    }
}
