#![allow(
    dead_code,
    reason = "legacy drag helper retained for the preview word table"
)]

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
use delu_doc::editor::words::joints;
use gpui::{LineLayout, Pixels, Point, point, px};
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

/// The most shaped glyph clusters one paragraph may glide per glyph. Past it the caller keeps
/// the word units: the glyph table stays bounded (about 2,400 entries, one long paragraph).
pub(super) const MAX_CLUSTERS: usize = 2400;

/// One shaped glyph cluster: a glyph and the bytes it covers (a ligature's two letters, or a
/// base and the marks that share its source byte), placed relative to its word unit.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Cluster {
    pub range: Range<usize>,
    /// Index into the word units the cluster was measured against.
    pub unit: usize,
    /// x from the unit's first painted glyph in the shaped line.
    pub dx: Pixels,
    /// Paint-order rank among its unit's clusters (0-based).
    pub letter: usize,
    /// The cluster's own advance in the shaped line, px.
    pub advance: Pixels,
}

/// The shaped line's glyph clusters, sorted by byte range for the paint lookup. No shaping:
/// they come from the line the editor already laid out. A glyph and the next glyphs that share
/// its source byte are one cluster; the cluster's range runs to the next cluster's start, so a
/// ligature covers both of its letters and is never split. `dx` and `advance` follow paint
/// order; callers keep right-to-left text on the word table, where advances run backwards.
/// Returns more than [`MAX_CLUSTERS`] entries when the paragraph is past the bound; the caller
/// decides to snap.
pub(super) fn clusters(line: &LineLayout, text_len: usize, units: &[Unit]) -> Vec<Cluster> {
    if units.is_empty() || text_len == 0 {
        return Vec::new();
    }
    let mut starts: Vec<usize> = line
        .runs
        .iter()
        .flat_map(|run| run.glyphs.iter().map(|g| g.index))
        .filter(|i| *i < text_len)
        .collect();
    starts.sort_unstable();
    starts.dedup();
    if starts.is_empty() {
        return Vec::new();
    }
    let mut used = vec![false; starts.len()];
    let mut order: Vec<(usize, Pixels)> = Vec::with_capacity(starts.len());
    for run in &line.runs {
        for glyph in &run.glyphs {
            let Ok(si) = starts.binary_search(&glyph.index) else {
                continue;
            };
            if std::mem::replace(&mut used[si], true) {
                continue;
            }
            order.push((glyph.index, glyph.position.x));
        }
    }
    let unit_of = |index: usize| -> Option<usize> {
        let u = units.partition_point(|u| u.range.end <= index);
        units.get(u).filter(|u| u.range.contains(&index)).map(|_| u)
    };
    let mut first_x: Vec<Option<Pixels>> = vec![None; units.len()];
    for &(index, x) in &order {
        if let Some(u) = unit_of(index)
            && first_x[u].is_none()
        {
            first_x[u] = Some(x);
        }
    }
    let mut letters = vec![0usize; units.len()];
    let mut out: Vec<Cluster> = Vec::with_capacity(order.len());
    for (oi, &(index, x)) in order.iter().enumerate() {
        let Some(unit) = unit_of(index) else {
            continue;
        };
        let Some(fx) = first_x[unit] else {
            continue;
        };
        let Ok(si) = starts.binary_search(&index) else {
            continue;
        };
        let end = starts.get(si + 1).copied().unwrap_or(text_len);
        if end <= index || end > units[unit].range.end {
            continue;
        }
        let next_same = order
            .get(oi + 1)
            .filter(|&&(ni, _)| unit_of(ni) == Some(unit))
            .map(|&(_, nx)| nx);
        let advance = match next_same {
            Some(nx) => nx - x,
            None => line.x_for_index(units[unit].range.end.min(text_len)) - x,
        };
        let letter = letters[unit];
        letters[unit] += 1;
        out.push(Cluster {
            range: index..end,
            unit,
            dx: x - fx,
            letter,
            advance,
        });
    }
    out.sort_unstable_by_key(|c| c.range.start);
    out
}

/// The byte ranges of the units: a boundary at every whitespace transition, between
/// Chinese and Japanese words and at both selection edges, so a partially selected word is
/// split exactly.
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
    bounds.extend(joints(text));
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
    units.partition_point(|u| u.range.end <= offset)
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

/// Lay a run out from the space the opening leaves on its slot's row. The
/// first row starts at `start_x` and ends at the column's right edge; every
/// later row starts at the column's left edge. This is the shape the drop
/// will have, and the shape the carried run takes while held.
pub(super) fn place_run(
    units: &mut [Unit],
    width: Pixels,
    line_height: Pixels,
    start_x: Pixels,
    start_row: u16,
) -> usize {
    let mut row = start_row as usize;
    let mut x = start_x;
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
            let x = base.get(insert).map_or_else(
                || base.last().map_or(px(0.), |u| u.at.x + u.width),
                |u| u.at.x,
            );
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

/// The row under `y`, from the stable painted layout. A point exactly on a
/// row boundary belongs to the lower row.
fn nearest_row(base: &[Unit], line_height: Pixels, y: Pixels) -> Option<u16> {
    let rows = {
        let mut v: Vec<u16> = base.iter().map(|u| u.row).collect();
        v.sort_unstable();
        v.dedup();
        v
    };
    let y = f32::from(y);
    let lh = f32::from(line_height);
    // A row owns `[row * line_height, (row + 1) * line_height)`: a point exactly on a
    // row's bottom edge is the next row's top, the rule `caret_for` uses. Comparing
    // against the row centres made a y exactly on an edge a float tie, and a one-ulp
    // difference between the painted row top and `row * line_height` chose the row
    // above in a parallel run (the drop then landed one row high).
    for row in &rows {
        if y < (*row as f32 + 1.) * lh || lh <= 0. {
            return Some(*row);
        }
    }
    rows.last().copied()
}

/// A byte offset is a word edge when a space or an end of text is on either
/// side of it. Painted units can start inside a word at a wrap or a selection
/// edge, so a unit boundary alone is not enough.
pub(super) fn is_word_edge(text: &str, offset: usize) -> bool {
    // An offset inside a multi-byte character is no edge (and would panic the slices, A02-04).
    text.is_char_boundary(offset)
        && (offset == 0
            || offset == text.len()
            || text[..offset]
                .chars()
                .next_back()
                .is_some_and(char::is_whitespace)
            || text[offset..]
                .chars()
                .next()
                .is_some_and(char::is_whitespace))
}

/// The one insertion slot for a drag: the word edge nearest the pointer on
/// its painted row. The gap, the carried run and the drop all read this slot;
/// no sticky gap or candidate scan can move it after the fact.
pub(super) fn word_edge_slot(
    base: &[Unit],
    text: &str,
    line_height: Pixels,
    x: Pixels,
    y: Pixels,
) -> Option<usize> {
    let row = nearest_row(base, line_height, y)?;
    let mut best: Option<(usize, f32)> = None;
    for (i, u) in base.iter().enumerate().filter(|(_, u)| u.row == row) {
        for (slot, at_x) in [(i, u.at.x), (i + 1, u.at.x + u.width)] {
            if slot > base.len() || !is_word_edge(text, offset_at(base, text.len(), slot)) {
                continue;
            }
            let dist = (f32::from(x) - f32::from(at_x)).abs();
            if best.is_none_or(|(_, previous)| dist < previous) {
                best = Some((slot, dist));
            }
        }
    }
    best.map(|(slot, _)| slot)
}

/// The byte offset of insertion slot `at` in `base`, or the end of the text.
pub(super) fn offset_at(base: &[Unit], text_len: usize, at: usize) -> usize {
    base.get(at).map_or(text_len, |u| u.range.start)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A02-04: an offset inside a multi-byte character is no edge, not a panic.
    #[test]
    fn an_offset_inside_a_character_is_not_a_word_edge() {
        let t = "café au lait";
        assert!(!is_word_edge(t, 4), "inside é");
        assert!(is_word_edge(t, 5), "after café");
        assert!(is_word_edge(t, 0));
        assert!(is_word_edge(t, t.len()));
        assert!(!is_word_edge(t, t.len() + 1));
        assert!(!is_word_edge("中文", 1));
    }

    #[test]
    fn a_point_on_a_rows_bottom_edge_is_the_next_rows_top() {
        let mut a = unit(0..4, 10.);
        a.at = Point::new(px(0.), px(0.));
        let mut b = unit(4..8, 10.);
        b.row = 1;
        b.at = Point::new(px(0.), px(20.));
        let base = [a, b];
        let lh = px(20.);
        assert_eq!(nearest_row(&base, lh, px(0.)), Some(0));
        assert_eq!(nearest_row(&base, lh, px(19.9)), Some(0));
        // Exactly on row 0's bottom edge: row 1, not a centre distance tie.
        assert_eq!(nearest_row(&base, lh, px(20.)), Some(1));
        assert_eq!(nearest_row(&base, lh, px(39.9)), Some(1));
        assert_eq!(nearest_row(&base, lh, px(40.)), Some(1));
        assert_eq!(nearest_row(&base, lh, px(-5.)), Some(0));
    }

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
        let text = "one two three four";
        let mut u = vec![
            unit(0..3, 20.),
            unit(4..7, 20.),
            unit(10..15, 20.),
            unit(16..19, 20.),
        ];
        place(&mut u, px(200.), px(20.));
        let mut last = 0;
        for x in (-20..140).step_by(2) {
            let slot = word_edge_slot(&u, text, px(20.), px(x as f32), px(5.)).unwrap();
            let at = offset_at(&u, text.len(), slot);
            assert!(at >= last, "slot went backwards at x={x}: {last} -> {at}");
            last = at;
        }
        assert_eq!(
            word_edge_slot(&u, text, px(20.), px(500.), px(5.)),
            Some(4),
            "past the row end maps to the row end, not its start"
        );
        assert_eq!(word_edge_slot(&u, text, px(20.), px(-10.), px(5.)), Some(0));
    }

    #[test]
    fn the_drag_slot_is_always_a_word_edge() {
        let mut u = vec![
            unit(0..4, 20.),
            unit(4..8, 20.),
            unit(8..12, 20.),
            unit(12..16, 20.),
        ];
        place(&mut u, px(200.), px(20.));
        let text = "one two three four";
        for x in [-20., 0., 19., 20., 39., 50., 79., 100., 500.] {
            let slot = word_edge_slot(&u, text, px(20.), px(x), px(5.)).expect("a slot");
            let offset = offset_at(&u, text.len(), slot);
            assert!(
                is_word_edge(text, offset),
                "x={x} resolved to the inside of a word: {offset}"
            );
        }
    }

    #[test]
    fn clusters_keep_ligatures_whole_and_dedupe_shared_bytes() {
        use gpui::{FontId, GlyphId, ShapedGlyph, ShapedRun};
        let glyph = |index: usize, x: f32| ShapedGlyph {
            id: GlyphId(0),
            position: point(px(x), px(0.)),
            index,
            is_emoji: false,
        };
        let line = LineLayout {
            font_size: px(16.),
            width: px(36.),
            ascent: px(12.),
            descent: px(4.),
            runs: vec![
                ShapedRun {
                    font_id: FontId(0),
                    glyphs: vec![glyph(0, 0.), glyph(2, 24.), glyph(3, 30.)]
                        .into_iter()
                        .collect(),
                },
                ShapedRun {
                    font_id: FontId(1),
                    glyphs: vec![glyph(0, 0.)].into_iter().collect(),
                },
            ],
            len: 4,
        };
        let text = "fi x";
        let units = units(text, &line, 0..0);
        let got = clusters(&line, text.len(), &units);
        let ranges: Vec<Range<usize>> = got.iter().map(|c| c.range.clone()).collect();
        assert_eq!(
            ranges,
            vec![0..2, 2..3, 3..4],
            "the ligature stays one cluster"
        );
        assert_eq!(got[0].unit, 0);
        assert_eq!(got[0].dx, px(0.));
        assert_eq!(got[0].letter, 0);
        assert_eq!(got[2].unit, 2);
        assert_eq!(got[2].dx, px(0.));
    }

    #[test]
    fn clusters_split_combining_marks_with_their_base() {
        use gpui::{FontId, GlyphId, ShapedGlyph, ShapedRun};
        let glyph = |index: usize, x: f32| ShapedGlyph {
            id: GlyphId(0),
            position: point(px(x), px(0.)),
            index,
            is_emoji: false,
        };
        let text = "e\u{301}!";
        let line = LineLayout {
            font_size: px(16.),
            width: px(20.),
            ascent: px(12.),
            descent: px(4.),
            runs: vec![ShapedRun {
                font_id: FontId(0),
                glyphs: vec![glyph(0, 0.), glyph(0, 0.), glyph(3, 10.)]
                    .into_iter()
                    .collect(),
            }],
            len: text.len(),
        };
        let units = units(text, &line, 0..0);
        let got = clusters(&line, text.len(), &units);
        let ranges: Vec<Range<usize>> = got.iter().map(|c| c.range.clone()).collect();
        assert_eq!(
            ranges,
            vec![0..3, 3..4],
            "base+mark is one cluster, never split"
        );
    }

    #[test]
    fn clusters_are_single_glyphs_for_cjk() {
        use gpui::{FontId, GlyphId, ShapedGlyph, ShapedRun};
        let glyph = |index: usize, x: f32| ShapedGlyph {
            id: GlyphId(0),
            position: point(px(x), px(0.)),
            index,
            is_emoji: false,
        };
        let text = "漢字字";
        let line = LineLayout {
            font_size: px(16.),
            width: px(48.),
            ascent: px(12.),
            descent: px(4.),
            runs: vec![ShapedRun {
                font_id: FontId(0),
                glyphs: vec![glyph(0, 0.), glyph(3, 16.), glyph(6, 32.)]
                    .into_iter()
                    .collect(),
            }],
            len: text.len(),
        };
        let units = units(text, &line, 0..0);
        let got = clusters(&line, text.len(), &units);
        let ranges: Vec<Range<usize>> = got.iter().map(|c| c.range.clone()).collect();
        assert_eq!(ranges, vec![0..3, 3..6, 6..9], "one cluster per CJK glyph");
        assert_eq!(got[1].dx, px(16.));
        assert_eq!(got[1].advance, px(16.));
    }

    #[test]
    fn clusters_past_the_cap_are_reported_for_the_caller_to_snap() {
        use gpui::{FontId, GlyphId, ShapedGlyph, ShapedRun};
        let n = MAX_CLUSTERS + 1;
        let text = "a".repeat(n);
        let glyphs: Vec<ShapedGlyph> = (0..n)
            .map(|i| ShapedGlyph {
                id: GlyphId(0),
                position: point(px(i as f32 * 8.), px(0.)),
                index: i,
                is_emoji: false,
            })
            .collect();
        let line = LineLayout {
            font_size: px(16.),
            width: px(n as f32 * 8.),
            ascent: px(12.),
            descent: px(4.),
            runs: vec![ShapedRun {
                font_id: FontId(0),
                glyphs: glyphs.into_iter().collect(),
            }],
            len: text.len(),
        };
        let units = units(&text, &line, 0..0);
        let got = clusters(&line, text.len(), &units);
        assert_eq!(
            got.len(),
            n,
            "past-cap clusters are reported, not truncated"
        );
        assert!(got.len() > MAX_CLUSTERS);
    }
}
