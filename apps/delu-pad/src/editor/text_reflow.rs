//! Layout-only reflow for the text drag: units (words with their trailing
//! spaces), their advances from the shaped line, and a greedy row break at a
//! width. No shaping, no document edit: the drag paints these positions and
//! drops through `Core::move_range` when the pointer is released.
//!
//! This is the first-pass geometry for left-to-right paragraphs on one hard
//! line. A soft break, an inline object, bidirectional text or a paragraph that
//! already wraps differently from this greedy pass is left to the caller to
//! recognise; it then keeps the plain lift without the live reflow.

use super::text::TextLayout;
use gpui::{Bounds, LineLayout, Pixels, Point, point, px, size};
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
    /// A synthetic row break before this unit (gap rows).
    pub break_before: bool,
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
            break_before: false,
        })
        .collect()
}

/// Units whose rows are the block's painted rows. The drag's speculative gap
/// must open on the row the glyphs were painted in, not a greedy re-wrap that
/// breaks at a different word and puts the gap one line high.
pub(super) fn units_painted(
    text: &str,
    line: &LineLayout,
    layout: &TextLayout,
    selection: Range<usize>,
) -> Vec<Unit> {
    let start_x = |i: usize| line.x_for_index(i.min(text.len()));
    let mut cuts = vec![
        0,
        text.len(),
        selection.start.min(text.len()),
        selection.end.min(text.len()),
    ];
    for r in ranges(text, selection) {
        cuts.push(r.start);
        cuts.push(r.end);
    }
    for r in layout.rows.iter() {
        cuts.push(r.range.start);
        cuts.push(r.range.end);
    }
    cuts.sort_unstable();
    cuts.dedup();
    cuts.retain(|i| *i <= text.len());
    cuts.windows(2)
        .filter(|w| w[0] < w[1])
        .map(|w| {
            let range = w[0]..w[1];
            let advance = start_x(range.end) - start_x(range.start);
            let row = layout
                .rows
                .iter()
                .position(|r| range.start >= r.range.start && range.start < r.range.end)
                .unwrap_or(0);
            let at = layout
                .rects_for(range.clone())
                .first()
                .map_or(Point::default(), |r| {
                    r.origin - layout.bounds.origin - point(px(0.), layout.rows[row].base_dy)
                });
            Unit {
                range,
                width: advance,
                row: row as u16,
                at,
                break_before: false,
            }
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
        if u.break_before && x > px(0.) {
            row += 1;
            x = px(0.);
        }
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

/// Place a gap among units already positioned by the painted layout. Unlike
/// `place`, this never re-wraps the paragraph from zero: base rows and x stay
/// where the glyphs were painted, and only the words after the gap move (down
/// a row when the gap pushes them past the column).
pub(super) fn place_gap(
    base: &[Unit],
    insert: usize,
    gap_rows: &[Pixels],
    width: Pixels,
    line_height: Pixels,
) -> Vec<Unit> {
    let insert = insert.min(base.len());
    let widths: &[Pixels] = if gap_rows.is_empty() {
        &[px(48.)]
    } else {
        gap_rows
    };
    let insert_row = base
        .get(insert)
        .or_else(|| base.last())
        .map_or(0, |u| u.row as usize);
    let mut out = Vec::with_capacity(base.len() + widths.len());
    let mut extra_rows = 0usize;
    let mut extra_x = px(0.);
    for i in 0..=base.len() {
        if i == insert {
            let x = base.get(insert).map_or(px(0.), |u| u.at.x);
            for (g, w) in widths.iter().enumerate() {
                let row = (insert_row + g + extra_rows) as u16;
                out.push(Unit {
                    range: usize::MAX..usize::MAX,
                    width: *w,
                    row,
                    at: point(x, px(f32::from(row) * f32::from(line_height))),
                    break_before: g > 0,
                });
            }
            extra_x = widths[0];
            extra_rows += widths.len().saturating_sub(1);
        }
        let Some(u) = base.get(i) else {
            break;
        };
        let mut row = u.row as usize + extra_rows;
        let mut x = u.at.x + extra_x;
        if x > px(0.) && x + u.width > width {
            row += 1;
            x = px(0.);
            extra_rows += 1;
            extra_x = px(0.);
        }
        let mut placed = u.clone();
        placed.row = row as u16;
        placed.at = point(x, px(row as f32 * f32::from(line_height)));
        out.push(placed);
    }
    out
}

/// The insertion slot under a pointer, read from the stable source-closed
/// `base` layout (the run is already removed and the gap is not in it).
/// `sticky` holds the currently open gap slots; a pointer inside one keeps
/// `current`, so a gap that moves words under the pointer cannot feed back
/// into its own position. Past the last word on a row the slot is that row's
/// end, never the row's start.
pub(super) fn slot_at(
    base: &[Unit],
    line_height: Pixels,
    x: Pixels,
    y: Pixels,
    current: Option<usize>,
    sticky: &[Bounds<Pixels>],
) -> Option<usize> {
    if base.is_empty() {
        return Some(0);
    }
    if let Some(at) = current {
        let p = point(x, y);
        let pad = px(2.);
        if sticky.iter().any(|b| {
            Bounds::new(
                b.origin - point(pad, pad),
                b.size + size(pad * 2., pad * 2.),
            )
            .contains(&p)
        }) {
            return Some(at.min(base.len()));
        }
    }
    // The nearest row wins; a point above or below the paragraph still maps
    // to the nearest row instead of the first row's start.
    let rows: Vec<u16> = {
        let mut v: Vec<u16> = base.iter().map(|u| u.row).collect();
        v.sort_unstable();
        v.dedup();
        v
    };
    // A pointer exactly on a row boundary belongs to the row below: `min_by`
    // keeps the first row on a tie, which put a cross-block gap one line high.
    let row = *rows
        .iter()
        .min_by(|a, b| {
            let da = (y - (px(**a as f32 * f32::from(line_height)) + line_height / 2.)).abs();
            let db = (y - (px(**b as f32 * f32::from(line_height)) + line_height / 2.)).abs();
            f32::from(da)
                .total_cmp(&f32::from(db))
                .then_with(|| b.cmp(a))
        })
        .unwrap_or(&0);
    // One slot for paint and drop: a word edge that leaves the glyph under
    // the pointer on the left of the gap, never a caret inside that word.
    let mut at = None;
    let mut last = None;
    for (i, u) in base.iter().enumerate() {
        if u.row != row {
            continue;
        }
        last = Some(i);
        if at.is_some() {
            continue;
        }
        if x <= u.at.x {
            at = Some(i);
        } else if x < u.at.x + u.width {
            at = Some(i + 1);
        }
    }
    Some(at.or_else(|| last.map(|i| i + 1)).unwrap_or(0))
}

/// `slot_at` followed by one space unit is still a caret inside a gap; move
/// past whitespace so the painted gap and the drop share a word edge.
pub(super) fn slot_at_word_edge(
    base: &[Unit],
    text: &str,
    line_height: Pixels,
    x: Pixels,
    y: Pixels,
    current: Option<usize>,
    sticky: &[Bounds<Pixels>],
) -> Option<usize> {
    if base.first().is_some_and(|u| x <= u.at.x + px(1.)) {
        return Some(0);
    }
    let slot = slot_at(base, line_height, x, y, current, sticky)?;
    let starts_at = base.get(slot).map_or(text.len(), |u| u.range.start);
    let space = text
        .get(starts_at..)
        .and_then(|s| s.chars().next())
        .is_some_and(char::is_whitespace);
    Some(if space && slot > 0 {
        (slot + 1).min(base.len())
    } else {
        slot
    })
}

/// The byte offset of insertion slot `at` in `base`, or the end of the text.
pub(super) fn offset_at(base: &[Unit], text_len: usize, at: usize) -> usize {
    base.get(at).map_or(text_len, |u| u.range.start)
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
            break_before: false,
        }
    }

    #[test]
    fn units_split_at_spaces_and_the_selection() {
        let text = "one  two three";
        assert_eq!(
            ranges(text, 6..9),
            vec![0..3, 3..5, 5..6, 6..8, 8..9, 9..14]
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

    #[test]
    fn a_sweep_across_a_row_is_monotonic_and_past_the_end_is_the_end() {
        let mut u = vec![
            unit(0..4, 20.),
            unit(4..8, 20.),
            unit(8..12, 20.),
            unit(12..16, 20.),
        ];
        place(&mut u, px(200.), px(20.));
        let mut last = 0;
        for x in (-20..140).step_by(2) {
            let at = slot_at(&u, px(20.), px(x as f32), px(5.), None, &[]).unwrap();
            assert!(at >= last, "slot went backwards at x={x}: {last} -> {at}");
            last = at;
        }
        assert_eq!(
            slot_at(&u, px(20.), px(500.), px(5.), None, &[]),
            Some(4),
            "past the row end maps to the row end, not its start"
        );
        assert_eq!(slot_at(&u, px(20.), px(-10.), px(5.), None, &[]), Some(0));
    }

    #[test]
    fn a_pointer_inside_the_open_gap_keeps_the_current_slot() {
        let u: Vec<Unit> = (0..4).map(|i| unit(i * 4..i * 4 + 4, 20.)).collect();
        let gap = Bounds::new(point(px(40.), px(0.)), size(px(40.), px(20.)));
        assert_eq!(
            slot_at(&u, px(20.), px(50.), px(5.), Some(2), &[gap]),
            Some(2),
            "the pointer inside the gap sticks to its slot"
        );
        assert_eq!(
            slot_at(&u, px(20.), px(100.), px(5.), Some(2), &[gap]),
            Some(4),
            "past the gap and row end moves on"
        );
    }
}
