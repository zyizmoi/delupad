//! Custom GPUI element that lays out and paints one block's rich text, its
//! selection, caret and IME marked range. Layout results are written into a
//! shared cache that the editor uses for hit-testing and caret navigation.

use crate::editor::bidi;
use crate::editor::core::Pos;
use crate::editor::math;
use crate::editor_theme::{self as theme, Theme, craft};
use crate::model::{Align, BlockId, Marks, RichText};
use gpui::*;
use rustc_hash::FxHasher;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::ops::{Deref, DerefMut};
use std::rc::Rc;

#[cfg(test)]
thread_local! {
    /// The tint quads painted since the last take: block id, carried byte range
    /// and window bounds. The acceptance test needs the range, which the glyph
    /// probe cannot see.
    static TINT_PROBE: RefCell<Vec<(u64, Range<usize>, Bounds<Pixels>)>> =
        const { RefCell::new(Vec::new()) };
}

/// Tests: the tint quads painted since the last call.
#[cfg(test)]
pub(crate) fn take_tint_probe() -> Vec<(u64, Range<usize>, Bounds<Pixels>)> {
    TINT_PROBE.with(|p| std::mem::take(&mut *p.borrow_mut()))
}

/// One visual (wrapped) row of a block.
#[derive(Clone, Debug)]
pub struct Row {
    /// Byte range in the block text.
    pub range: Range<usize>,
    /// Index of the hard line (split on `\n`).
    pub hard: usize,
    /// Top of the row relative to the element origin.
    pub y: Pixels,
    /// Row height: the line height, or more when an equation sticks out.
    pub h: Pixels,
    /// Offset of the text line box (`line_height` tall) inside the row.
    pub base_dy: Pixels,
    /// x of the row start inside the unwrapped hard-line layout.
    pub x0: Pixels,
    /// x of the row end there.
    pub x1: Pixels,
    /// Horizontal offset from alignment.
    pub align_dx: Pixels,
}

/// The rows of a block paint walks this frame: the ones the content mask shows.
///
/// The note page opts every block into it ([`RichTextElement::window_rows`]); the element
/// resolves the range from the mask in `prepaint`, because only it has the block's row heights
/// for the frame. Every other caller paints its whole block, as before, and a block whose rows
/// all fit in view is a window of all its rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RowWindow {
    /// First row of the block (0 = its first).
    pub first: usize,
    /// Rows built and painted.
    pub count: usize,
}

/// [`TextLayout::painted_lines`]: walks the painted rows, emitting one group per hard line
/// as `(line, first row of the line painted, rows painted, offset into the line's tops)`.
struct PaintedLines<'a> {
    rows: &'a [Row],
    first_row: usize,
    line_rows: &'a [LineRows],
    i: usize,
    end: usize,
}

impl Iterator for PaintedLines<'_> {
    type Item = (usize, usize, usize, usize);

    fn next(&mut self) -> Option<Self::Item> {
        if self.i >= self.end {
            return None;
        }
        let hi = self.rows[self.i].hard;
        let mut next = self.i + 1;
        while next < self.end && self.rows[next].hard == hi {
            next += 1;
        }
        let line_first = self.line_rows.get(hi).map_or(0, |l| l.first);
        // The tops of a line start at the first row this frame built for it.
        let built_first = line_first.max(self.first_row);
        let g = self.first_row + self.i;
        let item = (hi, g - line_first, next - self.i, g - built_first);
        self.i = next;
        Some(item)
    }
}

#[derive(Clone)]
pub struct TextLayout {
    pub bounds: Bounds<Pixels>,
    pub lines: Rc<Vec<(usize, WrappedLine)>>,
    /// The rows this layout built: the window's, or a whole block's for a caller that did
    /// not opt into a window. Their `y` is absolute within the block.
    pub rows: Rc<Vec<Row>>,
    /// Row tops (relative to the element) per hard line, aligned with `rows`: the window's
    /// rows from each line, for `WrappedLine::paint_rows`.
    pub tops: Rc<Vec<Vec<Pixels>>>,
    pub line_height: Pixels,
    /// The element's width and alignment: a virtual row outside the window derives its
    /// `align_dx` from them.
    pub width: Pixels,
    pub align: Align,
    /// Laid out as code (monospace).
    pub mono: bool,
    /// Equations: byte offset and window bounds of the view (the clickable,
    /// highlighted box).
    pub eqs: Vec<(usize, Bounds<Pixels>)>,
    /// 按钮: byte offset and window bounds of the button box.
    pub buttons: Vec<(usize, Bounds<Pixels>)>,
    /// What this frame painted: the mask's rows. `None` for a whole-block caller.
    pub window: Option<RowWindow>,
    /// First built row of the block (0 for a whole-block layout).
    pub first_row: usize,
    /// The block's visual rows, built or not.
    pub total_rows: usize,
    /// Per hard line: first row, top, height, rows, uniform.
    line_rows: Rc<Vec<LineRows>>,
    /// The History scrub morph side data of this layout (slice 2): the blend
    /// table and the older side's shaped lines. `None` unless this block
    /// blends between two versions.
    pub morph: Option<Rc<MorphPrepared>>,
}

/// The older side of a scrub blend, shaped beside this block's own text: the
/// morph table both sides' places came from, and the older lines to paint
/// (cut words and the crossfade). Carried by the layout cache with the block.
pub struct MorphPrepared {
    pub block: super::version_morph::MorphBlock,
    pub old_lines: Vec<super::version_morph::PreparedLine>,
}

impl TextLayout {
    /// This layout's blend heights (older, newer), for the scrub anchor's
    /// scroll compensation in the editor renderer.
    pub fn morph_heights(&self) -> Option<(Pixels, Pixels)> {
        self.morph.as_ref().map(|m| (m.block.h_old, m.block.h_new))
    }
}

/// The height a measured layout reports for blend `m.t`: the lerped morph
/// height when this layout carries a morph table, else its own height.
fn morph_height(p: &Prepared, m: Option<&MorphPaint>) -> Pixels {
    match (m, &p.morph) {
        (Some(m), Some(mp)) => super::version_morph::frame(&mp.block, m.t).height,
        _ => p.height,
    }
}

/// Builds the morph side data for one element layout (slice 2): places for
/// both shapings at this width, then the blend table. The element's own
/// lines are the newer side (the older side for `Closes`); `Changed` shapes
/// the older text again with this element's look. Word eligibility is the
/// caller's `words` plus the glyph-flow caps (`stream_glyphs_for`) on both
/// shapings; past them the table crossfades whole.
#[allow(
    clippy::too_many_arguments,
    reason = "one morph table per block layout; each input is a shaping fact"
)]
fn build_morph_prepared(
    id: BlockId,
    m: &MorphPaint,
    element_text: Option<&RichText>,
    new_text: &str,
    prepared: &Prepared,
    spec: &TextSpec,
    font_size: Pixels,
    wrap_width: Option<Pixels>,
    window: &Window,
) -> Option<Rc<MorphPrepared>> {
    use super::reflow_anim::stream_glyphs_for;
    use super::version_morph::{build, prepare_side};
    let lh = prepared.line_height;
    let (own_places, _own_h, own_glyphs) =
        super::version_morph::side_places(new_text, &prepared.lines, lh);
    let eligible =
        |text: &str, places: usize, glyphs: usize| stream_glyphs_for(text, places, glyphs);
    let (block, old_lines) = match &m.side {
        MorphSide::Changed(old) => {
            let runs = build_runs(old, spec, None, None);
            let shaped = window
                .text_system()
                .shape_text(old.text.clone().into(), font_size, &runs, wrap_width, None)
                .unwrap_or_default()
                .into_iter()
                .collect::<Vec<_>>();
            let (old_lines, old_places, h_old, old_glyphs) =
                prepare_side(old.text.as_str(), shaped, lh);
            let words = m.words
                && eligible(old.text.as_str(), old_places.len(), old_glyphs)
                && eligible(new_text, own_places.len(), own_glyphs);
            (
                build(
                    id,
                    Some(old.text.as_str()),
                    Some(new_text),
                    &old_places,
                    &own_places,
                    h_old,
                    prepared.height,
                    words,
                ),
                old_lines,
            )
        }
        MorphSide::Opens => {
            let words = m.words && eligible(new_text, own_places.len(), own_glyphs);
            (
                build(
                    id,
                    None,
                    Some(new_text),
                    &[],
                    &own_places,
                    px(0.),
                    prepared.height,
                    words,
                ),
                Vec::new(),
            )
        }
        MorphSide::Closes => {
            let _ = element_text;
            let words = m.words && eligible(new_text, own_places.len(), own_glyphs);
            (
                build(
                    id,
                    Some(new_text),
                    None,
                    &own_places,
                    &[],
                    prepared.height,
                    px(0.),
                    words,
                ),
                Vec::new(),
            )
        }
    };
    Some(Rc::new(MorphPrepared { block, old_lines }))
}

impl TextLayout {
    /// The global rows painted this frame: the mask's, inside the built (overdraw) range.
    pub fn window_range(&self) -> Range<usize> {
        match self.window {
            Some(w) => {
                let first = self.first_row + w.first.saturating_sub(self.first_row);
                first..first.saturating_add(w.count).min(self.total_rows)
            }
            None => 0..self.total_rows,
        }
    }

    /// The indices of `rows` painted: the paint window inside the built rows.
    fn painted(&self) -> Range<usize> {
        let Some(w) = self.window else {
            return 0..self.rows.len();
        };
        let start = w.first.saturating_sub(self.first_row).min(self.rows.len());
        start..start.saturating_add(w.count).min(self.rows.len())
    }

    /// The hard lines painted this frame (see [`PaintedLines`]). Lazy: painting is on the
    /// hot path and a block has a handful of lines.
    fn painted_lines(&self) -> PaintedLines<'_> {
        let painted = self.painted();
        PaintedLines {
            rows: &self.rows,
            first_row: self.first_row,
            line_rows: &self.line_rows,
            i: painted.start,
            end: painted.end,
        }
    }

    /// Wrapped rows per hard line, built or not.
    pub fn rows_per_line(&self) -> Vec<usize> {
        self.lines
            .iter()
            .map(|(_, l)| l.wrap_boundaries().len() + 1)
            .collect()
    }

    /// The hard line of a global row.
    fn line_of(&self, row: usize) -> Option<usize> {
        self.line_rows
            .partition_point(|l| l.first <= row)
            .checked_sub(1)
    }

    /// The top of `row`, relative to the block: exact within a line whose rows are the line
    /// height, the plain case; an object row outside the window is approximated.
    fn row_top(&self, row: usize) -> Pixels {
        let Some(li) = self.line_of(row) else {
            return px(0.);
        };
        let Some(line) = self.line_rows.get(li) else {
            return px(0.);
        };
        line.top + self.line_height * row.saturating_sub(line.first) as f32
    }

    /// The row at global index `ri`: the built row in the window, else a virtual one from the
    /// line extents and the hard line's wrap boundaries.
    fn row(&self, ri: usize) -> Option<Row> {
        if ri >= self.total_rows {
            return None;
        }
        if let Some(r) = ri
            .checked_sub(self.first_row)
            .and_then(|i| self.rows.get(i))
        {
            return Some(r.clone());
        }
        let li = self.line_of(ri)?;
        let line = *self.line_rows.get(li)?;
        let (start, wrapped) = self.lines.get(li)?;
        let local = ri - line.first;
        let (a, xa) = row_start_byte(wrapped, local, line.rtl);
        let (b, xb) = row_start_byte(wrapped, local + 1, line.rtl);
        let width = xb - xa;
        let align = if self.align == Align::Left && bidi::rtl_line(&wrapped.text) {
            Align::Right
        } else {
            self.align
        };
        let align_dx = match align {
            Align::Left => px(0.),
            Align::Center => ((self.width - width) / 2.).max(px(0.)),
            Align::Right => (self.width - width).max(px(0.)),
        };
        Some(Row {
            range: start + a..start + b,
            hard: li,
            y: self.row_top(ri),
            h: self.line_height,
            base_dy: px(0.),
            x0: xa,
            x1: xb,
            align_dx,
        })
    }

    /// The global row holding `index`: the caret at a wrap boundary belongs to the row that
    /// starts there (the caret after a wrap goes down).
    fn row_for(&self, index: usize) -> usize {
        if self.total_rows == 0 {
            return 0;
        }
        let Some(li) = self
            .lines
            .partition_point(|(start, _)| *start <= index)
            .checked_sub(1)
        else {
            return 0;
        };
        let Some((start, wrapped)) = self.lines.get(li) else {
            return 0;
        };
        let Some(line) = self.line_rows.get(li) else {
            return 0;
        };
        let local_byte = index.saturating_sub(*start);
        let row_local = if line.rtl {
            let mut starts: Vec<usize> = row_starts_given(wrapped, true)
                .into_iter()
                .map(|(b, _)| b)
                .collect();
            starts.push(wrapped.len());
            starts
                .partition_point(|b| *b <= local_byte)
                .saturating_sub(1)
        } else {
            wrapped.wrap_boundaries().partition_point(|b| {
                let g = &wrapped.unwrapped_layout.runs[b.run_ix].glyphs[b.glyph_ix];
                g.index <= local_byte
            })
        };
        (line.first + row_local.min(line.rows.saturating_sub(1)))
            .min(self.total_rows.saturating_sub(1))
    }

    /// The global row at a block-local `y`: the built window first (exact where the pointer
    /// is), else the line extents.
    pub(crate) fn row_at_y(&self, y: Pixels) -> usize {
        if self.total_rows == 0 {
            return 0;
        }
        if !self.rows.is_empty() {
            let rows = &self.rows;
            let last = &rows[rows.len() - 1];
            if y >= rows[0].y && y < last.y + last.h {
                let i = rows.partition_point(|r| r.y + r.h <= y);
                return (self.first_row + i.min(rows.len() - 1)).min(self.total_rows - 1);
            }
        }
        let li = self
            .line_rows
            .partition_point(|l| l.top <= y)
            .saturating_sub(1);
        let Some(line) = self.line_rows.get(li) else {
            return self.total_rows - 1;
        };
        let local = if y < line.top {
            0
        } else {
            let dy = f32::from(y - line.top);
            (dy / f32::from(self.line_height)).floor().max(0.) as usize
        };
        (line.first + local.min(line.rows.saturating_sub(1))).min(self.total_rows - 1)
    }

    /// The byte range of a visual row (a virtual one outside the built band too).
    pub(crate) fn row_range(&self, ri: usize) -> Option<Range<usize>> {
        self.row(ri).map(|r| r.range)
    }

    /// Caret position (top-left of the caret) relative to window.
    pub fn position_for(&self, index: usize) -> Point<Pixels> {
        self.position_in_row(self.row_for(index), index)
    }

    /// Caret position at a wrap boundary, drawn at the end of the row above
    /// instead of the start of the row below.
    pub fn position_at_row_end(&self, index: usize) -> Point<Pixels> {
        self.position_in_row(
            self.row_ending_at(index)
                .unwrap_or_else(|| self.row_for(index)),
            index,
        )
    }

    fn position_in_row(&self, ri: usize, index: usize) -> Point<Pixels> {
        let Some(r) = self.row(ri) else {
            return self.bounds.origin;
        };
        let x = self.x_in_row(&r, index) - r.x0 + r.align_dx;
        point(self.bounds.left() + x, self.bounds.top() + r.y + r.base_dy)
    }

    /// x of the caret before block offset `index` in the hard-line layout of
    /// row `r`. Right-to-left glyphs come in visual order (see `bidi`).
    fn x_in_row(&self, r: &Row, index: usize) -> Pixels {
        let (start, line) = &self.lines[r.hard];
        let i = index.saturating_sub(*start);
        let l = &line.unwrapped_layout;
        if self.line_rows[r.hard].rtl
            && let Some(x) = bidi::x_for_index(l, &line.text, r.x0..r.x1, i)
        {
            return x;
        }
        l.x_for_index(i)
    }

    /// Global row `ri` is followed by another row of the same hard line.
    pub fn row_wraps(&self, ri: usize) -> bool {
        matches!((self.row(ri), self.row(ri + 1)), (Some(r), Some(n)) if r.hard == n.hard)
    }

    /// The row that ends at `index`: a wrap boundary is the end of one row and
    /// the start of the next, so the caret decides which row it is drawn in.
    fn row_ending_at(&self, index: usize) -> Option<usize> {
        let ri = self.row_for(index);
        if ri == 0 {
            return None;
        }
        let prev = self.row(ri - 1)?;
        let cur = self.row(ri)?;
        (prev.hard == cur.hard && prev.range.end == index).then_some(ri - 1)
    }

    /// Row the caret is drawn in; `at_row_end` when it was placed at the end
    /// of a wrapped row.
    pub fn row_index_for_caret(&self, index: usize, at_row_end: bool) -> usize {
        match at_row_end.then(|| self.row_ending_at(index)).flatten() {
            Some(ri) => ri,
            None => self.row_for(index),
        }
    }

    /// `index` starts a wrapped row, so the caret may move to the end of the
    /// row above instead.
    pub fn starts_row(&self, index: usize) -> bool {
        let ri = self.row_for(index);
        if ri == 0 {
            return false;
        }
        let (Some(prev), Some(cur)) = (self.row(ri - 1), self.row(ri)) else {
            return false;
        };
        cur.range.start == index && prev.hard == cur.hard
    }

    /// The equation whose view contains a window-space point.
    pub fn equation_at(&self, p: Point<Pixels>) -> Option<usize> {
        self.eqs
            .iter()
            .find(|(_, b)| b.contains(&p))
            .map(|(ix, _)| *ix)
    }

    pub fn equation_bounds(&self, ix: usize) -> Option<Bounds<Pixels>> {
        self.eqs.iter().find(|(i, _)| *i == ix).map(|(_, b)| *b)
    }

    pub fn button_at(&self, p: Point<Pixels>) -> Option<usize> {
        self.buttons
            .iter()
            .find(|(_, b)| b.contains(&p))
            .map(|(ix, _)| *ix)
    }

    pub fn button_bounds(&self, ix: usize) -> Option<Bounds<Pixels>> {
        self.buttons.iter().find(|(i, _)| *i == ix).map(|(_, b)| *b)
    }

    /// Closest text index for a window-space point.
    pub fn index_for(&self, p: Point<Pixels>) -> usize {
        self.caret_for(p).0
    }

    /// Closest text index for a window-space point, and whether it is the end
    /// of the row (the caret is drawn there, not at the next row's start).
    pub fn caret_for(&self, p: Point<Pixels>) -> (usize, bool) {
        if self.total_rows == 0 {
            return (0, false);
        }
        let local_y = p.y - self.bounds.top();
        let ri = self.row_at_y(local_y);
        self.caret_in_row(ri, p.x)
    }

    pub fn index_in_row(&self, ri: usize, window_x: Pixels) -> usize {
        self.caret_in_row(ri, window_x).0
    }

    /// Closest text index in row `ri`, and whether it sits at the row's end.
    /// Both a CJK character and a space wrap at a glyph boundary, so the end
    /// of a row is a real caret stop of its own.
    pub fn caret_in_row(&self, ri: usize, window_x: Pixels) -> (usize, bool) {
        let Some(r) = self.row(ri) else {
            return (0, false);
        };
        let (start, line) = &self.lines[r.hard];
        let x = window_x - self.bounds.left() - r.align_dx + r.x0;
        let l = &line.unwrapped_layout;
        let rtl = if self.line_rows[r.hard].rtl {
            bidi::index_for_x(l, &line.text, r.x0..r.x1, x)
        } else {
            None
        };
        let ix = (start + rtl.unwrap_or_else(|| l.closest_index_for_x(x.max(px(0.)))))
            .clamp(r.range.start, r.range.end);
        (ix, self.row_wraps(ri) && ix == r.range.end)
    }

    /// Where each row starts in the block's text, painted or not.
    pub(super) fn row_starts(&self) -> Vec<usize> {
        (0..self.total_rows)
            .filter_map(|ri| Some(self.row(ri)?.range.start))
            .collect()
    }

    /// The rectangle of `range`, one character, if the row it is on is painted.
    pub(super) fn char_rect(&self, range: Range<usize>) -> Option<Bounds<Pixels>> {
        let ri = self.row_for(range.start);
        let built = ri.checked_sub(self.first_row)?;
        let row = self
            .rows
            .get(built)
            .filter(|_| self.painted().contains(&built))?;
        let mut out = Vec::new();
        self.row_rects(ri, row, &range, &mut out);
        out.first().copied()
    }

    /// Rectangles covering `range` (window coords), one per row the layout paints: a windowed
    /// layout paints the mask's rows only, and those are the rows this frame shows.
    pub fn rects_for(&self, range: Range<usize>) -> Vec<Bounds<Pixels>> {
        let mut out = vec![];
        for i in self.painted() {
            self.row_rects(self.first_row + i, &self.rows[i], &range, &mut out);
        }
        out
    }

    /// The global row holding `range`'s start, and where the range starts on it: the x of
    /// its text and the row's top, from the block's own top-left. Painted or not: a row the
    /// mask leaves out has its place all the same, so no word moves for being scrolled to.
    pub(super) fn place_of(&self, range: Range<usize>) -> (usize, Point<Pixels>) {
        let ri = self.row_for(range.start);
        let Some(r) = self.row(ri) else {
            return (0, Point::default());
        };
        let mut rects = Vec::new();
        self.row_rects(ri, &r, &range, &mut rects);
        let x = rects.first().map_or_else(
            || self.x_in_row(&r, range.start) - r.x0 + r.align_dx,
            |b| b.left() - self.bounds.left(),
        );
        (ri, point(x, r.y))
    }

    /// Adds the rectangles of `range` on row `ri` to `out`.
    fn row_rects(&self, ri: usize, r: &Row, range: &Range<usize>, out: &mut Vec<Bounds<Pixels>>) {
        let a = range.start.max(r.range.start);
        let b = range.end.min(r.range.end);
        let last_of_hard = self.row(ri + 1).is_none_or(|n| n.hard != r.hard);
        // An empty row fully inside the range still shows a sliver.
        if a > b || (a == b && !(range.start <= r.range.start && range.end > r.range.end)) {
            return;
        }
        let (start, line) = &self.lines[r.hard];
        let top = self.bounds.top() + r.y + r.base_dy;
        let rect = |xa: Pixels, xb: Pixels| {
            let (xa, xb) = (xa - r.x0 + r.align_dx, xb - r.x0 + r.align_dx);
            Bounds::from_corners(
                point(self.bounds.left() + xa, top),
                point(self.bounds.left() + xb, top + self.line_height),
            )
        };
        // Right-to-left text: the range may cover several pieces of the
        // row, and the line ends on its left.
        if self.line_rows[r.hard].rtl {
            let l = &line.unwrapped_layout;
            let mut parts = bidi::ranges_for(l, &line.text, r.x0..r.x1, a - start..b - start);
            if parts.is_empty() {
                let x = self.x_in_row(r, a);
                parts.push((x, x));
            }
            if range.end > r.range.end && last_of_hard {
                // `parts` is never empty here (filled above); no panic if it were.
                if bidi::rtl_line(&line.text) {
                    if let Some(first) = parts
                        .iter_mut()
                        .min_by(|p, q| f32::from(p.0).total_cmp(&f32::from(q.0)))
                    {
                        first.0 -= px(5.);
                    }
                } else if let Some(last) = parts
                    .iter_mut()
                    .max_by(|p, q| f32::from(p.1).total_cmp(&f32::from(q.1)))
                {
                    last.1 += px(5.);
                }
            }
            out.extend(parts.into_iter().map(|(xa, xb)| rect(xa, xb)));
            return;
        }
        let xa = line.unwrapped_layout.x_for_index(a - start);
        let mut xb = line.unwrapped_layout.x_for_index(b - start);
        if range.end > r.range.end && last_of_hard {
            xb += px(5.);
        }
        out.push(rect(xa, xb));
    }
}

/// Each wrapped row's first byte and left x in the hard line's layout. The
/// leftmost glyph of a right-to-left row is its last character, so there the
/// row starts at the smallest byte offset drawn in it.
fn row_starts(line: &WrappedLine) -> Vec<(usize, Pixels)> {
    row_starts_given(line, bidi::has_rtl(&line.text))
}

/// [`row_starts`] with the line's right-to-left test already known: a hot per-row caller
/// scans the line's text once per line, not once per row.
fn row_starts_given(line: &WrappedLine, rtl: bool) -> Vec<(usize, Pixels)> {
    let layout = &line.unwrapped_layout;
    let mut out = vec![(0, px(0.))];
    for b in line.wrap_boundaries() {
        let g = &layout.runs[b.run_ix].glyphs[b.glyph_ix];
        out.push((g.index, g.position.x));
    }
    if out.len() > 1 && rtl {
        let mut wraps = line.wrap_boundaries().iter().peekable();
        let mut row = 0;
        for (run_ix, run) in layout.runs.iter().enumerate() {
            for (glyph_ix, g) in run.glyphs.iter().enumerate() {
                if wraps
                    .peek()
                    .is_some_and(|b| b.run_ix == run_ix && b.glyph_ix == glyph_ix)
                {
                    wraps.next();
                    row += 1;
                }
                if row > 0 {
                    out[row].0 = out[row].0.min(g.index);
                }
            }
        }
    }
    out
}

/// The byte and x where row `row` of a hard line starts (row `line.rows` is the line's end).
/// Left-to-right lines read their wrap boundaries directly; a right-to-left line's rows are
/// known by their leftmost byte, so it takes the full start list.
fn row_start_byte(line: &WrappedLine, row: usize, rtl: bool) -> (usize, Pixels) {
    let end = (line.len(), line.unwrapped_layout.width);
    if rtl {
        let mut starts: Vec<(usize, Pixels)> = row_starts_given(line, true);
        starts.push(end);
        return starts.get(row).copied().unwrap_or(end);
    }
    if row == 0 {
        (0, px(0.))
    } else if let Some(b) = line.wrap_boundaries().get(row - 1) {
        let g = &line.unwrapped_layout.runs[b.run_ix].glyphs[b.glyph_ix];
        (g.index, g.position.x)
    } else {
        end
    }
}

/// A single-line field's horizontal scroll: the caret stays 8pt inside the
/// visible box, so a long URL opens on its tail and moving the caret reveals
/// the part of the text around it. `prev` keeps the view steady while typing.
pub fn hscroll(text_w: Pixels, caret_x: Pixels, view_w: Pixels, prev: Pixels) -> Pixels {
    let pad = px(8.);
    let max = (text_w + pad - view_w).max(px(0.));
    let mut s = prev.min(max);
    if caret_x - s > view_w - pad {
        s = caret_x - (view_w - pad);
    } else if caret_x - s < pad {
        s = caret_x - pad;
    }
    s.max(px(0.)).min(max)
}

/// One frame's hit-test layouts plus shaped lines kept for unchanged blocks.
///
/// GPUI lists render every visible item twice a frame; shaping a paragraph that has not changed
/// is wasted work on a scroll. This keeps the shaped lines and their row heights for at most
/// `MAX_PREPARED` (256) blocks, a few screens on the 1,000,000-character note, so it cannot grow
/// with the note. The per-frame hit-test map is cleared on every draw as before.
#[derive(Default)]
pub struct LayoutCache {
    text: HashMap<BlockId, TextLayout>,
    prepared: HashMap<u64, Prepared>,
    order: VecDeque<u64>,
    rows: HashMap<BlockId, CachedRows>,
    rows_order: VecDeque<BlockId>,
    /// Rows built by `RichTextElement::prepaint`, ever (tests): a frame that reuses a block's
    /// rows adds nothing.
    #[cfg(test)]
    rows_built: std::cell::Cell<u64>,
    /// Blocks whose rows were reused, ever (tests).
    #[cfg(test)]
    rows_reused: std::cell::Cell<u64>,
}

/// A block's visual rows as last built, kept while its shaped lines, alignment and width stay
/// the same. The lines are held by pointer: a cache hit hands the element the same `Rc`, so an
/// edited block always has a different one.
struct CachedRows {
    lines: Rc<Vec<(usize, WrappedLine)>>,
    align: Align,
    width_bits: u32,
    placeholder: bool,
    /// The rows kept are the window's `(first, count)`, or the whole block (`None`).
    window: Option<(usize, usize)>,
    rows: Rc<Vec<Row>>,
    tops: Rc<Vec<Vec<Pixels>>>,
}

/// Bound on cached shaped blocks: a few screens, independent of note length.
const MAX_PREPARED: usize = 256;

impl Deref for LayoutCache {
    type Target = HashMap<BlockId, TextLayout>;

    fn deref(&self) -> &Self::Target {
        &self.text
    }
}

impl DerefMut for LayoutCache {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.text
    }
}

impl LayoutCache {
    /// The hit-test map is per frame; shaped lines are kept across frames.
    pub fn clear_text(&mut self) {
        self.text.clear();
    }

    /// Shaped blocks held across frames, up to [`MAX_PREPARED`] (tests).
    #[cfg(test)]
    pub(crate) fn shaped_debug(&self) -> usize {
        self.order.len()
    }

    fn prepared(&self, key: u64) -> Option<Prepared> {
        self.prepared.get(&key).cloned()
    }

    fn remember(&mut self, key: u64, prepared: &Prepared) {
        if self.prepared.contains_key(&key) {
            return;
        }
        if self.order.len() == MAX_PREPARED
            && let Some(old) = self.order.pop_front()
        {
            self.prepared.remove(&old);
        }
        self.prepared.insert(key, prepared.clone());
        self.order.push_back(key);
    }

    /// A block's visual rows and per-line row tops, reused while its shaped lines (the same
    /// `Rc`), the alignment, the width and the placeholder state are what they were. A frame
    /// that scrolls or blinks otherwise walks every line of every visible block again.
    /// The rows for a frame whose paint window is `paint`, reusing the built band when it
    /// still holds that window: a small scroll that stays inside the overdraw costs no row
    /// rebuild (hysteresis). A whole-block caller passes `paint == None` and reuses only a
    /// whole-block map.
    fn rows_for(
        &self,
        id: BlockId,
        lines: &Rc<Vec<(usize, WrappedLine)>>,
        align: Align,
        width: Pixels,
        placeholder: bool,
        paint: Option<(usize, usize)>,
    ) -> Option<(Rc<Vec<Row>>, Rc<Vec<Vec<Pixels>>>, Option<(usize, usize)>)> {
        let c = self.rows.get(&id)?;
        let holds = match (c.window, paint) {
            (Some((band_first, band_count)), Some((first, count))) => {
                first >= band_first && first.saturating_add(count) <= band_first + band_count
            }
            (None, None) => true,
            _ => false,
        };
        let hit = holds
            && Rc::ptr_eq(&c.lines, lines)
            && c.align == align
            && c.width_bits == f32::from(width).to_bits()
            && c.placeholder == placeholder;
        #[cfg(test)]
        if hit {
            self.rows_reused
                .set(self.rows_reused.get().saturating_add(1));
        }
        hit.then(|| (c.rows.clone(), c.tops.clone(), c.window))
    }

    /// Keeps the rows just built for `id`, bounded like the shaped blocks they come from.
    fn remember_rows(
        &mut self,
        id: BlockId,
        lines: &Rc<Vec<(usize, WrappedLine)>>,
        align: Align,
        width: Pixels,
        placeholder: bool,
        window: Option<(usize, usize)>,
        rows: Rc<Vec<Row>>,
        tops: Rc<Vec<Vec<Pixels>>>,
    ) {
        let replaced = self.rows.insert(
            id,
            CachedRows {
                lines: lines.clone(),
                align,
                width_bits: f32::from(width).to_bits(),
                placeholder,
                window,
                rows: rows.clone(),
                tops,
            },
        );
        if replaced.is_none() {
            if self.rows_order.len() == MAX_PREPARED
                && let Some(old) = self.rows_order.pop_front()
            {
                self.rows.remove(&old);
            }
            self.rows_order.push_back(id);
        }
        #[cfg(test)]
        self.rows_built
            .set(self.rows_built.get().saturating_add(rows.len() as u64));
    }

    /// Rows built by the editor's text elements so far (tests).
    #[cfg(test)]
    pub(crate) fn rows_built(&self) -> u64 {
        self.rows_built.get()
    }

    /// Blocks whose rows were reused, ever (tests).
    #[cfg(test)]
    pub(crate) fn rows_reused(&self) -> u64 {
        self.rows_reused.get()
    }
}

pub type SharedLayoutCache = Rc<RefCell<LayoutCache>>;

#[derive(Clone)]
pub struct TextSpec {
    pub size: f32,
    pub line_height: f32,
    pub weight: FontWeight,
    pub color: Hsla,
    pub mono: bool,
    pub strike_all: bool,
    pub wrap: bool,
    /// CSS letter-spacing in px (headings use -0.02em).
    pub letter_spacing: f32,
    /// Text colours and highlights at .7 opacity (inside a quote:
    /// `.docx-quote_container-block .textHighlight { opacity: .7 }`).
    pub dim_marks: bool,
    /// Links are underlined while the caret is in their block.
    pub link_underline: bool,
    /// Document text: drawn in the theme's body font (fields keep the UI font).
    pub doc_font: bool,
    /// A family of its own (headings, the title), else the body's.
    pub font: Option<&'static str>,
    /// Everything italic (a theme's quotes).
    pub italic: bool,
    /// Fonts by run instead (board text: Excalidraw's fonts, `board::fonts::runs`).
    pub font_runs: Option<FontRuns>,
    /// Every line's ascent and descent in px instead of the text font's (board
    /// text: the board's own, so the baseline sits where the board draws it).
    pub metrics: Option<(f32, f32)>,
    /// Rows cut where these say instead of at the wrap width (board text:
    /// where the board wraps it).
    pub breaks: Option<Breaks>,
    /// Drawn this far from where layout puts it: less than a device pixel,
    /// which layout rounds positions to (board text: where the board's is).
    pub shift: Point<Pixels>,
    /// Settled y offset the parent paints this block at during a text drag.
    /// The cached layout keeps the unshifted origin so paint, hit tests, gaps
    /// and drops all answer in one coordinate space (QA 73 N13).
    pub drag_shift: Pixels,
    /// A caption: its formulas, block ones too, take its words' size and the
    /// line does not grow for them (its field shows the source while typed
    /// in, so a row grown for a formula would jump on leaving it).
    pub caption_math: bool,
}

/// A hard line's rows as byte ranges; what lies between two rows (spaces
/// dropped at a soft break) takes no room.
pub type Breaks = Rc<dyn Fn(&str) -> Vec<Range<usize>>>;

/// Cuts a span into runs by font (byte lengths).
pub type FontRuns = Rc<dyn Fn(&str) -> Vec<(usize, Font)>>;

impl TextSpec {
    fn shifted(&self, b: Bounds<Pixels>) -> Bounds<Pixels> {
        Bounds::new(b.origin + self.shift, b.size)
    }

    /// The page body: 15pt, 1.25 × the natural line height.
    pub fn body() -> Self {
        TextSpec {
            size: theme::body_size(),
            line_height: theme::body_line(),
            weight: crate::theme::prose_weight(),
            color: Theme::text(),
            mono: false,
            strike_all: false,
            wrap: true,
            letter_spacing: 0.,
            dim_marks: false,
            link_underline: false,
            doc_font: true,
            font: None,
            italic: false,
            font_runs: None,
            metrics: None,
            breaks: None,
            shift: Point::default(),
            drag_shift: px(0.),
            caption_math: false,
        }
    }
}

/// One run of a block painted at a distance from its laid-out place: the
/// reflow's per-word FLIP offset.
#[derive(Clone, Debug)]
pub struct UnitShift {
    pub range: Range<usize>,
    pub by: Point<Pixels>,
    /// 1 normally; line-changing words fade toward 0 while they wrap.
    pub opacity: f32,
}

/// One shaped glyph cluster painted on its own stream path (variant G): its byte range, its word unit, and where that cluster starts and ends in paragraph
/// coordinates. `by`/`opacity` are rewritten each frame from the word leg's progress; the rest
/// is registration data. Empty table means the word units paint, exactly as before G.
#[derive(Clone, Debug)]
pub struct GlyphPaint {
    pub range: Range<usize>,
    /// Index into [`ReflowPaint::units`] of the word this cluster belongs to.
    pub unit: usize,
    /// x from the unit's first glyph in the shaped line, px.
    #[allow(
        dead_code,
        reason = "shaped cluster offset, read by painted-glyph tests"
    )]
    pub dx: Pixels,
    /// The cluster's old place in the paragraph (its word's painted place plus `dx`).
    pub from_at: Point<Pixels>,
    /// The cluster's new (laid) place.
    pub to_at: Point<Pixels>,
    /// The cluster's laid place in the paragraph: `by` is measured from here. Equals `to_at`
    /// for a re-wrap and a held preview; the drag's speculative layouts lay glyphs at their
    /// base place and glide them to `to_at`.
    pub laid_at: Point<Pixels>,
    /// Its word's painted place at registration (the seed the word leg starts
    /// from), paragraph coordinates: expansion reads the word leg's progress
    /// fraction against it, so a glyph seeded from its own painted place
    /// paints exactly there at the seed frame and lands exactly at `to_at`.
    pub from_word: Point<Pixels>,
    pub by: Point<Pixels>,
    pub opacity: f32,
    /// Column right edges (px, paragraph coordinates) for the stream path: the old
    /// layout's edge glyphs run off, the new layout's edge they re-enter at.
    pub edge_from: f32,
    pub edge_to: f32,
}

/// The live reflow of one block for this frame: the offsets of its units and
/// the range the lifted run hides. The drag updates `units` in place; painting
/// borrows it, so there is no allocation per frame.
#[derive(Clone)]
pub struct ReflowPaint {
    pub block: BlockId,
    pub units: Rc<RefCell<Vec<UnitShift>>>,
    /// Per-cluster stream entries, parallel to `units` by byte range; empty unless the
    /// re-wrap/drag writer built them (the B fallback paints the word units then).
    pub glyphs: Rc<RefCell<Vec<GlyphPaint>>>,
}

/// One caret quad a block's paint measured, in window coordinates: the blink
/// overlay paints these instead of the block painting its own caret, so a
/// blink toggles only the overlay (frames-rootcause). `block` is Vim's
/// covering caret (translucent, character-wide); the rest are 2 pt bars.
#[derive(Clone, Copy, Debug)]
pub struct CaretRect {
    pub bounds: Bounds<Pixels>,
    pub block: bool,
}

/// Where a note's carets were last measured, and whether the blink shows
/// them. The editor clears `rects` when it renders and its blocks refill it
/// as they paint; between editor renders the rects stand, which is exactly
/// what a blink frame replays. Bounded by the carets on screen (one primary,
/// plus any extra selections in view).
#[derive(Debug, Default)]
pub struct CaretSink {
    pub visible: bool,
    pub rects: Vec<CaretRect>,
    /// Where the editor paints something over its text this frame (the floating outline, the find
    /// box, the lightbox): [`covers_caret`] records them as the frame is laid out and
    /// [`Self::clear_covered`] takes them out of `rects` when the editor has painted.
    pub covers: Vec<Bounds<Pixels>>,
}

impl CaretRect {
    /// What is left of this rect when `cover` is painted over it: up to four pieces around it.
    fn minus(self, cover: Bounds<Pixels>) -> Vec<CaretRect> {
        let b = self.bounds;
        if !b.intersects(&cover) {
            return vec![self];
        }
        let piece = |left: Pixels, top: Pixels, right: Pixels, bottom: Pixels| {
            (right > left && bottom > top).then(|| CaretRect {
                bounds: Bounds::from_corners(point(left, top), point(right, bottom)),
                block: self.block,
            })
        };
        let (l, t, r, bt) = (b.left(), b.top(), b.right(), b.bottom());
        let (cl, ct, cr, cb) = (
            cover.left().max(l),
            cover.top().max(t),
            cover.right().min(r),
            cover.bottom().min(bt),
        );
        [
            piece(l, t, r, ct),
            piece(l, cb, r, bt),
            piece(l, ct, cl, cb),
            piece(cr, ct, r, cb),
        ]
        .into_iter()
        .flatten()
        .collect()
    }
}

impl CaretSink {
    /// Takes the parts the frame's covers paint over out of the carets, so the overlay, which is
    /// painted after the whole editor, never shows a caret through what floats over the text.
    pub fn clear_covered(&mut self) {
        for cover in std::mem::take(&mut self.covers) {
            self.rects = std::mem::take(&mut self.rects)
                .into_iter()
                .flat_map(|r| r.minus(cover))
                .collect();
        }
    }
}

/// An element that fills whatever floats over the editor's text (a panel, a box, a layer) and
/// tells the caret overlay where it is. The overlay is a view of its own, painted after the whole
/// editor so that a blink never renders the note; this is how the
/// things the editor lays over its text still cover the caret.
pub(super) fn covers_caret(sink: &Rc<RefCell<CaretSink>>) -> impl IntoElement {
    let sink = sink.clone();
    canvas(
        move |bounds, _, _| sink.borrow_mut().covers.push(bounds),
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0()
}

/// Title travels (design/title_travel.rs): what the title element hides and fades
/// while its copy travels, plus the sinks its prepaint fills for the overlay.
#[derive(Clone)]
pub struct TitleTravelPaint {
    /// Bytes of the title hidden in the editor (the travelling prefix).
    pub bytes: usize,
    /// Opacity of the rest of the title (the last-40% fade), set per frame.
    pub late: f32,
    /// Line 1's paint origin in window coordinates, reported by prepaint.
    pub land: Rc<Cell<Option<Point<Pixels>>>>,
    /// The laid-out first line, filled by prepaint on the first travel frame.
    pub line: Rc<RefCell<Option<gpui::ShapedLine>>>,
}

/// Which side of a History scrub blend this element's block is on.
#[derive(Clone, Debug)]
pub enum MorphSide {
    /// In both versions with different text: the element shows the new
    /// text; the older text shapes beside it.
    Changed(RichText),
    /// Only in the newer version: the element's text opens.
    Opens,
    /// Only in the older version: the element's text closes.
    Closes,
}

/// A History scrub blend on this element: its side, whether words may
/// slide (`words`, else the block crossfades whole), and the blend `t`
/// (0 is the older version, 1 the newer). The measured layout builds the
/// morph table at the element's width; a frame only reads it.
#[derive(Clone, Debug)]
pub struct MorphPaint {
    pub side: MorphSide,
    pub words: bool,
    pub t: f32,
}

pub struct RichTextElement {
    pub id: BlockId,
    pub text: RichText,
    pub spec: TextSpec,
    pub align: Align,
    pub placeholder: Option<SharedString>,
    pub placeholder_color: Option<Hsla>,
    /// Horizontal nudge for the placeholder glyphs only (caret stays put).
    pub placeholder_dx: f32,
    pub selection: Option<Range<usize>>,
    /// The secondary selections' ranges in this block (code editor mode).
    pub extra_selections: Vec<Range<usize>>,
    pub caret: Option<usize>,
    /// The secondary carets' offsets in this block, painted like the primary.
    pub extra_carets: Vec<usize>,
    /// The caret sits at the end of a wrapped row: draw it there rather than
    /// at the start of the row below (both are the same text offset).
    pub caret_row_end: bool,
    pub marked: Option<Range<usize>>,
    pub cache: SharedLayoutCache,
    pub show_caret: bool,
    /// Record caret rects here instead of painting them (the note's primary
    /// elements only): the [`super::view::CaretBlink`] overlay paints them,
    /// so a blink never re-renders the editor. `None` paints as before
    /// (fields, captions, previews).
    pub caret_sink: Option<Rc<RefCell<CaretSink>>>,
    /// A text drag is moving this block's words: paint each glyph at its
    /// interpolated offset and hide the lifted run.
    pub reflow: Option<Rc<ReflowPaint>>,
    /// The animated re-wrap of a width change (`reflow_anim`): registered in the measured layout,
    /// painted with the same per-unit table the drag uses.
    pub reflow_anim: Option<Rc<RefCell<super::reflow_anim::ReflowAnim>>>,
    /// Title travels: the first `bytes` of the title are hidden (the travelling
    /// copy paints them) and the rest fades in at `late`. Only the title element
    /// carries it, and only while a travel runs; `land`/`line` are filled by
    /// prepaint for the workspace overlay.
    pub travel: Option<TitleTravelPaint>,
    pub hidden: Option<Range<usize>>,
    /// The key this element's layout is cached under, when it differs from the
    /// block id: a same-block drag paints the preview under a synthetic key
    /// while the stable (source-closed) text keeps the block's key for hit
    /// tests. `None` caches under `id`, as every other element does.
    pub cache_id: Option<BlockId>,
    /// Paint the glyphs. A preview's stable-layout companion is measured and
    /// cached, never painted (so the probe sees only the held frame's glyphs).
    pub paint_glyphs: bool,
    /// Place equation hitboxes. The stable companion does not: the preview
    /// element already placed them for this block.
    pub place_equations: bool,
    /// The carried run inside `text`, tinted behind its glyphs: the one layout
    /// that is both the held frame and the dropped paragraph.
    pub tint: Vec<Range<usize>>,
    /// The held preview's per-word glide (paint only).
    pub(crate) preview_glide: Option<Rc<RefCell<super::text_drag::PreviewGlide>>>,
    /// The glide home after the held state ends.
    pub(crate) landing_glide: Option<Rc<RefCell<super::text_drag::PreviewGlide>>>,
    /// Vim outside Insert: the caret covers the character under it.
    pub block_caret: bool,
    /// Vim 整行可视 (`V`): selected rows fill the block's width.
    pub line_select: bool,
    pub highlight: Option<Box<dyn Fn(&str) -> Vec<crate::highlight::Span>>>,
    /// 查找和替换 hits as (range, is_current), tinted over the glyphs.
    pub found: Vec<(Range<usize>, bool)>,
    /// Delu's underlines in this block, the highlighted note, and where the
    /// underlines are recorded when painted.
    pub marks: Vec<crate::delu_reader::marks::Mark>,
    pub mark_active: Option<String>,
    pub mark_sink: Option<crate::delu_reader::marks::Painted>,
    /// The margin's card line map, written as marks are painted so a held
    /// frame's moved underline moves its card on the same frame.
    pub first_line_sink:
        Option<std::rc::Rc<std::cell::RefCell<std::collections::HashMap<String, (f32, f32)>>>>,
    /// The page row's top, not the text element's inset box, used for card lines.
    pub card_block_top: Option<Pixels>,
    /// Equation numbers shown before this block (`katexEqnNo`).
    pub eq_counter: u32,
    /// The button whose 按钮设置 panel is open (`.editing`), shown with
    /// the panel's unsaved values.
    pub button_edit: Option<(usize, crate::model::InlineButton)>,
    /// Single-line fields keep their horizontal scroll here, so a long URL
    /// can be read and edited instead of being clipped on the right.
    pub scroll: Option<Rc<Cell<Pixels>>>,
    /// Unwrapped text as wide as its longest line (at least the parent), for
    /// a scroller around it: a code block that doesn't wrap (#161).
    pub fit_content: bool,
    /// Paint only the rows the content mask shows: the note page passes `true`, and the
    /// element publishes the resolved range on [`TextLayout::window`]. Every other caller
    /// keeps `false`, the whole-block path.
    pub window_rows: bool,
    /// The rows this far beyond the mask are built too (the note page's scroll overdraw):
    /// they are not painted, but a hit test or drag target just off the viewport still reads
    /// exact geometry.
    pub overdraw: Pixels,
    /// A History scrub blend (slice 2): this block paints between two
    /// versions while the History track drags. `None` paints as before.
    pub morph: Option<Rc<MorphPaint>>,
}

/// One hard line's visual rows in a block's height map: enough to find a row by position
/// without building every `Row`.
#[derive(Clone, Copy, Debug)]
struct LineRows {
    /// First visual row of the block in this line.
    first: usize,
    /// Top of the line's first row, relative to the block.
    top: Pixels,
    /// The line's height (the sum of its rows).
    height: Pixels,
    /// Visual rows in the line.
    rows: usize,
    /// Every row is exactly the line height (a plain wrapped line).
    uniform: bool,
    /// The line holds right-to-left text: its rows come from the leftmost byte of each
    /// glyph run, not from a wrap boundary. Computed once per shape, not once per row.
    rtl: bool,
}

#[derive(Clone)]
pub struct Prepared {
    lines: Rc<Vec<(usize, WrappedLine)>>,
    wrap_width: Option<Pixels>,
    line_height: Pixels,
    /// (height, base_dy) of every row, in order.
    rows: Vec<(Pixels, Pixels)>,
    /// Per hard line: where its rows start and where it sits.
    line_rows: Vec<LineRows>,
    height: Pixels,
    /// The longest line, the width of a `fit_content` element.
    width: Pixels,
    eqs: Vec<Rc<EqGeom>>,
    /// The scrub morph side data shaped with this layout, when the element
    /// carried a [`MorphPaint`]; cached with the layout (the cache key
    /// hashes the older text, so a different pair never reuses it).
    morph: Option<Rc<MorphPrepared>>,
}

/// What `request_layout` hands to `prepaint`: the shaped layout measured for this frame, and the
/// re-wrap paint table the measured closure registered when the text column's width changed.
pub struct LayoutState {
    prepared: Rc<RefCell<Option<Prepared>>>,
    reflow: Rc<RefCell<Option<Rc<ReflowPaint>>>>,
}

impl Prepared {
    /// The first row whose bottom is past `y` (a `y` before the block is its first row, one
    /// past its end is the row count): the window's start from the line extents alone, without
    /// building rows.
    fn row_at_y(&self, y: Pixels) -> usize {
        if self.rows.is_empty() {
            return 0;
        }
        let li = self
            .line_rows
            .partition_point(|l| l.top <= y)
            .saturating_sub(1);
        let Some(line) = self.line_rows.get(li) else {
            return self.rows.len();
        };
        if y < line.top {
            return line.first.min(self.rows.len());
        }
        let local = if line.uniform {
            let dy = f32::from(y - line.top);
            (dy / f32::from(self.line_height)).floor().max(0.) as usize
        } else {
            let mut acc = px(0.);
            let mut found = line.rows;
            for (i, (h, _)) in self.rows[line.first..line.first + line.rows]
                .iter()
                .enumerate()
            {
                if acc + *h > y - line.top {
                    found = i;
                    break;
                }
                acc += *h;
            }
            found
        };
        (line.first + local.min(line.rows)).min(self.rows.len())
    }

    /// The first row whose top is at or past `y`: the first row a mask ending at `y` leaves
    /// out (a row that starts exactly on the edge is not painted).
    fn row_at_top(&self, y: Pixels) -> usize {
        if self.rows.is_empty() {
            return 0;
        }
        let li = self
            .line_rows
            .partition_point(|l| l.top < y)
            .saturating_sub(1);
        let Some(line) = self.line_rows.get(li) else {
            return self.rows.len();
        };
        if y <= line.top {
            return line.first;
        }
        if y >= line.top + line.height {
            return (line.first + line.rows).min(self.rows.len());
        }
        let local = if line.uniform {
            (f32::from(y - line.top) / f32::from(self.line_height)).ceil() as usize
        } else {
            let mut acc = px(0.);
            let mut found = line.rows;
            for (i, (h, _)) in self.rows[line.first..line.first + line.rows]
                .iter()
                .enumerate()
            {
                acc += *h;
                if acc >= y - line.top {
                    found = i + 1;
                    break;
                }
            }
            found
        };
        line.first + local.min(line.rows)
    }

    /// The rows in `[top, bottom)`: the window's first row and count, from the line extents.
    fn window_rows(&self, top: Pixels, bottom: Pixels) -> (usize, usize) {
        let first = self.row_at_y(top).min(self.rows.len());
        let end = self.row_at_top(bottom).min(self.rows.len());
        (first, end.saturating_sub(first))
    }

    /// The top of `row`, relative to the block: the sum of the earlier rows inside its line
    /// (the line height per row when the line is uniform).
    fn row_top(&self, row: usize) -> Pixels {
        let Some(li) = self
            .line_rows
            .partition_point(|l| l.first <= row)
            .checked_sub(1)
        else {
            return px(0.);
        };
        let Some(line) = self.line_rows.get(li) else {
            return px(0.);
        };
        let local = row.saturating_sub(line.first).min(line.rows);
        if line.uniform {
            line.top + self.line_height * local as f32
        } else {
            line.top
                + self.rows[line.first..line.first + local]
                    .iter()
                    .map(|(h, _)| *h)
                    .sum::<Pixels>()
        }
    }

    /// Rows `first..first + count` as `Row`s (absolute `y`) and their per-line tops. Only the
    /// window's wrap boundaries are read: the row map this frame does not walk the block.
    fn build_window(
        &self,
        first: usize,
        count: usize,
        width: Pixels,
        align: Align,
        placeholder: bool,
    ) -> (Rc<Vec<Row>>, Rc<Vec<Vec<Pixels>>>) {
        let end = first.saturating_add(count).min(self.rows.len());
        let mut rows = Vec::with_capacity(end.saturating_sub(first));
        let mut tops: Vec<Vec<Pixels>> = vec![Vec::new(); self.lines.len()];
        let mut at = first;
        while at < end {
            let li = self
                .line_rows
                .partition_point(|l| l.first <= at)
                .saturating_sub(1);
            let Some(line) = self.line_rows.get(li) else {
                break;
            };
            let Some((start, wrapped)) = self.lines.get(li) else {
                break;
            };
            let local_from = at - line.first;
            let local_to = (end - line.first).min(line.rows);
            let line_align = if align == Align::Left && bidi::rtl_line(&wrapped.text) {
                Align::Right
            } else {
                align
            };
            let mut y = self.row_top(at);
            for r in local_from..local_to {
                let (a, xa) = row_start_byte(wrapped, r, line.rtl);
                let (b, xb) = row_start_byte(wrapped, r + 1, line.rtl);
                let rw = xb - xa;
                let align_dx = match line_align {
                    Align::Left => px(0.),
                    Align::Center => ((width - rw) / 2.).max(px(0.)),
                    Align::Right => (width - rw).max(px(0.)),
                };
                let (ra, rb) = if placeholder {
                    (0, 0)
                } else {
                    (start + a, start + b)
                };
                let (h, base_dy) = self.rows[line.first + r];
                tops[li].push(y + base_dy);
                rows.push(Row {
                    range: ra..rb,
                    hard: li,
                    y,
                    h,
                    base_dy,
                    x0: xa,
                    x1: xb,
                    align_dx,
                });
                y += h;
            }
            at = line.first + local_to;
            if local_to <= local_from {
                break;
            }
        }
        (Rc::new(rows), Rc::new(tops))
    }
}

/// A `vertical-align: middle` box (a display equation, a placeholder) sits with its centre
/// this far (in em of the paragraph font) above the baseline.
const EQ_MIDDLE: f32 = 0.375;

/// What a box inside a line is placed against.
#[derive(Clone, Copy)]
enum Anchor {
    /// An inline formula: the baseline of the words around it, with the formula's own height
    /// and depth, which the row makes room for.
    Baseline { ascent: f32, depth: f32 },
    /// A display equation or a placeholder, `height` tall around [`EQ_MIDDLE`].
    Middle { height: f32 },
    /// Buttons, chips and files: the top of the line box, with the row extents they need there.
    LineTop { top: f32, bottom: f32 },
}

/// An equation's box inside its line. Coordinates are relative to the
/// box's left edge and the height its [`Anchor`] names.
pub struct EqGeom {
    /// Byte offset of its U+FFFC.
    ix: usize,
    display: bool,
    /// Advance in the line (`.editor-kit-equation-block`, padding 0 1px).
    adv: f32,
    anchor: Anchor,
    /// The view: x, y, w, h (radius 4, hover / selected backgrounds).
    view: [f32; 4],
    /// Empty or invalid: `.placeholder` background.
    placeholder: bool,
    body: EqBody,
}

enum EqBody {
    /// Baseline origins of the formula and its `\tag`.
    Math {
        math: Rc<math::Math>,
        at: [f32; 2],
        tag_at: Option<[f32; 2]>,
    },
    /// 添加 LaTeX 公式 / 无效公式 (with the warning icon's top-left).
    Text {
        line: ShapedLine,
        at: [f32; 2],
        icon: Option<[f32; 2]>,
    },
    /// 按钮: `view` is the button box; the label is painted in a `bh` tall
    /// line box `pad` from its left edge. `wrap_h`: the wrapper's height
    /// (selected background).
    Button {
        line: ShapedLine,
        font: Font,
        color: String,
        disabled: bool,
        editing: bool,
        bh: f32,
        wrap_h: f32,
        pad: f32,
    },
    /// 文本视图 attachment: the type icon box (x, y, size) and the name
    /// painted from `text_x` in the row's line box.
    File {
        line: ShapedLine,
        font: Font,
        kind: crate::editor::file::Kind,
        icon: [f32; 3],
        text_x: f32,
    },
    /// An @文档 link: page icon (or the page's emoji) and title.
    Doc {
        line: ShapedLine,
        font: Font,
        emoji: Option<ShapedLine>,
        deleted: bool,
        icon: [f32; 3],
        text_x: f32,
    },
    /// 日期提醒: the clock icon box (x, y, size), filled when it notifies,
    /// and the date text from `text_x`.
    Reminder {
        line: ShapedLine,
        icon: [f32; 3],
        icon_color: Hsla,
        filled: bool,
        text_x: f32,
    },
    /// A footnote reference: its id, smaller, painted from (x, top) in a `h` tall line box.
    Note {
        line: ShapedLine,
        font: Font,
        at: [f32; 3],
    },
}

enum ObjSrc {
    Eq(String),
    Btn(crate::model::InlineButton, bool),
    File(crate::model::FileBlock),
    Rem(crate::model::InlineReminder),
    Doc(crate::model::InlineDocLink),
    Note(String),
}

thread_local! {
    /// Live titles and icons of the library's documents, for @文档 links
    /// (set by the editor from the workspace).
    pub static DOC_TITLES: std::cell::RefCell<DocTitles> = Default::default();
}

/// The library's documents (shared with the editor's link list) and each one's
/// place in it by id, for live @文档 titles without a copy of every title.
#[derive(Default)]
pub struct DocTitles {
    pub docs: Rc<Vec<super::links::DocRef>>,
    pub by_id: std::collections::HashMap<String, usize>,
}

impl DocTitles {
    /// The live title and icon of document `id`.
    pub fn get(&self, id: &str) -> Option<(String, Option<String>)> {
        let d = self.docs.get(*self.by_id.get(id)?)?;
        Some((d.title.clone(), d.icon.clone()))
    }

    /// Whether document `id` is in the library.
    pub fn contains_key(&self, id: &str) -> bool {
        self.by_id.contains_key(id)
    }
}

/// `.embed-inline-link.mention-doc`: the 1em page icon and the live title
/// (weight 500) in the link colour, padding 3px 2px, radius 4.
fn doc_geom(
    ix: usize,
    l: &crate::model::InlineDocLink,
    spec: &TextSpec,
    row_w: f32,
    window: &mut Window,
) -> EqGeom {
    let (fs, lh) = (spec.size, spec.line_height);
    let live = DOC_TITLES.with(|t| t.borrow().get(&l.id));
    let deleted = live.is_none();
    let (title, emoji) = match live {
        Some((t, e)) => (crate::settings::display_title(&t).to_string(), e),
        None => (crate::settings::text("此文档已被删除").to_string(), None),
    };
    let font = Font {
        family: theme::DOC_UI_FONT.into(),
        features: FontFeatures::default(),
        fallbacks: Some(FontFallbacks::from_fonts(vec![
            "PingFang SC".into(),
            "Apple Color Emoji".into(),
        ])),
        weight: if spec.weight.0 > 500. {
            spec.weight
        } else {
            FontWeight(500.)
        },
        style: FontStyle::Normal,
    };
    let name: String = title.chars().take(200).collect();
    let color = if deleted {
        Theme::text_disabled()
    } else {
        Theme::link()
    };
    let run = TextRun {
        len: name.len(),
        font: font.clone(),
        color,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let line = window
        .text_system()
        .shape_line(name.into(), px(fs), &[run], None);
    let emoji = emoji.map(|e| {
        let run = TextRun {
            len: e.len(),
            font: font.clone(),
            color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        window
            .text_system()
            .shape_line(e.into(), px(fs), &[run], None)
    });
    let s = fs.round();
    // An emoji can be wider than the em box (Segoe UI Emoji on Windows): keep the title clear of it.
    let iw = emoji.as_ref().map_or(s, |e| f32::from(e.width).max(s));
    let text_x = 2. + iw + 2.;
    let w = (text_x + f32::from(line.width) + 2.).min(row_w.max(text_x + 2.));
    EqGeom {
        ix,
        display: false,
        adv: w,
        anchor: Anchor::LineTop {
            top: 0.,
            bottom: lh,
        },
        view: [0., 0., w, lh],
        placeholder: false,
        body: EqBody::Doc {
            line,
            font,
            emoji,
            deleted,
            icon: [2., (lh - s) / 2., s],
            text_x,
        },
    }
}

/// A footnote reference `[^id]`: the id as a superscript (.75em, baseline
/// raised .33em) in the link colour, 1px either side.
fn note_geom(ix: usize, id: &str, spec: &TextSpec, window: &mut Window) -> EqGeom {
    let (fs, lh) = (spec.size, spec.line_height);
    let font = Font {
        family: theme::DOC_UI_FONT.into(),
        features: FontFeatures::default(),
        fallbacks: Some(FontFallbacks::from_fonts(vec!["PingFang SC".into()])),
        weight: spec.weight,
        style: FontStyle::Normal,
    };
    let id: String = id.chars().take(40).collect();
    let run = TextRun {
        len: id.len(),
        font: font.clone(),
        color: Theme::link(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let line = window
        .text_system()
        .shape_line(id.into(), px(0.75 * fs), &[run], None);
    let w = f32::from(line.width) + 2.;
    let (top, h) = (lh / 2. - 0.69 * fs, 0.9 * fs);
    EqGeom {
        ix,
        display: false,
        adv: w,
        anchor: Anchor::LineTop {
            top: 0.,
            bottom: lh,
        },
        view: [0., top.max(0.), w, h],
        placeholder: false,
        body: EqBody::Note {
            line,
            font,
            at: [1., top, h],
        },
    }
}

/// `.docx-reminder-inline-component`: margin-left .25em, padding
/// .125em .25em .125em 1.125em with the .875em clock as its background
/// (at 0 56%), in the status colour.
fn reminder_geom(
    ix: usize,
    r: &crate::model::InlineReminder,
    spec: &TextSpec,
    window: &mut Window,
) -> EqGeom {
    let (fs, lh) = (spec.size, spec.line_height);
    let font = Font {
        family: theme::DOC_UI_FONT.into(),
        features: FontFeatures::default(),
        fallbacks: Some(FontFallbacks::from_fonts(vec![
            "PingFang SC".into(),
            "Apple Color Emoji".into(),
        ])),
        weight: spec.weight,
        style: FontStyle::Normal,
    };
    let now = crate::time::now_ms() as i64;
    let text = crate::editor::reminder::chip_text(r, now);
    let (color, icon_color) = crate::editor::reminder::colors(r.expire, now);
    let run = TextRun {
        len: text.len(),
        font,
        color,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let line = window
        .text_system()
        .shape_line(text.into(), px(fs), &[run], None);
    let m = 0.25 * fs;
    let text_x = m + 1.125 * fs;
    let w = text_x + f32::from(line.width) + 0.25 * fs;
    // The padding box: the font's content area (≈1.4em) and .25em of padding.
    let bh = (1.65 * fs).min(lh);
    let top = (lh - bh) / 2.;
    let s = 0.875 * fs;
    EqGeom {
        ix,
        display: false,
        adv: w,
        anchor: Anchor::LineTop {
            top: 0.,
            bottom: lh,
        },
        view: [m, top, w - m, bh],
        placeholder: false,
        body: EqBody::Reminder {
            line,
            icon: [m, top + (bh - s) * 0.56, s],
            icon_color,
            filled: r.should_notify,
            text_x,
        },
    }
}

/// `.embed-inline-link.file-block`: the type icon (1.15em, raised 2px)
/// and the name in the link colour, padding 0 2px.
fn file_geom(
    ix: usize,
    f: &crate::model::FileBlock,
    spec: &TextSpec,
    row_w: f32,
    window: &mut Window,
) -> EqGeom {
    let (fs, lh) = (spec.size, spec.line_height);
    let font = Font {
        family: theme::DOC_UI_FONT.into(),
        features: FontFeatures::default(),
        fallbacks: Some(FontFallbacks::from_fonts(vec![
            "PingFang SC".into(),
            "Apple Color Emoji".into(),
        ])),
        weight: spec.weight,
        style: FontStyle::Normal,
    };
    let name: String = f.name.chars().take(200).collect();
    let run = TextRun {
        len: name.len(),
        font: font.clone(),
        color: Theme::link(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let line = window
        .text_system()
        .shape_line(name.into(), px(fs), &[run], None);
    let s = (fs * 1.15).round();
    let text_x = 2. + s + 4.;
    let w = (text_x + f32::from(line.width) + 2.).min(row_w.max(text_x + 2.));
    EqGeom {
        ix,
        display: false,
        adv: w,
        anchor: Anchor::LineTop {
            top: 0.,
            bottom: lh,
        },
        view: [0., 0., w, lh],
        placeholder: false,
        body: EqBody::File {
            line,
            font,
            kind: crate::editor::file::kind_of(&f.name),
            icon: [2., (lh - s) / 2. - 1., s],
            text_x,
        },
    }
}

/// `.docx-button-component__wrapper { margin: 2px 4px }` around
/// `.docx-button-component { padding: 0 8px }`.
fn button_geom(
    ix: usize,
    b: &crate::model::InlineButton,
    editing: bool,
    spec: &TextSpec,
    row_w: f32,
    window: &mut Window,
) -> EqGeom {
    let (fs, bh, weight, heading) = crate::editor::button::metrics(spec.size, spec.weight);
    let lh = spec.line_height;
    let wrap_lh = if heading { bh } else { lh };
    let font = Font {
        family: theme::DOC_UI_FONT.into(),
        features: FontFeatures::default(),
        fallbacks: Some(FontFallbacks::from_fonts(vec![
            "PingFang SC".into(),
            "Apple Color Emoji".into(),
        ])),
        weight,
        style: FontStyle::Normal,
    };
    let label: String = b.text.chars().take(200).collect();
    let pal = crate::editor::button::palette(&b.color);
    let run = TextRun {
        len: label.len(),
        font: font.clone(),
        color: pal.text,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let line = window
        .text_system()
        .shape_line(label.into(), px(fs), &[run], None);
    let w = (f32::from(line.width) + 16.).min((row_w - 8.).max(16.));
    let box_top = (lh - wrap_lh) / 2.;
    let wrap_h = bh.max(wrap_lh);
    EqGeom {
        ix,
        display: false,
        adv: w + 8.,
        anchor: Anchor::LineTop {
            top: (box_top - 2.).min(0.),
            bottom: (box_top + wrap_h + 2.).max(lh),
        },
        view: [4., box_top, w, bh],
        placeholder: false,
        body: EqBody::Button {
            line,
            font,
            color: b.color.clone(),
            disabled: b.action == crate::model::ButtonAction::FollowPage,
            editing,
            bh,
            wrap_h,
            pad: 8.,
        },
    }
}

fn eq_geom(
    ix: usize,
    src: &str,
    fs: f32,
    caption: bool,
    row_w: f32,
    color: Hsla,
    eqno: u32,
    window: &mut Window,
) -> EqGeom {
    let display = math::is_block(src);
    // `fs` is the words' size: a caption's formulas stay with its words, block ones too
    let mpx = if display && !caption {
        math::block_px()
    } else {
        fs
    };
    let parsed = if src.trim().is_empty() {
        None
    } else {
        Some(math::layout(src, display, mpx, color, eqno, window))
    };
    let Some(Some(m)) = parsed else {
        // `.equation-block-placeholder` / `-error-placeholder`: 14px/20px,
        // padding 3px 8px; the error text has margin-left 4 after the icon.
        let error = parsed.is_some();
        let (label, tc) = if error {
            (crate::settings::text("无效公式"), Theme::text())
        } else {
            (
                crate::settings::text("添加 LaTeX 公式"),
                Theme::text_caption(),
            )
        };
        let font = Font {
            family: theme::DOC_UI_FONT.into(),
            features: FontFeatures::default(),
            fallbacks: Some(FontFallbacks::from_fonts(vec!["PingFang SC".into()])),
            weight: FontWeight::NORMAL,
            style: FontStyle::Normal,
        };
        let run = TextRun {
            len: label.len(),
            font,
            color: tc,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let line = window
            .text_system()
            .shape_line(label.into(), px(14.), &[run], None);
        let (asc, desc) = (f32::from(line.ascent), f32::from(line.descent));
        let icon_w = if error { 14. + 4. } else { 0. };
        let view_w = 2. + 8. + icon_w + f32::from(line.width) + 8. + 2.;
        let top = -13.;
        let baseline = top + 3. + (20. - asc - desc) / 2. + asc;
        return EqGeom {
            ix,
            display,
            adv: (view_w + 2.).min(row_w),
            anchor: Anchor::Middle { height: 26. },
            view: [1., top, view_w, 26.],
            placeholder: true,
            body: EqBody::Text {
                line,
                at: [1. + 2. + 8. + icon_w, baseline],
                icon: error.then_some([1. + 2. + 8., top + 3. + 3.]),
            },
        };
    };
    if display {
        // `.katex-display { margin: 1em 0 }` at the view's 15px, content padding-bottom 3.
        let tag_w = m.tag.as_ref().map_or(0., |t| t.width);
        let r = row_w - 4.;
        let a = m.width + tag_w;
        let squeeze = m.tag.is_some() && r < a + tag_w;
        let d = (r / (a.max(m.width) + 1.)).min(1.);
        let view_h = 15. + m.ascent + m.depth + 15. + 3.;
        let top = -view_h / 2.;
        if d >= 1. && !squeeze {
            let base = top + 15. + m.ascent;
            return EqGeom {
                ix,
                display,
                adv: row_w,
                anchor: Anchor::Middle { height: view_h },
                view: [1., top, row_w - 2., view_h],
                placeholder: false,
                body: EqBody::Math {
                    at: [3. + (row_w - 6. - m.width) / 2., base],
                    tag_at: m.tag.as_ref().map(|t| [row_w - 3. - t.width, base]),
                    math: m,
                },
            };
        }
        // `.overflow-numbering`: the tag follows the formula and the view
        // shrinks to fit, scaled about its left centre.
        let sm = if d < 1. {
            math::layout(src, true, mpx * d, color, eqno, window).unwrap_or(m.clone())
        } else {
            m.clone()
        };
        let view_w = a + 4.;
        let base = (top + 15. + m.ascent) * d;
        return EqGeom {
            ix,
            display,
            adv: row_w,
            anchor: Anchor::Middle { height: view_h },
            view: [1., top * d, view_w * d, view_h * d],
            placeholder: false,
            body: EqBody::Math {
                at: [1. + 2. * d, base],
                tag_at: sm.tag.as_ref().map(|_| [1. + 2. * d + sm.width, base]),
                math: sm,
            },
        };
    }
    // Inline: `.editor-kit-equation-view { padding: 0 2px; min-width: 16px }`. The formula's
    // baseline is the words'; the view (hover, selection, click) is KaTeX's own line box, and
    // the row grows only for a formula taller than the words.
    let view_w = (m.width + 4.).max(16.);
    let d = ((row_w - 4.) / (m.width + 1.)).min(1.);
    let (math, d) = if d < 1. {
        (
            math::layout(src, false, mpx * d, color, eqno, window).unwrap_or(m),
            d,
        )
    } else {
        (m, 1.)
    };
    // A caption's line does not grow for its formulas.
    let (ascent, depth) = if caption {
        (0., 0.)
    } else {
        (math.own_ascent, math.own_depth)
    };
    EqGeom {
        ix,
        display,
        adv: (view_w + 2.).min(row_w),
        anchor: Anchor::Baseline { ascent, depth },
        view: [1., -math.ascent, view_w * d, math.ascent + math.depth],
        placeholder: false,
        body: EqBody::Math {
            at: [1. + 2. * d, 0.],
            tag_at: None,
            math,
        },
    }
}

fn font_for(spec: &TextSpec, m: &Marks) -> Font {
    let family: SharedString = if spec.mono || m.code {
        theme::mono_font().into()
    } else if let Some(f) = spec.font {
        f.into()
    } else if spec.doc_font {
        theme::body_font().into()
    } else {
        theme::ui_family().into()
    };
    Font {
        family,
        features: FontFeatures::default(),
        // a field drawn as the UI's own labels (`font` the UI's sans: a table's cell) falls back as they do
        fallbacks: if spec.font == Some(theme::DOC_UI_FONT) {
            None
        } else {
            // On the web the Arabic and Hebrew faces are registered on first sight (script_fonts);
            // native falls back through its own text stack, so the list stays empty there.
            let mut names: Vec<String> = vec!["PingFang SC".into(), "Apple Color Emoji".into()];
            names.extend(crate::script_fonts::loaded_families().map(str::to_owned));
            Some(FontFallbacks::from_fonts(names))
        },
        weight: if m.bold { bold_weight() } else { spec.weight },
        style: if m.italic || spec.italic {
            FontStyle::Italic
        } else {
            FontStyle::Normal
        },
    }
}

/// What a shaped line depends on: the block, its text, its runs' marks (which choose the faces,
/// weights and colours), its look, and the theme generation. A mark change must move it: toggling
/// bold over the same text is a new layout, not the regular's reused (QA 54 G: the screenshots of
/// bold on and off were pixel-identical because the key saw only the text).
fn layout_seed(
    id: BlockId,
    text: &str,
    runs: &[crate::model::Run],
    placeholder: Option<&str>,
    marked: Option<&Range<usize>>,
    hidden: Option<&Range<usize>>,
    spec: &TextSpec,
) -> u64 {
    let mut kh = FxHasher::default();
    id.hash(&mut kh);
    text.hash(&mut kh);
    placeholder.hash(&mut kh);
    marked.map(|r| (r.start, r.end)).hash(&mut kh);
    hidden.map(|r| (r.start, r.end)).hash(&mut kh);
    for r in runs {
        r.len.hash(&mut kh);
        r.marks.hash(&mut kh);
    }
    spec.size.to_bits().hash(&mut kh);
    spec.line_height.to_bits().hash(&mut kh);
    spec.weight.0.to_bits().hash(&mut kh);
    spec.mono.hash(&mut kh);
    spec.wrap.hash(&mut kh);
    spec.letter_spacing.to_bits().hash(&mut kh);
    spec.doc_font.hash(&mut kh);
    spec.font.hash(&mut kh);
    spec.italic.hash(&mut kh);
    spec.caption_math.hash(&mut kh);
    // Shaped lines bake colour, dimming, strike and underline into their runs (A02-07: a
    // ticked to-do kept its old colour and no strike).
    for c in [spec.color.h, spec.color.s, spec.color.l, spec.color.a] {
        c.to_bits().hash(&mut kh);
    }
    spec.dim_marks.hash(&mut kh);
    spec.strike_all.hash(&mut kh);
    spec.link_underline.hash(&mut kh);
    f32::from(spec.shift.x).to_bits().hash(&mut kh);
    f32::from(spec.shift.y).to_bits().hash(&mut kh);
    crate::themes::generation().hash(&mut kh);
    kh.finish()
}

/// `strong { font-weight }` (700).
fn bold_weight() -> FontWeight {
    FontWeight(theme::style().num("strong.weight"))
}

/// A wiki chip's inline padding (mockup `.wl{padding:1px 5px}`).
const WIKI_PAD: f32 = 5.;

/// The space a wiki chip leaves after its last glyph: WIKI_PAD always
/// (round 4: no tuck). The link keeps its full room on both sides in every
/// case, and punctuation follows after that room, outside the fill.
fn wiki_right_pad(_next: Option<char>) -> f32 {
    WIKI_PAD
}

/// Item 5 (rounds 3-4): the chip fill's right extension past its last segment's
/// rect is always 0. The rect's right edge is the shifted end position, which
/// already carries the full right room (wiki_right_pad, untucked in round 4)
/// at the text's end as much as mid-text, so the fill's inside pad is
/// WIKI_PAD on both sides of the link's own words in every case, and
/// punctuation follows after that room, outside the fill.
fn wiki_fill_right(_next: Option<char>, _at_text_end: bool) -> f32 {
    0.
}

/// A `[[wiki]]` link: drawn as a chip in the ink colour (design/mockup.html `.wl`), not as a link.
fn is_wiki(m: &Marks) -> bool {
    m.link
        .as_deref()
        .is_some_and(|l| l.starts_with("delu-wiki:"))
}

fn span_color(spec: &TextSpec, m: &Marks) -> Hsla {
    if is_wiki(m) {
        return spec.color;
    }
    if m.link.is_some() {
        return Theme::link();
    }
    let st = theme::style();
    // `code`, then `strong`, then `em` (a bold italic run takes the bold colour).
    let own = if spec.mono {
        None
    } else if m.code {
        st.color("code.color")
    } else if m.bold {
        st.color("strong.color")
    } else if m.italic {
        st.color("em.color")
    } else {
        None
    };
    let c = match m.text_color.as_ref().and_then(|c| theme::text_color(&c.0)) {
        Some(c) if spec.dim_marks => c.opacity(0.7),
        Some(c) => c,
        None => own.unwrap_or(spec.color),
    };
    // Strikethrough: colour blended 35% toward the background.
    if m.strike && !crate::settings::feishu() {
        c.opacity(c.a * 0.65)
    } else {
        c
    }
}

/// A run's highlight, dimmed in a quote like its ink.
fn mark_bg(spec: &TextSpec, m: &Marks) -> Option<Hsla> {
    m.bg_color
        .as_ref()
        .and_then(|c| theme::bg_color(&c.0))
        .map(|c| if spec.dim_marks { c.opacity(0.7) } else { c })
}

/// A run's ink and highlight as the page draws them. The folder page's cards colour their text
/// with it too (`folder_page::thumb_runs`), so a note reads in the same colours in its card as open.
pub fn run_colors(spec: &TextSpec, m: &Marks) -> (Hsla, Option<Hsla>) {
    let (ink, bg) = (span_color(spec, m), mark_bg(spec, m));
    (
        if bg.is_some() {
            crate::theme::on_mark(ink)
        } else {
            ink
        },
        bg,
    )
}

use crate::editor_ui::{cjk_punct_font, is_cjk_punct};

/// A family the platform has: a missing one resolves to GPUI's last-resort
/// face in its regular style, so quotes in bold or italic text lost theirs (#419).
#[cfg(target_vendor = "apple")]
const QUOTE_FONT: &str = "Helvetica Neue";
#[cfg(target_os = "windows")]
const QUOTE_FONT: &str = "Segoe UI";
#[cfg(not(any(target_vendor = "apple", target_os = "windows")))]
const QUOTE_FONT: &str = crate::theme::SYSTEM_FONT;

/// Shaped in place of an equation's U+FFFC: same UTF-8 length, a glyph of
/// the text font (so the line's ascent is unchanged).
const EQ_STAND_IN: &str = "\u{2013}";

pub struct PlacedEq {
    /// Box left edge, at the height its anchor names.
    origin: Point<Pixels>,
    view: Bounds<Pixels>,
    hitbox: Hitbox,
    geom: Rc<EqGeom>,
}

/// What prepaint resolved: equations and the field's horizontal scroll.
pub struct Prepaint {
    placed: Vec<PlacedEq>,
    sx: Pixels,
}

thread_local! {
    /// The equation under a pressed mouse button (`:active`).
    static EQ_PRESSED: std::cell::Cell<Option<(BlockId, usize)>> = const { std::cell::Cell::new(None) };
}

fn is_quote(ch: char) -> bool {
    matches!(ch, '\u{2018}' | '\u{2019}' | '\u{201C}' | '\u{201D}')
}

/// #419: the curly quotes that belong to Chinese text, by byte offset: those
/// right next to a Han character or Chinese punctuation, and the other one of
/// their pair (`用“Delupad”打开`: both). They take the Chinese face, the rest
/// stay Latin. A quote with no pair (an apostrophe) goes by its own neighbours.
fn cjk_quotes(text: &str) -> Vec<usize> {
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let chinese = |j: Option<usize>| {
        j.and_then(|j| chars.get(j))
            .is_some_and(|&(_, ch)| is_cjk(ch) || is_cjk_punct(ch))
    };
    let mut on: Vec<bool> = (0..chars.len())
        .map(|i| is_quote(chars[i].1) && (chinese(i.checked_sub(1)) || chinese(Some(i + 1))))
        .collect();
    let (mut double, mut single) = (vec![], vec![]);
    for (i, &(_, ch)) in chars.iter().enumerate() {
        let open = match ch {
            '\u{201C}' => {
                double.push(i);
                continue;
            }
            '\u{2018}' => {
                single.push(i);
                continue;
            }
            '\u{201D}' => double.pop(),
            '\u{2019}' => single.pop(),
            _ => continue,
        };
        if let Some(o) = open {
            let both = on[o] || on[i];
            (on[o], on[i]) = (both, both);
        }
    }
    chars
        .iter()
        .zip(on)
        .filter(|(_, on)| *on)
        .map(|(&(at, _), _)| at)
        .collect()
}

/// Replace the runs overlapping `hidden` with transparent ones, splitting at
/// its edges: the lifted run leaves its old place but keeps the line's shape.
fn hide_runs(runs: Vec<TextRun>, hidden: Range<usize>) -> Vec<TextRun> {
    if hidden.is_empty() {
        return runs;
    }
    let mut out = Vec::with_capacity(runs.len() + 2);
    let mut at = 0;
    for run in runs {
        let end = at + run.len;
        let h0 = hidden.start.clamp(at, end);
        let h1 = hidden.end.clamp(at, end);
        if h0 > at {
            let mut r = run.clone();
            r.len = h0 - at;
            out.push(r);
        }
        if h1 > h0 {
            let mut r = run.clone();
            r.len = h1 - h0;
            r.color = transparent_black();
            r.background_color = None;
            r.underline = None;
            r.strikethrough = None;
            out.push(r);
        }
        if end > h1 {
            let mut r = run;
            r.len = end - h1;
            out.push(r);
        }
        at = end;
    }
    out
}

pub fn build_runs(
    text: &RichText,
    spec: &TextSpec,
    marked: Option<&Range<usize>>,
    highlight: Option<&Vec<crate::highlight::Span>>,
) -> Vec<TextRun> {
    let mut runs = vec![];
    let chinese_quotes = if text.text.chars().any(is_quote) {
        cjk_quotes(&text.text)
    } else {
        vec![]
    };
    // A lexer's spans come in order and apart: each cut window then finds its span by
    // binary search, not a scan of all of them (A02-06: quadratic on a long code block).
    let ordered = highlight.is_some_and(|h| h.windows(2).all(|w| w[0].0.end <= w[1].0.start));
    for (range, m) in text.spans() {
        // Split by the marked (IME) range and syntax highlight boundaries.
        let mut cuts = vec![range.start, range.end];
        if let Some(mr) = marked {
            cuts.push(mr.start.clamp(range.start, range.end));
            cuts.push(mr.end.clamp(range.start, range.end));
        }
        if let Some(h) = highlight {
            for (r, _, _) in h
                .iter()
                .filter(|(r, _, _)| r.start < range.end && r.end > range.start)
            {
                cuts.push(r.start.clamp(range.start, range.end));
                cuts.push(r.end.clamp(range.start, range.end));
            }
        }
        // Curly quotes render in a Latin-width face (QUOTE_FONT) rather
        // than the body face's full-width ones, but in Chinese text in the
        // Chinese one (`cjk_quotes`).
        for (i, ch) in text
            .text
            .get(range.clone())
            .unwrap_or_default()
            .char_indices()
        {
            if is_quote(ch) || is_cjk_punct(ch) {
                cuts.push(range.start + i);
                cuts.push(range.start + i + ch.len_utf8());
            }
        }
        // An off-boundary IME or highlight edge is dropped, never sliced at (A02-10).
        cuts.retain(|&c| text.text.is_char_boundary(c));
        cuts.sort();
        cuts.dedup();
        for w in cuts.windows(2) {
            let (a, b) = (w[0], w[1]);
            if a >= b {
                continue;
            }
            let mut color = span_color(spec, m);
            let mut hl_italic = false;
            let span = highlight.and_then(|h| {
                if ordered {
                    h.get(h.partition_point(|(r, _, _)| r.end <= a))
                        .filter(|(r, _, _)| r.start <= a && b <= r.end)
                } else {
                    h.iter().find(|(r, _, _)| r.start <= a && b <= r.end)
                }
            });
            if let Some((_, hc, it)) = span {
                color = *hc;
                hl_italic = *it;
            }
            let in_marked =
                marked.is_some_and(|mr| mr.start <= a && b <= mr.end && mr.start < mr.end);
            // `a { text-decoration: underline }`: links stay underlined, not
            // only while being edited.
            let link_line = m.link.is_some()
                && !is_wiki(m)
                && !m.underline
                && !in_marked
                && theme::style().flag("a.underline");
            let underline = if link_line {
                Some(UnderlineStyle {
                    thickness: px(1.),
                    color: Some(theme::style().color("a.underline-color").unwrap_or(color)),
                    wavy: false,
                })
            } else if in_marked
                || m.underline
                || (spec.link_underline && m.link.is_some() && !is_wiki(m))
            {
                Some(UnderlineStyle {
                    thickness: px(1.),
                    color: Some(color),
                    wavy: false,
                })
            } else {
                None
            };
            let mut font = font_for(spec, m);
            if !spec.mono && !m.code {
                // A family the reader picked keeps the ones it draws itself.
                let own = crate::fonts::own_glyphs(&font.family);
                if text
                    .text
                    .get(a..b)
                    .unwrap_or_default()
                    .chars()
                    .all(is_quote)
                {
                    // Cut one by one, so `a` is the quote.
                    // In Chinese text the Chinese face's; without one (not
                    // installed here), as in Latin text.
                    match (
                        chinese_quotes.binary_search(&a).is_ok(),
                        own.cjk_punct,
                        cjk_punct_font(),
                    ) {
                        (true, true, _) => {}
                        (true, false, Some(f)) => font.family = f.into(),
                        _ if !own.quotes => font.family = QUOTE_FONT.into(),
                        _ => {}
                    }
                } else if !own.cjk_punct
                    && text
                        .text
                        .get(a..b)
                        .unwrap_or_default()
                        .chars()
                        .all(is_cjk_punct)
                    && let Some(f) = cjk_punct_font()
                {
                    font.family = f.into();
                }
            }
            if hl_italic {
                font.style = FontStyle::Italic;
            }
            if m.code && !spec.mono {
                font.weight = if m.bold {
                    bold_weight()
                } else {
                    FontWeight::NORMAL
                };
            }
            let background_color = mark_bg(spec, m);
            let fonts = match &spec.font_runs {
                Some(f) => f(text.text.get(a..b).unwrap_or_default()),
                None => vec![(b - a, font)],
            };
            for (len, font) in fonts {
                runs.push(TextRun {
                    len,
                    font,
                    color: if background_color.is_some() {
                        crate::theme::on_mark(color)
                    } else {
                        color
                    },
                    background_color,
                    underline,
                    // Painted by `RichTextElement::paint`, see `paint_strikes`.
                    strikethrough: None,
                });
            }
        }
    }
    runs
}

/// One piece of a byte range painted as its own word this frame: the laid rect moved by the
/// word's re-flow offset (a text drag's or a re-wrap's glide) and its ink.
#[derive(Clone, Debug)]
pub struct PaintedRect {
    pub range: Range<usize>,
    pub bounds: Bounds<Pixels>,
    pub ink: f32,
}

/// Test probe: the rectangles the text element painted as backgrounds and marks this frame,
/// so a render test can check they sit on their own glyphs (`painted_quads` does not see the
/// page's layered primitives). Records what was handed to `paint_quad`, not a recomputation.
#[cfg(test)]
pub(crate) mod deco_probe {
    use super::*;
    use std::cell::Cell;

    thread_local! {
        static RECTS: RefCell<Vec<(u64, &'static str, Range<usize>, Bounds<Pixels>, f32)>> =
            const { RefCell::new(Vec::new()) };
        static ON: Cell<bool> = const { Cell::new(false) };
    }

    pub(crate) fn start() {
        RECTS.with(|r| r.borrow_mut().clear());
        ON.with(|o| o.set(true));
    }

    pub(crate) fn take() -> Vec<(u64, &'static str, Range<usize>, Bounds<Pixels>, f32)> {
        ON.with(|o| o.set(false));
        RECTS.with(|r| std::mem::take(&mut *r.borrow_mut()))
    }

    pub(crate) fn record(
        block: BlockId,
        kind: &'static str,
        range: Range<usize>,
        b: Bounds<Pixels>,
        ink: f32,
    ) {
        if ON.with(Cell::get) {
            RECTS.with(|r| r.borrow_mut().push((block.0, kind, range, b, ink)));
        }
    }
}

/// Where a formula was painted. A block formula records its ascent; an inline one its ascent
/// per px of its words and, for the same row, the baseline the words are painted on (the row's
/// height, with the line height as the ink).
#[cfg(test)]
fn record_formula(
    block: BlockId,
    eq: &EqGeom,
    layout: &TextLayout,
    baseline: Point<Pixels>,
    ascent: f32,
    words: f32,
) {
    let at = eq.ix..eq.ix + 3;
    let painted = Bounds::new(baseline, size(px(0.), px(0.)));
    if eq.display {
        return deco_probe::record(block, "block-formula", at, painted, ascent);
    }
    let Some(r) = layout.row(layout.row_for(eq.ix)) else {
        return;
    };
    let l = &layout.lines[r.hard].1.unwrapped_layout;
    let lh = layout.line_height;
    let text = layout.bounds.top() + r.y + r.base_dy + (lh - l.ascent - l.descent) / 2. + l.ascent;
    let row = Bounds::new(point(baseline.x, text), size(px(0.), r.h));
    deco_probe::record(block, "formula", at.clone(), painted, ascent / words);
    deco_probe::record(block, "formula-text", at, row, lh.into());
}

impl RichTextElement {
    /// The place and ink a byte range is painted at this frame. Inside a moving block the re-flow
    /// table gives each word its own offset and fade, so a background splits per word where the
    /// words part; elsewhere the page row's own shift moves the whole range. A chip, an inline
    /// code fill, a highlight, a find hit, a strike, an underline and the selection all read this,
    /// never the laid rects alone.
    fn painted_range(
        &self,
        layout: &TextLayout,
        reflow: Option<&Rc<ReflowPaint>>,
        range: Range<usize>,
    ) -> Vec<PaintedRect> {
        let row = point(px(0.), self.spec.drag_shift);
        let Some(rf) = reflow else {
            // One piece per painted row, each with the bytes that row carries: a chip wrapped
            // over two rows is two fills, and a background behind a page row that moved is the
            // same fill moved with it.
            let painted = layout.painted();
            let mut out = Vec::new();
            for r in &layout.rows[painted] {
                let sub = r.range.start.max(range.start)..r.range.end.min(range.end);
                if sub.is_empty() {
                    continue;
                }
                for b in layout.rects_for(sub.clone()) {
                    out.push(PaintedRect {
                        range: sub.clone(),
                        bounds: Bounds::new(b.origin + row, b.size),
                        ink: 1.,
                    });
                }
            }
            return out;
        };
        let units = rf.units.borrow();
        let glyphs = rf.glyphs.borrow();
        let first = units.partition_point(|u| u.range.end <= range.start);
        let mut out: Vec<PaintedRect> = Vec::new();
        // One piece at `by`/`ink`: merge a segment that abuts the previous one at the same
        // ink, as a range whose words move together was one quad before the glide.
        let emit = |sub: &Range<usize>, by: Point<Pixels>, ink: f32, out: &mut Vec<PaintedRect>| {
            for r in layout.rects_for(sub.clone()) {
                let b = Bounds::new(r.origin + by + row, r.size);
                if let Some(prev) = out.last_mut()
                    && (prev.ink - ink).abs() < 1e-4
                    && (prev.bounds.top() - b.top()).abs() < px(0.01)
                    && (prev.bounds.bottom() - b.bottom()).abs() < px(0.01)
                    && (prev.bounds.right() - b.left()).abs() < px(0.51)
                {
                    prev.bounds.size.width = b.right() - prev.bounds.left();
                    prev.range.end = sub.end;
                    continue;
                }
                out.push(PaintedRect {
                    range: sub.clone(),
                    bounds: b,
                    ink,
                });
            }
        };
        for (wi, u) in units.iter().enumerate().skip(first) {
            if u.range.start >= range.end {
                break;
            }
            let sub = u.range.start.max(range.start)..u.range.end.min(range.end);
            if sub.is_empty() {
                continue;
            }
            // Glyph entries split the word's piece where they fly separately; bytes no
            // glyph covers (a skipped cluster) keep the word's offset and ink.
            let mut cursor = sub.start;
            if !glyphs.is_empty() {
                let g0 = glyphs.partition_point(|g| g.range.end <= sub.start);
                for g in glyphs.iter().skip(g0) {
                    if g.range.start >= sub.end || g.unit != wi {
                        break;
                    }
                    if g.range.start > cursor {
                        let gap = cursor..g.range.start.min(sub.end);
                        emit(&gap, u.by, u.opacity, &mut out);
                    }
                    let piece = g.range.start.max(sub.start)..g.range.end.min(sub.end);
                    if !piece.is_empty() {
                        emit(&piece, g.by, g.opacity, &mut out);
                        cursor = cursor.max(piece.end);
                    }
                }
            }
            if cursor < sub.end {
                emit(&(cursor..sub.end), u.by, u.opacity, &mut out);
            }
        }
        out
    }

    /// The painted place of a caret offset: its laid point moved like the word it sits in.
    fn painted_point(
        &self,
        layout: &TextLayout,
        reflow: Option<&Rc<ReflowPaint>>,
        at: usize,
    ) -> Point<Pixels> {
        let p = layout.position_for(at);
        let row = point(px(0.), self.spec.drag_shift);
        let Some(rf) = reflow else {
            return p + row;
        };
        let glyphs = rf.glyphs.borrow();
        if !glyphs.is_empty() {
            let i = glyphs.partition_point(|g| g.range.end <= at);
            if let Some(g) = glyphs.get(i).filter(|g| g.range.contains(&at)) {
                return p + g.by + row;
            }
        }
        let units = rf.units.borrow();
        let i = units.partition_point(|u| u.range.end <= at);
        match units.get(i).filter(|u| u.range.contains(&at)) {
            Some(u) => p + u.by + row,
            None => p + row,
        }
    }
}

impl Element for RichTextElement {
    type RequestLayoutState = LayoutState;
    type PrepaintState = Prepaint;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let state = LayoutState {
            prepared: Rc::new(RefCell::new(None)),
            reflow: Rc::new(RefCell::new(None)),
        };
        // The web build's Arabic and Hebrew faces are registered on the first block that shows
        // one (script_fonts); this redraw lets blocks shaped earlier pick them up.
        if crate::script_fonts::ensure(&self.text.text, cx) {
            window.request_animation_frame();
        }
        let font_size = px(self.spec.size);
        let line_height = px(self.spec.line_height);
        // Lines' ascent and descent, which place the baseline in the line box: board text takes the
        // board's (`TextSpec::metrics`), other text its own font's, as a CSS strut does under a fixed
        // line-height. Shaping takes the largest of every run's font: a full-width comma (set in
        // `CJK_PUNCT_FONT`), inline code or a fallback face (Windows, Linux) moved the whole line by
        // 0.3–0.5pt, up or down by the family, as it was typed and deleted.
        let fixed = self.spec.metrics.is_some();
        let metrics = self
            .spec
            .metrics
            .map(|(a, d)| (px(a), px(d)))
            .unwrap_or_else(|| {
                let ts = window.text_system();
                let id = ts.resolve_font(&font_for(&self.spec, &Marks::default()));
                // Font metrics' descent is signed (below the baseline); shaped line layouts' is a distance.
                (
                    ts.ascent(id, font_size),
                    px(f32::from(ts.descent(id, font_size)).abs()),
                )
            });
        // `[[wiki]]` chips carry the mockup's 5 px inline padding: the text after one moves over by it
        let wiki: Vec<Range<usize>> = if self.spec.mono {
            vec![]
        } else {
            self.text
                .spans()
                .filter(|(_, m)| is_wiki(m))
                .map(|(r, _)| r)
                .collect()
        };
        let mut eq_src: Vec<(usize, ObjSrc)> = vec![];
        let (text, runs) = if self.text.is_empty() {
            match &self.placeholder {
                Some(ph) => {
                    let mut spec = self.spec.clone();
                    spec.color = self.placeholder_color.unwrap_or(Theme::block_placeholder());
                    let rt = RichText::plain(ph.to_string());
                    let runs = build_runs(&rt, &spec, None, None);
                    (ph.clone(), runs)
                }
                None => (SharedString::default(), vec![]),
            }
        } else {
            let hl = self.highlight.as_ref().map(|f| f(&self.text.text));
            let mut runs = build_runs(&self.text, &self.spec, self.marked.as_ref(), hl.as_ref());
            let mut text = self.text.text.clone();
            for (r, m) in self.text.spans() {
                let Some(obj) = m.inline.as_ref() else {
                    continue;
                };
                if let Some(src) = obj.equation() {
                    for (i, _) in self
                        .text
                        .text
                        .get(r.clone())
                        .unwrap_or_default()
                        .char_indices()
                    {
                        eq_src.push((r.start + i, ObjSrc::Eq(src.to_string())));
                    }
                } else if let Some(f) = obj.file() {
                    for (i, _) in self
                        .text
                        .text
                        .get(r.clone())
                        .unwrap_or_default()
                        .char_indices()
                    {
                        eq_src.push((r.start + i, ObjSrc::File(f.clone())));
                    }
                } else if let Some(l) = obj.doc_link() {
                    for (i, _) in self
                        .text
                        .text
                        .get(r.clone())
                        .unwrap_or_default()
                        .char_indices()
                    {
                        eq_src.push((r.start + i, ObjSrc::Doc(l.clone())));
                    }
                } else if let Some(id) = obj.footnote() {
                    for (i, _) in self
                        .text
                        .text
                        .get(r.clone())
                        .unwrap_or_default()
                        .char_indices()
                    {
                        eq_src.push((r.start + i, ObjSrc::Note(id.to_string())));
                    }
                } else if let Some(&rm) = obj.reminder() {
                    for (i, _) in self
                        .text
                        .text
                        .get(r.clone())
                        .unwrap_or_default()
                        .char_indices()
                    {
                        eq_src.push((r.start + i, ObjSrc::Rem(rm)));
                    }
                } else if let Some(b) = obj.button() {
                    for (i, _) in self
                        .text
                        .text
                        .get(r.clone())
                        .unwrap_or_default()
                        .char_indices()
                    {
                        let ix = r.start + i;
                        match &self.button_edit {
                            Some((e, pb)) if *e == ix => {
                                eq_src.push((ix, ObjSrc::Btn(pb.clone(), true)))
                            }
                            _ => eq_src.push((ix, ObjSrc::Btn(b.clone(), false))),
                        }
                    }
                }
            }
            if !eq_src.is_empty() {
                // Shape each equation as an invisible stand-in of the same
                // UTF-8 length, widened to the equation's box afterwards.
                for (ix, _) in &eq_src {
                    text.replace_range(*ix..*ix + 3, EQ_STAND_IN);
                }
                let mut off = 0;
                for run in &mut runs {
                    if eq_src
                        .iter()
                        .any(|(ix, _)| *ix >= off && *ix < off + run.len)
                    {
                        run.color = transparent_black();
                        run.background_color = None;
                        run.underline = None;
                    }
                    off += run.len;
                }
            }
            if let Some(hidden) = &self.hidden {
                runs = hide_runs(runs, hidden.clone());
            }
            (SharedString::from(text), runs)
        };
        let wrap = self.spec.wrap;
        let spacing = px(self.spec.letter_spacing);
        let fs = self.spec.size;
        let color = self.spec.color;
        let eq_counter = self.eq_counter;
        let spec = self.spec.clone();
        let breaks = self.spec.breaks.clone();
        let mut style = Style::default();
        let fit = self.fit_content && !wrap;
        if fit {
            style.min_size.width = relative(1.).into();
            style.flex_shrink = 0.;
        } else {
            style.size.width = relative(1.).into()
        }
        let morph_paint = self.morph.clone();
        let morph_text = morph_paint.is_some().then(|| self.text.clone());
        let st = state.prepared.clone();
        let anim = self.reflow_anim.clone();
        let reflow_id = self.id;
        let reflow_placeholder = self.placeholder.is_some() && self.text.is_empty();
        let paint_slot = state.reflow.clone();
        // A shaped line and its row heights only depend on the block's text, its look and the
        // width. Anything with eq/board-specific layout has geometry from closures we cannot
        // key, so it takes the old path. The theme generation covers font and zoom changes.
        let cacheable =
            eq_src.is_empty() && self.spec.breaks.is_none() && self.spec.font_runs.is_none();
        let mut key_seed = layout_seed(
            self.id,
            text.as_ref(),
            &self.text.runs,
            self.placeholder.as_deref(),
            self.marked.as_ref(),
            self.hidden.as_ref(),
            &self.spec,
        );
        if let Some(m) = &morph_paint {
            // The older side shapes beside this one: its text is part of the
            // layout's identity, or a different pair would reuse this table.
            let mut h = FxHasher::default();
            match &m.side {
                MorphSide::Changed(rt) => {
                    rt.text.hash(&mut h);
                    rt.runs.len().hash(&mut h);
                }
                MorphSide::Opens => 1u8.hash(&mut h),
                MorphSide::Closes => 2u8.hash(&mut h),
            }
            m.words.hash(&mut h);
            key_seed ^= h.finish().rotate_left(17);
        }
        let cache = self.cache.clone();
        let layout_id =
            window.request_measured_layout(style, move |known, available, window, _cx| {
                let wrap_width = if wrap {
                    known.width.or(match available.width {
                        AvailableSpace::Definite(x) => Some(x),
                        _ => None,
                    })
                } else {
                    None
                };
                if let Some(p) = st.borrow().as_ref()
                    && p.wrap_width == wrap_width
                    && (morph_paint.is_none() || p.morph.is_some())
                {
                    return size(
                        known.width.unwrap_or(if fit { p.width } else { px(0.) }),
                        morph_height(p, morph_paint.as_deref()),
                    );
                }
                let key = cacheable.then(|| {
                    let mut h = FxHasher::default();
                    key_seed.hash(&mut h);
                    wrap_width.map(|p| f32::from(p).to_bits()).hash(&mut h);
                    h.finish()
                });
                if let Some(key) = key
                    && let Some(p) = cache.borrow().prepared(key)
                {
                    // A width that was shaped before (the landing's closed width often was, in
                    // the frames before the sidebar opened) hits this cache: the re-wrap must
                    // register here too, or the frame that changed the width paints unglided.
                    if let (true, Some(anim), [line]) =
                        (cacheable, anim.as_ref(), p.lines.as_slice())
                    {
                        let paint = anim.borrow_mut().paragraph(super::reflow_anim::Paragraph {
                            id: reflow_id,
                            text: text.as_ref(),
                            line: &line.1.unwrapped_layout,
                            line_height: p.line_height,
                            wrap_width: p.wrap_width,
                            placeholder: reflow_placeholder,
                        });
                        *paint_slot.borrow_mut() = paint;
                    }
                    let w = if fit { p.width } else { px(0.) };
                    *st.borrow_mut() = Some(p.clone());
                    return size(
                        known.width.unwrap_or(w),
                        morph_height(&p, morph_paint.as_deref()),
                    );
                }
                let custom =
                    spacing != px(0.) || !eq_src.is_empty() || breaks.is_some() || !wiki.is_empty();
                let mut lines = window
                    .text_system()
                    .shape_text(
                        text.clone(),
                        font_size,
                        &runs,
                        if custom { None } else { wrap_width },
                        None,
                    )
                    .unwrap_or_default();
                let row_w = wrap_width.or(known.width).map_or(f32::INFINITY, f32::from);
                let mut eqno = eq_counter;
                let eqs: Vec<Rc<EqGeom>> = eq_src
                    .iter()
                    .map(|(ix, src)| match src {
                        ObjSrc::Eq(src) => {
                            let g = Rc::new(eq_geom(
                                *ix,
                                src,
                                fs,
                                spec.caption_math,
                                row_w,
                                color,
                                eqno,
                                window,
                            ));
                            eqno += math::numbers_in(src);
                            g
                        }
                        ObjSrc::Btn(b, editing) => {
                            Rc::new(button_geom(*ix, b, *editing, &spec, row_w, window))
                        }
                        ObjSrc::File(f) => Rc::new(file_geom(*ix, f, &spec, row_w, window)),
                        ObjSrc::Rem(r) => Rc::new(reminder_geom(*ix, r, &spec, window)),
                        ObjSrc::Doc(l) => Rc::new(doc_geom(*ix, l, &spec, row_w, window)),
                        ObjSrc::Note(id) => Rc::new(note_geom(*ix, id, &spec, window)),
                    })
                    .collect();
                let mut start = 0;
                let mut out = vec![];
                let mut line_rows: Vec<LineRows> = vec![];
                let mut rows = vec![];
                let mut h = px(0.);
                let mut w = px(0.);
                for mut l in lines.drain(..) {
                    let len = l.len();
                    let line_eqs: Vec<&EqGeom> = eqs
                        .iter()
                        .map(|e| &**e)
                        .filter(|e| e.ix >= start && e.ix < start + len)
                        .collect();
                    if let Some(b) = &breaks {
                        let rows = b(&l.text);
                        break_line(&mut l, &rows);
                    } else if custom {
                        let pads: Vec<Range<usize>> = wiki
                            .iter()
                            .filter(|r| r.start >= start && r.end <= start + len)
                            .map(|r| r.start - start..r.end - start)
                            .collect();
                        adjust_line(&mut l, spacing, &line_eqs, &pads, start, wrap_width);
                    }
                    let (ascent, descent) = metrics;
                    // A line in the text's font alone keeps its own (the same, to rounding).
                    let src = &l.unwrapped_layout;
                    if fixed
                        || (src.ascent - ascent).abs() > px(0.01)
                        || (src.descent - descent).abs() > px(0.01)
                    {
                        let layout = LineLayout {
                            font_size: src.font_size,
                            width: src.width,
                            ascent,
                            descent,
                            runs: src.runs.clone(),
                            len: src.len,
                        };
                        let wrapped = WrappedLineLayout {
                            unwrapped_layout: std::sync::Arc::new(layout),
                            wrap_boundaries: l.wrap_boundaries().into(),
                            wrap_width: l.wrap_width,
                        };
                        let target: &mut std::sync::Arc<WrappedLineLayout> = &mut l;
                        *target = std::sync::Arc::new(wrapped);
                    }
                    // Row heights: the line box grows to contain equation boxes.
                    let layout = &l.unwrapped_layout;
                    let base = (line_height - layout.ascent - layout.descent) / 2. + layout.ascent;
                    let rtl = bidi::has_rtl(&l.text);
                    let mut cuts: Vec<usize> =
                        row_starts_given(&l, rtl).into_iter().map(|r| r.0).collect();
                    cuts.push(len + 1);
                    let (line_first, line_top, line_len) = (rows.len(), h, cuts.len() - 1);
                    let mut uniform = true;
                    for c in cuts.windows(2) {
                        let (mut top, mut bottom) = (px(0.), line_height);
                        for e in line_eqs
                            .iter()
                            .filter(|e| e.ix - start >= c[0] && e.ix - start < c[1])
                        {
                            let (t, b) = match e.anchor {
                                Anchor::Baseline { ascent, depth } => {
                                    (base - px(ascent), base + px(depth))
                                }
                                Anchor::Middle { height } => {
                                    let mid = base - px(EQ_MIDDLE * fs);
                                    (mid - px(height / 2.), mid + px(height / 2.))
                                }
                                Anchor::LineTop { top, bottom } => (px(top), px(bottom)),
                            };
                            top = top.min(t);
                            bottom = bottom.max(b);
                        }
                        let (rh, rbase) = (bottom - top, -top);
                        uniform &= rh == line_height && rbase == px(0.);
                        rows.push((rh, rbase));
                        h += rh;
                    }
                    line_rows.push(LineRows {
                        first: line_first,
                        top: line_top,
                        height: h - line_top,
                        rows: line_len,
                        uniform,
                        rtl,
                    });
                    w = w.max(l.width());
                    out.push((start, l));
                    start += len + 1;
                }
                if out.is_empty() {
                    h = line_height;
                }
                let width = known.width.unwrap_or(w);
                let mut prepared = Prepared {
                    lines: Rc::new(out),
                    wrap_width,
                    line_height,
                    rows,
                    line_rows,
                    height: h,
                    width: w,
                    eqs,
                    morph: None,
                };
                // History scrub (slice 2): shape the older side beside this
                // one and build the blend table at this width. Only on the
                // plain path: equations and custom geometry have no second
                // shaping to mirror, so those blocks simply do not blend.
                if cacheable
                    && !custom
                    && let Some(m) = morph_paint.as_ref()
                {
                    prepared.morph = build_morph_prepared(
                        reflow_id,
                        m,
                        morph_text.as_ref(),
                        text.as_ref(),
                        &prepared,
                        &spec,
                        font_size,
                        wrap_width,
                        window,
                    );
                }
                // Shaped once per (text, look, width), never once per frame.
                if let Some(key) = key {
                    cache.borrow_mut().remember(key, &prepared);
                }
                // The animated re-wrap: this width change's table for the row's words, if the
                // column moved and the paragraph can glide (one plain hard line, laid out the
                // same way by `text_reflow`). Registered here, before prepaint, so the rows after
                // it know their height change on the same frame.
                if let (true, Some(anim), [line]) =
                    (cacheable, anim.as_ref(), prepared.lines.as_slice())
                {
                    let paint = anim.borrow_mut().paragraph(super::reflow_anim::Paragraph {
                        id: reflow_id,
                        text: text.as_ref(),
                        line: &line.1.unwrapped_layout,
                        line_height: prepared.line_height,
                        wrap_width: prepared.wrap_width,
                        placeholder: reflow_placeholder,
                    });
                    *paint_slot.borrow_mut() = paint;
                }
                let ret = size(width, morph_height(&prepared, morph_paint.as_deref()));
                *st.borrow_mut() = Some(prepared);
                ret
            });
        (layout_id, state)
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut Self::RequestLayoutState,
        window: &mut Window,
        _cx: &mut App,
    ) -> Self::PrepaintState {
        let bounds = self.spec.shifted(bounds);
        let Some(p) = state.prepared.borrow_mut().take() else {
            return Prepaint {
                placed: vec![],
                sx: px(0.),
            };
        };
        // This frame's re-wrap table (registered in the measured layout), or the moving row's
        // current one: the glyphs paint at the glide's offsets. A text drag's table wins.
        if self.reflow.is_none() {
            self.reflow = state.reflow.borrow().clone().or_else(|| {
                self.reflow_anim
                    .as_ref()
                    .and_then(|a| a.borrow().paint(self.id))
            });
        }
        // Single-line fields scroll horizontally; wrapped ones never do.
        let sx = match &self.scroll {
            Some(cell) if !self.spec.wrap && p.lines.len() == 1 => {
                let (start, line) = &p.lines[0];
                let i = self.caret.unwrap_or(0).saturating_sub(*start);
                let l = &line.unwrapped_layout;
                let rtl = if bidi::has_rtl(&line.text) {
                    bidi::x_for_index(l, &line.text, px(0.)..l.width, i)
                } else {
                    None
                };
                let caret_x = rtl.unwrap_or_else(|| l.x_for_index(i));
                let s = hscroll(
                    line.unwrapped_layout.width,
                    caret_x,
                    bounds.size.width,
                    cell.get(),
                );
                cell.set(s);
                s
            }
            Some(cell) => {
                cell.set(px(0.));
                px(0.)
            }
            None => px(0.),
        };
        // Text coordinates start `sx` to the left of the visible box; the
        // cached layout then answers hit-testing and IME in window coords.
        let text_origin = point(bounds.left() - sx, bounds.top());
        // Title travels: report line 1's paint origin and hand the workspace the
        // laid-out line, so its overlay copy is this element's own glyphs.
        if let Some(travel) = &self.travel {
            travel.land.set(Some(text_origin));
            let mut slot = travel.line.borrow_mut();
            if slot.is_none() {
                *slot = p.lines.first().map(|l| l.1.shaped_line());
            }
        }
        let lh = p.line_height;
        let cache_block = self.cache_id.unwrap_or(self.id);
        let showing_placeholder = self.text.is_empty();
        // The note page builds the mask's rows only (phase 2b); a whole-block caller builds
        // every row and keeps it in `CachedRows`, since a scroll or a blink reuses it instead
        // of walking every line. While a re-wrap table is active the block paints every row:
        // its words paint at their last places, which the new layout's row window cannot know —
        // windowing by the new rows dropped exactly the words streaming into view (and painted
        // words whose new row was on screen from old places off it). Gliding blocks are capped
        // (MAX_UNITS in reflow_anim), so the whole block is a screenful at most.
        let windowed = self.window_rows && self.reflow.is_none();
        let (rows, tops, paint_window, build_first) = if windowed {
            let mask = window.content_mask().bounds;
            let (top, bottom) = (mask.top() - bounds.top(), mask.bottom() - bounds.top());
            // Painted: what the mask shows. Built: the page's overdraw too, so a hit test or
            // a drag target just off the viewport reads exact rows; those extra rows are
            // built and published, never painted.
            let (first, count) = p.window_rows(top, bottom);
            let (build_first, build_count) =
                p.window_rows(top - self.overdraw, bottom + self.overdraw);
            let window = (build_first, build_count);
            // A frame paints the mask's rows and keeps the band this block last built;
            // while the mask stays inside that band the rows are reused as they are.
            let cached = self.cache.borrow().rows_for(
                cache_block,
                &p.lines,
                self.align,
                bounds.size.width,
                showing_placeholder,
                Some((first, count)),
            );
            let (rows, tops, built) = if let Some((rows, tops, band)) = cached {
                (rows, tops, band.unwrap_or(window))
            } else {
                let (rows, tops) = p.build_window(
                    build_first,
                    build_count,
                    bounds.size.width,
                    self.align,
                    showing_placeholder,
                );
                self.cache.borrow_mut().remember_rows(
                    cache_block,
                    &p.lines,
                    self.align,
                    bounds.size.width,
                    showing_placeholder,
                    Some(window),
                    rows.clone(),
                    tops.clone(),
                );
                (rows, tops, window)
            };
            (rows, tops, Some(RowWindow { first, count }), built.0)
        } else {
            let cached = self.cache.borrow().rows_for(
                cache_block,
                &p.lines,
                self.align,
                bounds.size.width,
                showing_placeholder,
                None,
            );
            let (rows, tops) = if let Some((rows, tops, _)) = cached {
                (rows, tops)
            } else {
                let mut rows = Vec::new();
                let mut tops: Vec<Vec<Pixels>> = vec![Vec::new(); p.lines.len()];
                let mut y = px(0.);
                let mut heights = p.rows.iter();
                for (hi, (start, line)) in p.lines.iter().enumerate() {
                    let layout = &line.unwrapped_layout;
                    let mut bounds_ix = row_starts(line);
                    bounds_ix.push((line.len(), layout.width));
                    // A line that reads right to left keeps the default (left)
                    // alignment against the right edge, as the platform text views do.
                    let align = if self.align == Align::Left && bidi::rtl_line(&line.text) {
                        Align::Right
                    } else {
                        self.align
                    };
                    for w in bounds_ix.windows(2) {
                        let (a, xa) = w[0];
                        let (b, xb) = w[1];
                        let width = xb - xa;
                        let align_dx = match align {
                            Align::Left => px(0.),
                            Align::Center => ((bounds.size.width - width) / 2.).max(px(0.)),
                            Align::Right => (bounds.size.width - width).max(px(0.)),
                        };
                        let (ra, rb) = if showing_placeholder {
                            (0, 0)
                        } else {
                            (start + a, start + b)
                        };
                        let (h, base_dy) = heights.next().copied().unwrap_or((lh, px(0.)));
                        tops[hi].push(y + base_dy);
                        rows.push(Row {
                            range: ra..rb,
                            hard: hi,
                            y,
                            h,
                            base_dy,
                            x0: xa,
                            x1: xb,
                            align_dx,
                        });
                        y += h;
                    }
                }
                let rows = Rc::new(rows);
                let tops = Rc::new(tops);
                self.cache.borrow_mut().remember_rows(
                    cache_block,
                    &p.lines,
                    self.align,
                    bounds.size.width,
                    showing_placeholder,
                    None,
                    rows.clone(),
                    tops.clone(),
                );
                (rows, tops)
            };
            (rows, tops, None, 0)
        };
        let first_row = build_first.min(p.rows.len());
        let mut layout = TextLayout {
            bounds: Bounds::new(
                point(text_origin.x, bounds.top() - self.spec.drag_shift),
                bounds.size,
            ),
            lines: p.lines.clone(),
            rows,
            tops,
            line_height: lh,
            width: bounds.size.width,
            align: self.align,
            mono: self.spec.mono,
            eqs: vec![],
            buttons: vec![],
            window: paint_window,
            first_row,
            total_rows: p.rows.len(),
            line_rows: Rc::new(p.line_rows.clone()),
            morph: p.morph.clone(),
        };
        let mut placed = vec![];
        for e in p.eqs {
            let ri = layout.row_for(e.ix);
            let Some(r) = layout.row(ri) else {
                continue;
            };
            let l = &layout.lines[r.hard].1.unwrapped_layout;
            let x = layout.x_in_row(&r, e.ix) - r.x0 + r.align_dx;
            let base = (lh - l.ascent - l.descent) / 2. + l.ascent;
            let line_top = bounds.top() + r.y + r.base_dy;
            let line_top_box = matches!(e.anchor, Anchor::LineTop { .. });
            let origin = point(
                text_origin.x + x,
                line_top
                    + match e.anchor {
                        Anchor::Baseline { .. } => base,
                        Anchor::Middle { .. } => base - px(EQ_MIDDLE * self.spec.size),
                        Anchor::LineTop { .. } => px(0.),
                    },
            );
            let [vx, vy, vw, vh] = e.view;
            let view = Bounds::new(
                point(origin.x + px(vx), origin.y + px(vy)),
                size(px(vw), px(vh)),
            );
            if line_top_box {
                layout.buttons.push((e.ix, view));
            } else {
                layout.eqs.push((e.ix, view));
            }
            if self.place_equations {
                let hitbox = window.insert_hitbox(view, HitboxBehavior::Normal);
                placed.push(PlacedEq {
                    origin,
                    view,
                    hitbox,
                    geom: e,
                });
            }
        }
        // A held drag's words glide: the freshly laid text is handed to the
        // per-word table (the preview), or to the glide home after the drag
        // cleared. The element's paint then reads the shared table.
        let glide = self
            .preview_glide
            .clone()
            .or_else(|| self.landing_glide.clone());
        if let Some(g) = glide
            && let Some((_, line)) = p.lines.first()
        {
            let started =
                g.borrow_mut()
                    .prepare(&self.text.text, &line.unwrapped_layout, &layout, lh);
            self.reflow = g.borrow().paint();
            if started {
                window.request_animation_frame();
            }
        }
        self.cache.borrow_mut().insert(cache_block, layout);
        Prepaint { placed, sx }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _state: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        if !self.paint_glyphs {
            return;
        }
        let bounds = self.spec.shifted(bounds);
        #[cfg(debug_assertions)]
        gpui::set_glyph_probe_tag(self.id.0);
        let cache = self.cache.borrow();
        let Some(layout) = cache.get(&self.cache_id.unwrap_or(self.id)) else {
            return;
        };
        let lh = layout.line_height;
        let reflow = self.reflow.as_ref().filter(|r| r.block == self.id);
        // The hard lines this frame paints: a windowed layout walks the mask's rows only.
        let windowed = layout.window.is_some();
        // Per hard line: one that reads right to left sits against the right
        // edge (see `prepaint`).
        let gpui_align = |line: &WrappedLine| match self.align {
            Align::Left if bidi::rtl_line(&line.text) => TextAlign::Right,
            Align::Left => TextAlign::Left,
            Align::Center => TextAlign::Center,
            Align::Right => TextAlign::Right,
        };
        // `[[wiki]]` chips: the paper-3 fill, radius 4, 5 px beyond the glyphs (mockup `.wl`).
        // The fill follows its words: the re-flow's offset when the block moves, the page row's
        // shift when only the row does, so it always sits behind the glyphs it marks.
        if !self.text.is_empty() && !self.spec.mono && self.morph.is_none() {
            for (range, m) in self.text.spans() {
                if !is_wiki(m) {
                    continue;
                }
                let next = self
                    .text
                    .text
                    .get(range.end..)
                    .and_then(|s| s.chars().next());
                let at_text_end = range.end >= self.text.text.len();
                let rects = self.painted_range(layout, reflow, range);
                let end = rects.len().saturating_sub(1);
                for (i, seg) in rects.into_iter().enumerate() {
                    let r = seg.bounds;
                    let inset = ((r.size.height - px(self.spec.size * 1.25)) / 2.).max(px(0.));
                    let right = if i == end {
                        px(wiki_fill_right(next, at_text_end))
                    } else {
                        px(WIKI_PAD)
                    };
                    let r = Bounds::from_corners(
                        point(r.left() - px(WIKI_PAD), r.top() + inset),
                        point(r.right() + right, r.bottom() - inset),
                    );
                    #[cfg(test)]
                    deco_probe::record(self.id, "wiki", seg.range.clone(), r, seg.ink);
                    window.paint_quad(
                        fill(
                            r,
                            crate::delu_theme::color(crate::delu_theme::Token::Paper3)
                                .opacity(seg.ink),
                        )
                        .corner_radii(px(4.)),
                    );
                }
            }
        }
        // Inline code chips behind the text: a grey chip with a 1pt rim,
        // radius 3, 4.5pt beyond the glyphs.
        if !self.text.is_empty() && !self.spec.mono && self.morph.is_none() {
            for (range, m) in self.text.spans() {
                if !m.code {
                    continue;
                }
                for seg in self.painted_range(layout, reflow, range) {
                    let r = seg.bounds;
                    let inset = if crate::settings::feishu() {
                        px(3.)
                    } else {
                        ((r.size.height - px(self.spec.size * 1.32)) / 2.).max(px(0.))
                    };
                    let (pad, radius) = (
                        theme::style().num("code.pad"),
                        theme::style().num("code.radius"),
                    );
                    let r = Bounds::from_corners(
                        point(r.left() - px(pad), r.top() + inset),
                        point(r.right() + px(pad), r.bottom() - inset),
                    );
                    #[cfg(test)]
                    deco_probe::record(self.id, "code", seg.range.clone(), r, seg.ink);
                    window.paint_quad(quad(
                        r,
                        px(radius),
                        if crate::settings::feishu() {
                            theme::style()
                                .color("code.bg")
                                .unwrap_or_else(Theme::bg_overlay)
                        } else {
                            Theme::code_chip()
                        }
                        .opacity(seg.ink),
                        px(1.),
                        if crate::settings::feishu() {
                            theme::style()
                                .color("code.border")
                                .unwrap_or_else(Theme::line_border)
                        } else {
                            Theme::code_chip_border()
                        }
                        .opacity(seg.ink),
                        BorderStyle::Solid,
                    ));
                }
            }
        }
        // Text backgrounds sit below selection; glyphs are painted above both.
        let dx = if self.text.is_empty() {
            px(self.placeholder_dx)
        } else {
            px(0.)
        };
        let sx = prepaint.sx;
        let o = point(bounds.left() + dx - sx, bounds.top());
        if reflow.is_none() && self.morph.is_none() {
            for (hi, first, count, tops_at) in layout.painted_lines() {
                let line = &layout.lines[hi].1;
                let tops = layout.tops.get(hi).map_or(&[][..], |t| t.as_slice());
                // `first` is the row's index in the whole line: GPUI starts its
                // walk at that wrap boundary. Clamping it to the built band's
                // length (tops here) started the walk hundreds of rows early
                // on a windowed long block, breaking out after one bandful.
                let at = tops_at.min(tops.len());
                let count = count.min(tops.len() - at);
                let _ = if windowed {
                    line.paint_background_rows_window(
                        o,
                        lh,
                        first,
                        &tops[at..at + count],
                        gpui_align(line),
                        Some(bounds),
                        window,
                        cx,
                    )
                } else {
                    line.paint_background_rows(
                        o,
                        lh,
                        tops,
                        gpui_align(line),
                        Some(bounds),
                        window,
                        cx,
                    )
                };
            }
        } else {
            // A run's own background moves and fades with its words, like the glyphs: the line
            // painter has no offset hook for backgrounds, so the run's spans paint here instead
            // (the same rects and the same colour `build_runs` gave the run).
            if !self.text.is_empty() && !self.spec.mono {
                for (range, m) in self.text.spans() {
                    let Some(bg) = mark_bg(&self.spec, m) else {
                        continue;
                    };
                    if bg.a <= 0. {
                        continue;
                    }
                    for seg in self.painted_range(layout, reflow, range) {
                        #[cfg(test)]
                        deco_probe::record(self.id, "run", seg.range.clone(), seg.bounds, seg.ink);
                        window.paint_quad(fill(seg.bounds, bg.opacity(seg.ink)));
                    }
                }
            }
        }
        // The author's highlights: pear fill behind the glyphs, below the selection.
        if !self.text.is_empty() && !self.marks.is_empty() {
            crate::delu_reader::marks::paint_highlights(
                &self.marks,
                &self.text.text,
                &|r| self.painted_range(layout, reflow, r),
                lh,
                self.spec.size,
                window,
            );
        }
        // The held run: the selection's own fill, painted by this one layout's
        // glyphs (never a second element), and below them.
        for tint in &self.tint {
            for seg in self.painted_range(layout, reflow, tint.clone()) {
                window.paint_quad(fill(seg.bounds, Theme::selection().opacity(0.38 * seg.ink)));
                #[cfg(test)]
                TINT_PROBE.with(|p| {
                    p.borrow_mut()
                        .push((self.id.0, seg.range.clone(), seg.bounds));
                });
            }
        }
        for (ix, sel) in self
            .selection
            .iter()
            .chain(self.extra_selections.iter())
            .enumerate()
        {
            let line_select = self.line_select && ix == 0;
            if line_select {
                let rects = if self.text.is_empty() {
                    vec![Bounds::new(bounds.origin, size(bounds.size.width, lh))]
                } else {
                    layout
                        .rows
                        .iter()
                        .filter(|r| {
                            r.range.start <= sel.end
                                && (r.range.end > sel.start || r.range.start >= sel.start)
                        })
                        .map(|r| {
                            Bounds::new(
                                point(bounds.left(), bounds.top() + r.y),
                                size(bounds.size.width, r.h),
                            )
                        })
                        .collect()
                };
                for r in rects {
                    window.paint_quad(fill(r, Theme::selection()));
                }
            } else if self.text.is_empty() {
                window.paint_quad(fill(
                    Bounds::new(bounds.origin, size(px(5.), lh)),
                    Theme::selection(),
                ));
            } else {
                // Equations show their own selected background instead
                // (`.equation-leaf ::selection` is transparent).
                let mut parts = vec![];
                let mut a = sel.start;
                let mut objs: Vec<usize> = layout
                    .eqs
                    .iter()
                    .chain(&layout.buttons)
                    .map(|(ix, _)| *ix)
                    .collect();
                objs.sort();
                for ix in objs.iter().filter(|ix| sel.start <= **ix && **ix < sel.end) {
                    if a < *ix {
                        parts.push(a..*ix);
                    }
                    a = ix + 3;
                }
                if a < sel.end || parts.is_empty() && a == sel.start {
                    parts.push(a..sel.end);
                }
                for part in parts {
                    for seg in self.painted_range(layout, reflow, part) {
                        // The selection follows its words but keeps its fill: a fading word must
                        // not take the selection or the caret out of sight with it.
                        #[cfg(test)]
                        deco_probe::record(
                            self.id,
                            "selection",
                            seg.range.clone(),
                            seg.bounds,
                            seg.ink,
                        );
                        window.paint_quad(fill(seg.bounds, Theme::selection()));
                    }
                }
            }
        }
        // Vim's block caret, under the glyphs so the character stays readable.
        if self.show_caret
            && self.block_caret
            && let Some(c) = self.caret
        {
            let p = if self.text.is_empty() {
                bounds.origin
            } else {
                self.painted_point(layout, reflow, c)
            };
            let next = crate::editor::core::next_grapheme(&self.text.text, c);
            let w = (c < self.text.len() && !self.text.text[c..].starts_with('\n'))
                .then(|| layout.rects_for(c..next).first().map(|r| r.size.width))
                .flatten()
                .filter(|w| *w > px(0.))
                .unwrap_or(px(self.spec.size * 0.55));
            let font_h = px(self.spec.size * 1.18);
            self.caret_quad(
                Bounds::new(point(p.x, p.y + (lh - font_h) / 2.), size(w, font_h)),
                true,
                window,
            );
        }
        for eq in prepaint
            .placed
            .iter()
            .filter(|e| !matches!(e.geom.anchor, Anchor::LineTop { .. }))
        {
            let ix = eq.geom.ix;
            let selected = self
                .selection
                .as_ref()
                .is_some_and(|s| s.start <= ix && ix + 3 <= s.end);
            let pressed = EQ_PRESSED.get() == Some((self.id, ix));
            let hovered = eq.hitbox.is_hovered(window);
            let ph = eq.geom.placeholder;
            let bg = if selected {
                Some(Theme::block_selected())
            } else if pressed {
                Some(if ph {
                    theme::c(craft::N400)
                } else {
                    Theme::fill_pressed()
                })
            } else if hovered {
                Some(if ph {
                    theme::c(craft::N350)
                } else {
                    Theme::fill_hover_strong()
                })
            } else if ph {
                Some(theme::c(craft::N100))
            } else {
                None
            };
            if let Some(bg) = bg {
                window.paint_quad(fill(eq.view, bg).corner_radii(px(4.)));
            }
        }
        // History scrub (slice 2): the older side paints first (under the
        // new), its cut words at their old places fading out; the loop below
        // paints this element's own lines through the blend. A block that
        // only closes paints its own lines through the older units instead.
        let morph_frame = self
            .morph
            .as_ref()
            .zip(layout.morph.as_ref())
            .map(|(m, mp)| super::version_morph::frame(&mp.block, m.t));
        if let (Some(f), Some(mp)) = (&morph_frame, &layout.morph) {
            use super::version_morph::How;
            if matches!(f.how, How::Words | How::Crossfade) {
                let t = self.morph.as_ref().map_or(1., |m| m.t.clamp(0., 1.));
                let rest = if f.how == How::Crossfade { 1. - t } else { 0. };
                for pl in &mp.old_lines {
                    let base = pl.base;
                    let units = &f.old;
                    let by = |byte: usize| {
                        let abs = base + byte;
                        let i = units.partition_point(|u| u.range.end <= abs);
                        units
                            .get(i)
                            .filter(|u| u.range.contains(&abs))
                            .map_or(Point::default(), |u| u.by)
                    };
                    let fade = |byte: usize| {
                        let abs = base + byte;
                        let i = units.partition_point(|u| u.range.end <= abs);
                        units
                            .get(i)
                            .filter(|u| u.range.contains(&abs))
                            .map_or(rest, |u| u.opacity)
                    };
                    let _ = pl.line.paint_rows_with_offsets_and_fade(
                        o,
                        lh,
                        &pl.tops,
                        gpui_align(&pl.line),
                        Some(bounds),
                        &by,
                        &fade,
                        window,
                        cx,
                    );
                }
            }
        }
        for (hi, first, count, tops_at) in layout.painted_lines() {
            let (start, line) = &layout.lines[hi];
            let tops = layout.tops.get(hi).map_or(&[][..], |t| t.as_slice());
            // `first` is the row's index in the whole line (see the background
            // loop above): never clamp it to the built band's length.
            let at = tops_at.min(tops.len());
            let count = count.min(tops.len() - at);
            let rows = &tops[at..at + count];
            if let Some(travel) = &self.travel {
                // Title travels: the travelling prefix is hidden here (the overlay
                // paints it) and the rest fades in over the last 40 %.
                let base = *start;
                let hide = travel.bytes;
                let late = travel.late;
                let by = |_: usize| Point::default();
                let opacity = |byte: usize| if base + byte < hide { 0. } else { late };
                let _ = if windowed {
                    line.paint_rows_with_offsets_and_fade_window(
                        o,
                        lh,
                        first,
                        rows,
                        gpui_align(line),
                        Some(bounds),
                        &by,
                        &opacity,
                        window,
                        cx,
                    )
                } else {
                    line.paint_rows_with_offsets_and_fade(
                        o,
                        lh,
                        tops,
                        gpui_align(line),
                        Some(bounds),
                        &by,
                        &opacity,
                        window,
                        cx,
                    )
                };
            } else if let Some(f) = &morph_frame {
                // History scrub: this side's units at their offsets and
                // opacities; a crossfade rides on `rest`, a closing block
                // paints through the older units.
                use super::version_morph::How;
                let t = self.morph.as_ref().map_or(1., |m| m.t.clamp(0., 1.));
                let (units, rest): (&[super::version_morph::FrameUnit], f32) = match f.how {
                    How::Closes => (&f.old, 0.),
                    How::Crossfade => (&f.new, t),
                    _ => (&f.new, 1.),
                };
                let base = *start;
                let by = |byte: usize| {
                    let abs = base + byte;
                    let i = units.partition_point(|u| u.range.end <= abs);
                    units
                        .get(i)
                        .filter(|u| u.range.contains(&abs))
                        .map_or(Point::default(), |u| u.by)
                };
                let opacity = |byte: usize| {
                    let abs = base + byte;
                    let i = units.partition_point(|u| u.range.end <= abs);
                    units
                        .get(i)
                        .filter(|u| u.range.contains(&abs))
                        .map_or(rest, |u| u.opacity)
                };
                let _ = if windowed {
                    line.paint_rows_with_offsets_and_fade_window(
                        o,
                        lh,
                        first,
                        rows,
                        gpui_align(line),
                        Some(bounds),
                        &by,
                        &opacity,
                        window,
                        cx,
                    )
                } else {
                    line.paint_rows_with_offsets_and_fade(
                        o,
                        lh,
                        tops,
                        gpui_align(line),
                        Some(bounds),
                        &by,
                        &opacity,
                        window,
                        cx,
                    )
                };
            } else if let Some(reflow) = reflow {
                let units = reflow.units.borrow();
                let glyphs = reflow.glyphs.borrow();
                let base = *start;
                let by = |byte: usize| {
                    let abs = base + byte;
                    if !glyphs.is_empty() {
                        let i = glyphs.partition_point(|g| g.range.end <= abs);
                        if let Some(g) = glyphs.get(i).filter(|g| g.range.contains(&abs)) {
                            return g.by;
                        }
                    }
                    let i = units.partition_point(|u| u.range.end <= abs);
                    units
                        .get(i)
                        .filter(|u| u.range.contains(&abs))
                        .map_or(Point::default(), |u| u.by)
                };
                let opacity = |byte: usize| {
                    let abs = base + byte;
                    if !glyphs.is_empty() {
                        let i = glyphs.partition_point(|g| g.range.end <= abs);
                        if let Some(g) = glyphs.get(i).filter(|g| g.range.contains(&abs)) {
                            return g.opacity;
                        }
                    }
                    let i = units.partition_point(|u| u.range.end <= abs);
                    units
                        .get(i)
                        .filter(|u| u.range.contains(&abs))
                        .map_or(1., |u| u.opacity)
                };
                let _ = if windowed {
                    line.paint_rows_with_offsets_and_fade_window(
                        o,
                        lh,
                        first,
                        rows,
                        gpui_align(line),
                        Some(bounds),
                        &by,
                        &opacity,
                        window,
                        cx,
                    )
                } else {
                    line.paint_rows_with_offsets_and_fade(
                        o,
                        lh,
                        tops,
                        gpui_align(line),
                        Some(bounds),
                        &by,
                        &opacity,
                        window,
                        cx,
                    )
                };
            } else {
                let _ = if windowed {
                    line.paint_rows_window(
                        o,
                        lh,
                        first,
                        rows,
                        gpui_align(line),
                        Some(bounds),
                        window,
                        cx,
                    )
                } else {
                    line.paint_rows(o, lh, tops, gpui_align(line), Some(bounds), window, cx)
                };
            }
        }
        for eq in prepaint.placed.iter() {
            let o = eq.origin;
            match &eq.geom.body {
                EqBody::Math { math, at, tag_at } => {
                    #[cfg(test)]
                    record_formula(
                        self.id,
                        &eq.geom,
                        layout,
                        point(o.x + px(at[0]), o.y + px(at[1])),
                        math.ascent,
                        self.spec.size,
                    );
                    math.paint(point(o.x + px(at[0]), o.y + px(at[1])), window, cx);
                    if let (Some(tag), Some(t)) = (&math.tag, tag_at) {
                        tag.paint(point(o.x + px(t[0]), o.y + px(t[1])), window, cx);
                    }
                }
                EqBody::Button { .. } => self.paint_button(eq, window, cx),
                EqBody::File { .. } => self.paint_file(eq, window, cx),
                EqBody::Doc { .. } => self.paint_doc(eq, window, cx),
                EqBody::Reminder { .. } => self.paint_reminder(eq, window, cx),
                EqBody::Note { .. } => self.paint_note(eq, window, cx),
                EqBody::Text { line, at, icon } => {
                    let top = o.y + px(at[1]) - line.ascent;
                    let _ = line.paint(
                        point(o.x + px(at[0]), top),
                        line.ascent + line.descent,
                        TextAlign::Left,
                        None,
                        window,
                        cx,
                    );
                    if let Some(i) = icon {
                        let b = Bounds::new(
                            point(o.x + px(i[0]), o.y + px(i[1])),
                            size(px(14.), px(14.)),
                        );
                        let _ = window.paint_svg(
                            b,
                            "editor-icons/equation-error.svg".into(),
                            None,
                            TransformationMatrix::unit(),
                            theme::c(0xff9200),
                            cx,
                        );
                    }
                }
            }
        }
        self.listen_equations(&prepaint.placed, window);
        if !self.text.is_empty() {
            self.paint_strikes(layout, reflow, window);
        }
        // Find marks sit over the text box of each hit.
        let box_h = (px(self.spec.size * 1.4)).min(lh);
        for (range, current) in self.found.iter() {
            // Find hits in marker yellow; the current one in orange.
            let color = if *current {
                theme::ca(0xff9200, 0.45)
            } else {
                theme::ca(0xfff100, 0.35)
            };
            for seg in self.painted_range(layout, reflow, range.clone()) {
                let r = seg.bounds;
                let top = r.top() + (lh - box_h) / 2.;
                let r = Bounds::new(point(r.left(), top), size(r.size.width, box_h));
                #[cfg(test)]
                deco_probe::record(self.id, "find", seg.range.clone(), r, seg.ink);
                window.paint_quad(fill(r, color.opacity(seg.ink)));
            }
        }
        // Delu's underlines, only where the quote still sits in the text.
        for m in self.marks.iter() {
            if self.text.text.get(m.range.clone()) != Some(m.quote.as_str()) {
                continue;
            }
            let active = self.mark_active.as_deref() == Some(m.ann.as_str());
            // a new underline is drawn along its words once (a fade with reduced motion); old ones cost nothing
            let (fade, drawn) = crate::delu_reader::marks::arrival(
                crate::delu_reader::clock::now_ms() as i64,
                m.at,
                crate::design::motion::level(),
            );
            if fade < 1. || drawn < 1. {
                window.request_animation_frame();
            }
            let segs = self.painted_range(layout, reflow, m.range.clone());
            let mut all = vec![];
            let same = match segs.first() {
                Some(first) => segs.iter().all(|s| (s.ink - first.ink).abs() < 1e-4),
                None => true,
            };
            if same {
                // One mark draws along its words once, left to right, as before.
                for seg in &segs {
                    #[cfg(test)]
                    deco_probe::record(self.id, "mark", seg.range.clone(), seg.bounds, seg.ink);
                    all.push(seg.bounds);
                }
                crate::delu_reader::marks::paint_mark_drawn(
                    &all,
                    m.kind,
                    m.uncertain,
                    active,
                    fade * segs.first().map_or(1., |s| s.ink),
                    drawn,
                    lh,
                    self.spec.size,
                    window,
                );
            } else {
                // Its words fade apart: each piece is drawn with its own ink.
                for seg in &segs {
                    let rects = [seg.bounds];
                    #[cfg(test)]
                    deco_probe::record(self.id, "mark", seg.range.clone(), seg.bounds, seg.ink);
                    crate::delu_reader::marks::paint_mark_drawn(
                        &rects,
                        m.kind,
                        m.uncertain,
                        active,
                        fade * seg.ink,
                        drawn,
                        lh,
                        self.spec.size,
                        window,
                    );
                    all.push(seg.bounds);
                }
            }
            // highlights are plain text for the pointer: only notes take clicks
            if let Some(first) = &self.first_line_sink
                && let Some(r) = all.iter().min_by(|a, b| {
                    a.top()
                        .partial_cmp(&b.top())
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
            {
                first.borrow_mut().insert(
                    m.ann.clone(),
                    (
                        f32::from(r.top() - self.card_block_top.unwrap_or(bounds.top())),
                        f32::from(r.size.height),
                    ),
                );
            }
            if m.kind != delu_annot::Kind::Highlight
                && let Some(sink) = &self.mark_sink
            {
                sink.borrow_mut()
                    .entry(m.ann.clone())
                    .or_default()
                    .extend(all)
            }
        }
        if self.show_caret
            && !self.block_caret
            && let Some(c) = self.caret
        {
            let p = if self.text.is_empty() {
                let dx = match self.align {
                    Align::Left => px(0.),
                    Align::Center => bounds.size.width / 2.,
                    Align::Right => bounds.size.width - px(2.),
                };
                point(bounds.left() + dx, bounds.top())
            } else if self.caret_row_end {
                layout.position_at_row_end(c) + point(px(0.), self.spec.drag_shift)
            } else {
                self.painted_point(layout, reflow, c)
            };
            // The caret: the accent, 2pt wide, the font's ascent + descent tall.
            let font_h = px(self.spec.size * 1.18);
            let top = p.y + (lh - font_h) / 2.;
            self.caret_quad(
                Bounds::new(point(p.x, top), size(px(2.), font_h)),
                false,
                window,
            );
        }
        if self.show_caret && !self.block_caret {
            let font_h = px(self.spec.size * 1.18);
            for &c in &self.extra_carets {
                let p = if self.text.is_empty() {
                    bounds.origin
                } else {
                    layout.position_for(c)
                };
                let top = p.y + (lh - font_h) / 2.;
                self.caret_quad(
                    Bounds::new(point(p.x, top), size(px(2.), font_h)),
                    false,
                    window,
                );
            }
        }
        #[cfg(debug_assertions)]
        gpui::set_glyph_probe_tag(0);
    }
}

impl RichTextElement {
    /// One caret quad: recorded for the blink overlay when this element
    /// feeds it (the note's primary elements), painted here otherwise.
    fn caret_quad(&self, bounds: Bounds<Pixels>, block: bool, window: &mut Window) {
        // Paper mode's still caret is 1 px wider, easier to find without the blink.
        let bounds = if crate::design::paper::still() {
            Bounds::new(
                bounds.origin,
                size(bounds.size.width + px(1.), bounds.size.height),
            )
        } else {
            bounds
        };
        if let Some(sink) = &self.caret_sink {
            // Inside the mask the text is drawn under (the page's viewport, a table cell): a caret
            // scrolled out of it leaves no mark over the bar above.
            let bounds = bounds.intersect(&window.content_mask().bounds);
            if bounds.size.width > px(0.) && bounds.size.height > px(0.) {
                sink.borrow_mut().rects.push(CaretRect { bounds, block });
            }
            return;
        }
        let mut color = Theme::caret();
        if block {
            color.a = 0.35;
        }
        window.paint_quad(fill(bounds, color).corner_radii(px(1.)));
    }
}
impl RichTextElement {
    fn paint_button(&self, eq: &PlacedEq, window: &mut Window, cx: &mut App) {
        let EqBody::Button {
            line,
            font,
            color,
            disabled,
            editing,
            bh,
            wrap_h,
            pad,
        } = &eq.geom.body
        else {
            return;
        };
        let ix = eq.geom.ix;
        let v = eq.view;
        if self
            .selection
            .as_ref()
            .is_some_and(|s| s.start <= ix && ix + 3 <= s.end)
        {
            // `.docx-button-component__wrapper--selected`, behind the button.
            window.paint_quad(fill(
                Bounds::new(v.origin, size(v.size.width, px(*wrap_h))),
                Theme::selection(),
            ));
        }
        let pal = crate::editor::button::palette(color);
        let pressed = EQ_PRESSED.get() == Some((self.id, ix));
        let hovered = eq.hitbox.is_hovered(window);
        let (bg, tc) = if *disabled {
            (
                if color.starts_with("deep") {
                    pal.disabled_bg
                } else {
                    pal.bg
                },
                Theme::text_disabled(),
            )
        } else if pressed {
            (pal.active_bg, pal.active_text)
        } else if hovered {
            (pal.hover_bg, pal.hover_text)
        } else {
            (pal.bg, pal.text)
        };
        let lifted = !*disabled && (pressed || hovered || *editing);
        let shadows = if lifted {
            crate::editor::button::shadow_s4()
        } else {
            crate::editor::button::shadow_s1()
        };
        // Content stays crisp: buttons in the text round at 5.
        let radius = px(5.);
        window.paint_drop_shadows(v, Corners::all(radius), &shadows);
        window.paint_quad(fill(v, bg).corner_radii(radius));
        // A done to-do: `.todo-line-through .docx-button-component` draws
        // a 1.6px `--icon-n2` line at 55% behind the label; `opacity: .7`.
        let dim = if self.spec.strike_all { 0.7 } else { 1. };
        if self.spec.strike_all {
            let y = v.top() + (v.size.height - px(1.6)) * 0.55;
            window.paint_quad(fill(
                Bounds::new(point(v.left(), y), size(v.size.width, px(1.6))),
                theme::c(craft::N600),
            ));
        }
        let run = TextRun {
            len: line.text.len(),
            font: font.clone(),
            color: tc.opacity(dim),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let line = window
            .text_system()
            .shape_line(line.text.clone(), line.font_size, &[run], None);
        let clip = Bounds::new(
            point(v.left() + px(*pad), v.top()),
            size((v.size.width - px(pad * 2.)).max(px(0.)), v.size.height),
        );
        window.with_content_mask(Some(ContentMask { bounds: clip }), |window| {
            let _ = line.paint(
                point(v.left() + px(*pad), v.top()),
                px(*bh),
                TextAlign::Left,
                None,
                window,
                cx,
            );
        });
    }

    fn paint_file(&self, eq: &PlacedEq, window: &mut Window, cx: &mut App) {
        let EqBody::File {
            line,
            font,
            kind,
            icon,
            text_x,
        } = &eq.geom.body
        else {
            return;
        };
        let ix = eq.geom.ix;
        let v = eq.view;
        if self
            .selection
            .as_ref()
            .is_some_and(|s| s.start <= ix && ix + 3 <= s.end)
        {
            window.paint_quad(fill(v, Theme::selection()));
        }
        let o = eq.origin;
        let ib = Bounds::new(
            point(o.x + px(icon[0]), o.y + px(icon[1])),
            size(px(icon[2]), px(icon[2])),
        );
        crate::editor::file::paint_type_icon(*kind, ib, window, cx);
        let color = if eq.hitbox.is_hovered(window) {
            Theme::link_hover()
        } else {
            Theme::link()
        };
        let run = TextRun {
            len: line.text.len(),
            font: font.clone(),
            color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let line = window
            .text_system()
            .shape_line(line.text.clone(), line.font_size, &[run], None);
        let clip = Bounds::new(
            point(o.x + px(*text_x), v.top()),
            size((v.size.width - px(text_x + 2.)).max(px(0.)), v.size.height),
        );
        window.with_content_mask(Some(ContentMask { bounds: clip }), |window| {
            let _ = line.paint(
                point(o.x + px(*text_x), v.top()),
                v.size.height,
                TextAlign::Left,
                None,
                window,
                cx,
            );
        });
    }

    fn paint_doc(&self, eq: &PlacedEq, window: &mut Window, cx: &mut App) {
        let EqBody::Doc {
            line,
            font,
            emoji,
            deleted,
            icon,
            text_x,
        } = &eq.geom.body
        else {
            return;
        };
        let ix = eq.geom.ix;
        let v = eq.view;
        let hovered = !deleted && eq.hitbox.is_hovered(window);
        if self
            .selection
            .as_ref()
            .is_some_and(|s| s.start <= ix && ix + 3 <= s.end)
        {
            window.paint_quad(fill(v, Theme::selection()));
        } else if hovered {
            let a = if EQ_PRESSED.get() == Some((self.id, ix)) {
                0.2
            } else {
                0.1
            };
            window.paint_quad(fill(v, Theme::primary_500().opacity(a)).corner_radii(px(4.)));
        }
        let o = eq.origin;
        let ib = Bounds::new(
            point(o.x + px(icon[0]), o.y + px(icon[1])),
            size(px(icon[2]), px(icon[2])),
        );
        match emoji {
            Some(e) => {
                let _ = e.paint(
                    point(ib.origin.x, v.top()),
                    v.size.height,
                    TextAlign::Left,
                    None,
                    window,
                    cx,
                );
            }
            None => {
                let c = if *deleted {
                    Theme::text_disabled()
                } else {
                    Theme::primary_500()
                };
                let _ = window.paint_svg(
                    ib,
                    "editor-icons/doc-blue.svg".into(),
                    None,
                    TransformationMatrix::unit(),
                    c,
                    cx,
                );
                let _ = window.paint_svg(
                    ib,
                    "editor-icons/doc-blue-lines.svg".into(),
                    None,
                    TransformationMatrix::unit(),
                    Theme::bg_body(),
                    cx,
                );
            }
        }
        let color = if *deleted {
            Theme::text_disabled()
        } else if hovered {
            Theme::link_hover()
        } else {
            Theme::link()
        };
        let run = TextRun {
            len: line.text.len(),
            font: font.clone(),
            color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let line = window
            .text_system()
            .shape_line(line.text.clone(), line.font_size, &[run], None);
        let clip = Bounds::new(
            point(o.x + px(*text_x), v.top()),
            size((v.size.width - px(text_x + 2.)).max(px(0.)), v.size.height),
        );
        window.with_content_mask(Some(ContentMask { bounds: clip }), |window| {
            let _ = line.paint(
                point(o.x + px(*text_x), v.top()),
                v.size.height,
                TextAlign::Left,
                None,
                window,
                cx,
            );
        });
    }

    fn paint_note(&self, eq: &PlacedEq, window: &mut Window, cx: &mut App) {
        let EqBody::Note { line, font, at } = &eq.geom.body else {
            return;
        };
        let ix = eq.geom.ix;
        if self
            .selection
            .as_ref()
            .is_some_and(|s| s.start <= ix && ix + 3 <= s.end)
        {
            window.paint_quad(fill(eq.view, Theme::selection()));
        }
        let color = if eq.hitbox.is_hovered(window) {
            Theme::link_hover()
        } else {
            Theme::link()
        };
        let run = TextRun {
            len: line.text.len(),
            font: font.clone(),
            color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let line = window
            .text_system()
            .shape_line(line.text.clone(), line.font_size, &[run], None);
        let o = eq.origin;
        let _ = line.paint(
            point(o.x + px(at[0]), o.y + px(at[1])),
            px(at[2]),
            TextAlign::Left,
            None,
            window,
            cx,
        );
    }

    fn paint_reminder(&self, eq: &PlacedEq, window: &mut Window, cx: &mut App) {
        let EqBody::Reminder {
            line,
            icon,
            icon_color,
            filled,
            text_x,
        } = &eq.geom.body
        else {
            return;
        };
        let ix = eq.geom.ix;
        let v = eq.view;
        if self
            .selection
            .as_ref()
            .is_some_and(|s| s.start <= ix && ix + 3 <= s.end)
        {
            window.paint_quad(fill(v, Theme::selection()));
        }
        let o = eq.origin;
        let ib = Bounds::new(
            point(o.x + px(icon[0]), o.y + px(icon[1])),
            size(px(icon[2]), px(icon[2])),
        );
        let path = if *filled {
            "editor-icons/reminder-filled.svg"
        } else {
            "editor-icons/reminder.svg"
        };
        let _ = window.paint_svg(
            ib,
            path.into(),
            None,
            TransformationMatrix::unit(),
            *icon_color,
            cx,
        );
        let lh = px(self.spec.line_height);
        let _ = line.paint(
            point(o.x + px(*text_x), o.y),
            lh,
            TextAlign::Left,
            None,
            window,
            cx,
        );
    }

    /// Pointer cursor, hover and `:active` repaints for equation views.
    fn listen_equations(&self, placed: &[PlacedEq], window: &mut Window) {
        if placed.is_empty() {
            return;
        }
        let id = self.id;
        let hits: Vec<(Hitbox, usize, bool)> = placed
            .iter()
            .map(|e| (e.hitbox.clone(), e.geom.ix, e.hitbox.is_hovered(window)))
            .collect();
        // Only the links among them (an @文档, a footnote) point; the rest keep the arrow over the text's I-beam (#538).
        for e in placed {
            let link = matches!(e.geom.body, EqBody::Doc { .. } | EqBody::Note { .. });
            window.set_cursor_style(
                if link {
                    CursorStyle::PointingHand
                } else {
                    CursorStyle::Arrow
                },
                &e.hitbox,
            );
        }
        let hs = hits.clone();
        window.on_mouse_event(move |_: &MouseMoveEvent, phase, window, _| {
            if phase == DispatchPhase::Bubble
                && hs.iter().any(|(h, _, was)| h.is_hovered(window) != *was)
            {
                window.refresh();
            }
        });
        let hs = hits.clone();
        window.on_mouse_event(move |ev: &MouseDownEvent, phase, window, _| {
            if phase == DispatchPhase::Capture
                && ev.button == MouseButton::Left
                && let Some((_, ix, _)) = hs.iter().find(|(h, _, _)| h.is_hovered(window))
            {
                EQ_PRESSED.set(Some((id, *ix)));
                window.refresh();
            }
        });
        window.on_mouse_event(move |_: &MouseUpEvent, phase, window, _| {
            if phase == DispatchPhase::Capture && EQ_PRESSED.get().is_some_and(|(b, _)| b == id) {
                EQ_PRESSED.set(None);
                window.refresh();
            }
        });
    }

    /// GPUI's own strikethrough sits at ~45% of the ascent, right on the
    /// middle stroke of most CJK glyphs, and drops glyphs after a font
    /// fallback switch. Draw it like the browser does instead: through the
    /// middle of the glyph box (done to-dos: 1.6px at 56%, per `.todo-line-through`).
    fn paint_strikes(
        &self,
        layout: &TextLayout,
        reflow: Option<&Rc<ReflowPaint>>,
        window: &mut Window,
    ) {
        let font_h = self.spec.size * 1.3;
        let (thickness, at) = if self.spec.strike_all {
            (1.6, 0.56)
        } else {
            (1., 0.5)
        };
        for (range, m) in self.text.spans() {
            if !(m.strike || self.spec.strike_all) || m.inline.is_some() {
                continue;
            }
            let color = span_color(&self.spec, m);
            for seg in self.painted_range(layout, reflow, range) {
                let r = seg.bounds;
                let top =
                    r.top() + (r.size.height - px(font_h)) / 2. + px(font_h * at - thickness / 2.);
                let r = Bounds::new(point(r.left(), top), size(r.size.width, px(thickness)));
                #[cfg(test)]
                deco_probe::record(self.id, "strike", seg.range.clone(), r, seg.ink);
                window.paint_quad(fill(r, color.opacity(seg.ink)));
            }
        }
    }
}

/// GPUI has no letter-spacing: shift the glyphs of an unwrapped line the way
/// CSS does (the spacing goes after every character), widen each equation's
/// stand-in glyph to the equation's advance, and redo the wrapping on the
/// adjusted positions.
fn adjust_line(
    line: &mut WrappedLine,
    ls: Pixels,
    eqs: &[&EqGeom],
    pads: &[Range<usize>],
    start: usize,
    wrap_width: Option<Pixels>,
) {
    let text = line.text.clone();
    let src = line.unwrapped_layout.clone();
    let x_at = |ix: usize| {
        src.runs
            .iter()
            .flat_map(|r| r.glyphs.iter())
            .find(|g| g.index >= ix)
            .map_or(src.width, |g| g.position.x)
    };
    // Extra width added after each byte offset.
    let mut shift = vec![px(0.); text.len() + 1];
    let mut n = 0;
    let mut acc = px(0.);
    for (i, ch) in text.char_indices() {
        // inline padding of a chip: 5 px before its first character and after its last
        if pads.iter().any(|r| r.start == i) {
            acc += px(WIKI_PAD);
        }
        shift[i] = acc;
        n += 1;
        acc += ls;
        if pads.iter().any(|r| r.end == i + ch.len_utf8()) {
            let next = text[i + ch.len_utf8()..].chars().next();
            acc += px(wiki_right_pad(next));
        }
        if let Some(e) = eqs.iter().find(|e| e.ix - start == i) {
            acc += px(e.adv) - (x_at(i + ch.len_utf8()) - x_at(i));
        }
    }
    shift[text.len()] = acc;
    let _ = n;
    let runs = src
        .runs
        .iter()
        .map(|r| ShapedRun {
            font_id: r.font_id,
            glyphs: r
                .glyphs
                .iter()
                .map(|g| {
                    let mut g = g.clone();
                    g.position.x += shift[g.index.min(text.len())];
                    g
                })
                .collect(),
        })
        .collect();
    let layout = LineLayout {
        font_size: src.font_size,
        width: src.width + acc,
        ascent: src.ascent,
        descent: src.descent,
        runs,
        len: src.len,
    };
    let marks: Vec<(usize, bool)> = eqs.iter().map(|e| (e.ix - start, e.display)).collect();
    let wraps = wrap_width
        .map(|w| wrap_spaced(&text, &layout, w, &marks, pads))
        .unwrap_or_default();
    let wrapped: &mut std::sync::Arc<WrappedLineLayout> = line;
    *wrapped = std::sync::Arc::new(WrappedLineLayout {
        unwrapped_layout: std::sync::Arc::new(layout),
        wrap_boundaries: wraps.into(),
        wrap_width,
    });
}

/// Cuts a line into `rows` (`break_rows`).
fn break_line(line: &mut WrappedLine, rows: &[Range<usize>]) {
    let (layout, wraps) = break_rows(&line.unwrapped_layout, rows);
    let wrapped: &mut std::sync::Arc<WrappedLineLayout> = line;
    *wrapped = std::sync::Arc::new(WrappedLineLayout {
        unwrapped_layout: std::sync::Arc::new(layout),
        wrap_boundaries: wraps.into(),
        wrap_width: None,
    });
}

/// A line cut into `rows`: wrap boundaries where each starts, and what lies
/// between two rows moved to the end of the first with no width (as the
/// board drops it), so rows align as the board draws them.
fn break_rows(src: &LineLayout, rows: &[Range<usize>]) -> (LineLayout, Vec<WrapBoundary>) {
    let x_at = |ix: usize| {
        src.runs
            .iter()
            .flat_map(|r| r.glyphs.iter())
            .find(|g| g.index >= ix)
            .map_or(src.width, |g| g.position.x)
    };
    // (gap, width dropped before it)
    let mut gaps = vec![];
    let mut dropped = px(0.);
    for w in rows.windows(2) {
        let gap = w[0].end..w[1].start;
        gaps.push((gap.clone(), dropped));
        dropped += x_at(gap.end) - x_at(gap.start);
    }
    let moved = |ix: usize, x: Pixels| match gaps.iter().rev().find(|(g, _)| g.start <= ix) {
        Some((g, d)) if ix < g.end => x_at(g.start) - *d,
        Some((g, d)) => x - *d - (x_at(g.end) - x_at(g.start)),
        None => x,
    };
    let runs: Vec<ShapedRun> = src
        .runs
        .iter()
        .map(|r| ShapedRun {
            font_id: r.font_id,
            glyphs: r
                .glyphs
                .iter()
                .map(|g| {
                    let mut g = g.clone();
                    g.position.x = moved(g.index, g.position.x);
                    g
                })
                .collect(),
        })
        .collect();
    let mut wraps = vec![];
    for r in rows.iter().skip(1) {
        let at = runs
            .iter()
            .enumerate()
            .flat_map(|(ri, run)| {
                run.glyphs
                    .iter()
                    .enumerate()
                    .map(move |(gi, g)| (ri, gi, g.index))
            })
            .find(|g| g.2 >= r.start);
        if let Some((run_ix, glyph_ix, _)) = at {
            wraps.push(WrapBoundary { run_ix, glyph_ix });
        }
    }
    (
        LineLayout {
            font_size: src.font_size,
            width: src.width - dropped,
            ascent: src.ascent,
            descent: src.descent,
            runs,
            len: src.len,
        },
        wraps,
    )
}

fn is_cjk(ch: char) -> bool {
    (('\u{2E80}'..='\u{9FFF}').contains(&ch) || ('\u{F900}'..='\u{FFEF}').contains(&ch))
        && !is_hangul(ch)
}

/// Korean puts spaces between words, so Hangul wraps by word (어절) like Latin.
fn is_hangul(ch: char) -> bool {
    matches!(ch, '\u{1100}'..='\u{11FF}' | '\u{3130}'..='\u{318F}' | '\u{A960}'..='\u{A97F}' | '\u{AC00}'..='\u{D7FF}' | '\u{FFA0}'..='\u{FFDC}')
}

/// A line may break before `ch`: after a space, or next to CJK ideographs
/// and kana, keeping closing punctuation with what precedes it.
fn can_break(prev: char, ch: char) -> bool {
    if ch.is_whitespace() {
        false
    } else if prev.is_whitespace() {
        true
    } else {
        (is_cjk(ch) || is_cjk(prev)) && !no_break_before(ch) && !no_break_after(prev)
    }
}

fn no_break_before(ch: char) -> bool {
    "，。、；：！？）」』】》〉’”…·,.;:!?)]}%".contains(ch)
}

fn no_break_after(ch: char) -> bool {
    "（「『【《〈‘“([{".contains(ch)
}

/// Greedy line breaking close to the browser's: after spaces and around CJK
/// characters, keeping closing punctuation with what precedes it. Equations
/// (`eqs`: offset, display) can break on both sides; display ones always do.
/// Wiki chips (`chips`: byte ranges) are one inline box: no break inside one, and a forced wrap
/// moves back to the chip's first byte instead of splitting its words.
pub(crate) fn wrap_spaced(
    text: &str,
    layout: &LineLayout,
    width: Pixels,
    eqs: &[(usize, bool)],
    chips: &[Range<usize>],
) -> Vec<WrapBoundary> {
    let glyphs: Vec<(usize, usize, usize, Pixels)> = layout
        .runs
        .iter()
        .enumerate()
        .flat_map(|(ri, r)| {
            r.glyphs
                .iter()
                .enumerate()
                .map(move |(gi, g)| (ri, gi, g.index, g.position.x))
        })
        .collect();
    let mut out = vec![];
    let mut row_start = 0;
    let mut last_break: Option<usize> = None;
    for k in 0..glyphs.len() {
        let ix = glyphs[k].2;
        let in_chip = |at: usize| chips.iter().any(|c| c.start < at && at < c.end);
        let ch = text[ix..].chars().next().unwrap_or(' ');
        if k > row_start && glyphs[k - 1].2 != ix {
            let prev = text[..ix].chars().next_back().unwrap_or(' ');
            let prev_ix = glyphs[k - 1].2;
            let eq_here = eqs.iter().find(|e| e.0 == ix);
            let eq_prev = eqs.iter().find(|e| e.0 == prev_ix);
            if eq_here.is_some_and(|e| e.1) || eq_prev.is_some_and(|e| e.1) {
                out.push(WrapBoundary {
                    run_ix: glyphs[k].0,
                    glyph_ix: glyphs[k].1,
                });
                row_start = k;
                last_break = None;
                continue;
            }
            let breakable = if eq_here.is_some() || eq_prev.is_some() {
                !ch.is_whitespace() && !no_break_before(ch) && !in_chip(ix)
            } else {
                can_break(prev, ch) && !in_chip(ix)
            };
            if breakable {
                last_break = Some(k);
            }
        }
        let end = glyphs.get(k + 1).map(|g| g.3).unwrap_or(layout.width);
        if k > row_start && !ch.is_whitespace() && end - glyphs[row_start].3 > width {
            let mut b = last_break.filter(|&b| b > row_start).unwrap_or(k);
            if let Some(chip) = chips
                .iter()
                .find(|c| c.start < glyphs[b].2 && glyphs[b].2 < c.end)
                && let Some(first) = (row_start..=k).find(|&j| glyphs[j].2 == chip.start)
            {
                b = first;
            }
            out.push(WrapBoundary {
                run_ix: glyphs[b].0,
                glyph_ix: glyphs[b].1,
            });
            row_start = b;
            last_break = None;
        }
    }
    out
}

/// The word a press at `offset` selects when the layout put it at the end of a wrapped row.
/// The word under the finger is the last word on that row; the offset is also the next row's
/// first caret, so `word_at` alone would pick the next row's first word. Never cross the row.
pub(crate) fn word_ending_row_at(text: &str, offset: usize) -> Range<usize> {
    let before = text.get(..offset.min(text.len())).unwrap_or_default();
    let trimmed = before.trim_end();
    let Some((last, _)) = trimmed.char_indices().last() else {
        return offset..offset;
    };
    // `last` starts the last character: the word holding it, where two words touch.
    crate::editor::core::word_under(trimmed, last, true)
}

/// Pos helper for callers that hit-test across blocks. The cache holds the
/// stable origin during a text drag; a speculative gap's paint shift must not
/// be added again here (QA 73 N13).
pub fn hit_test(
    cache: &SharedLayoutCache,
    p: Point<Pixels>,
    candidates: &[BlockId],
) -> Option<(Pos, bool)> {
    let cache = cache.borrow();
    let mut best: Option<(f32, f32, BlockId)> = None;
    for id in candidates {
        let Some(l) = cache.get(id) else { continue };
        let b = l.bounds;
        let dy = if p.y < b.top() {
            f32::from(b.top() - p.y)
        } else if p.y > b.bottom() {
            f32::from(p.y - b.bottom())
        } else {
            0.
        };
        let dx = if p.x < b.left() {
            f32::from(b.left() - p.x)
        } else if p.x > b.right() {
            f32::from(p.x - b.right())
        } else {
            0.
        };
        let better = match best {
            None => true,
            Some((by, bx, _)) => dy < by || (dy == by && dx < bx),
        };
        if better {
            best = Some((dy, dx, *id));
        }
    }
    let (_, _, id) = best?;
    let l = cache.get(&id)?;
    let (offset, at_row_end) = l.caret_for(p);
    Some((Pos::new(id, offset), at_row_end))
}

#[cfg(test)]
mod caret_cover_tests {
    use super::{CaretRect, CaretSink};
    use gpui::{Bounds, point, px, size};

    fn rect(x: f32, y: f32, w: f32, h: f32) -> Bounds<gpui::Pixels> {
        Bounds::new(point(px(x), px(y)), size(px(w), px(h)))
    }

    fn sink(carets: &[Bounds<gpui::Pixels>], covers: &[Bounds<gpui::Pixels>]) -> CaretSink {
        CaretSink {
            visible: true,
            rects: carets
                .iter()
                .map(|&bounds| CaretRect {
                    bounds,
                    block: false,
                })
                .collect(),
            covers: covers.to_vec(),
        }
    }

    #[test]
    fn a_caret_under_a_cover_is_gone_and_one_beside_it_stays() {
        let mut s = sink(
            &[rect(20., 20., 2., 20.), rect(200., 20., 2., 20.)],
            &[rect(0., 0., 100., 100.)],
        );
        s.clear_covered();
        assert_eq!(s.rects.len(), 1);
        assert_eq!(s.rects[0].bounds, rect(200., 20., 2., 20.));
        assert!(s.covers.is_empty(), "the covers are spent");
    }

    #[test]
    fn a_caret_across_a_cover_keeps_the_parts_outside_it() {
        let mut s = sink(&[rect(20., 0., 2., 100.)], &[rect(0., 30., 100., 40.)]);
        s.clear_covered();
        let mut parts: Vec<_> = s.rects.iter().map(|r| r.bounds).collect();
        parts.sort_by(|a, b| a.top().partial_cmp(&b.top()).unwrap());
        assert_eq!(parts, vec![rect(20., 0., 2., 30.), rect(20., 70., 2., 30.)]);
    }

    #[test]
    fn no_covers_leave_the_carets_as_they_are() {
        let mut s = sink(&[rect(20., 20., 2., 20.)], &[]);
        s.clear_covered();
        assert_eq!(s.rects.len(), 1);
    }
}

#[cfg(test)]
mod wrap_tests {
    use super::can_break;

    fn breaks(text: &str) -> Vec<usize> {
        let chars: Vec<char> = text.chars().collect();
        (1..chars.len())
            .filter(|&i| can_break(chars[i - 1], chars[i]))
            .collect()
    }

    #[test]
    fn hangul_wraps_by_word_and_chinese_by_character() {
        assert_eq!(
            breaks("한국어 문서를 편집합니다"),
            [4, 8],
            "only where a word starts"
        );
        assert_eq!(
            breaks("Delupad를 써요"),
            [9],
            "a particle stays on its word"
        );
        assert_eq!(breaks("ㅋㅋㅋ 좋아요"), [4]);
        assert_eq!(breaks("你好世界"), [1, 2, 3]);
        assert_eq!(
            breaks("中文。한국어"),
            [1, 3],
            "Chinese still breaks, but not before closing punctuation"
        );
        assert_eq!(breaks("Hello world"), [6]);
    }
}

#[cfg(test)]
mod quote_tests {
    use super::cjk_quotes;

    /// The quotes `cjk_quotes` gives the Chinese face, as the text with those
    /// marked `^` (the others `.`): everything else drops out.
    fn marks(text: &str) -> String {
        let on = cjk_quotes(text);
        text.char_indices()
            .filter(|(_, ch)| super::is_quote(*ch))
            .map(|(at, _)| if on.contains(&at) { '^' } else { '.' })
            .collect()
    }

    #[test]
    fn quotes_in_chinese_text_take_the_chinese_face() {
        // Next to a Han character, on either side, or Chinese punctuation.
        assert_eq!(marks("他说“好”。"), "^^");
        assert_eq!(
            marks("说：“Hello world”"),
            "^^",
            "a pair goes together: the closing one has only Latin around it"
        );
        assert_eq!(
            marks("用“Delupad”打开"),
            "^^",
            "English inside, Chinese outside"
        );
        assert_eq!(marks("“好”"), "^^", "the start and end of a paragraph");
        assert_eq!(marks("“Hello”你好"), "^^", "one side is enough");
        // Nested: each pair by its own neighbours.
        assert_eq!(marks("他说：“她说‘好’。”"), "^^^^");
        assert_eq!(
            marks("他说：“‘Hi’ there”"),
            "^..^",
            "the inner pair has only quotes and Latin around it"
        );
        // Latin on both sides stays Latin.
        assert_eq!(marks("He said “hello” to ‘me’."), "....");
        assert_eq!(marks("“Hello”"), "..");
        assert_eq!(
            marks("中文 “Hello” 中文"),
            "..",
            "a space between is not next to"
        );
        // An apostrophe has no pair: its own neighbours decide.
        assert_eq!(marks("it’s 中文"), ".");
        assert_eq!(marks("中’s"), "^");
        assert_eq!(
            marks("‘it’s’ 好"),
            "...",
            "the apostrophe closes the pair; the last one is alone"
        );
        // Unpaired openings and closings.
        assert_eq!(marks("“好"), "^");
        assert_eq!(
            marks("Hi” 好”"),
            ".^",
            "unpaired closings go by their own neighbours"
        );
        assert_eq!(marks("plain text"), "");
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    /// Rows cut where the board cuts them: the spaces dropped at a break
    /// take no room, so a row is as wide as the board's line.
    #[test]
    fn rows_break_where_given() {
        use gpui::{FontId, GlyphId, LineLayout, ShapedGlyph, ShapedRun, WrapBoundary, point, px};
        // "ab  cd e": 10pt a glyph
        let text = "ab  cd e";
        let glyphs = text
            .char_indices()
            .map(|(i, _)| ShapedGlyph {
                id: GlyphId(i as u32),
                position: point(px(i as f32 * 10.), px(0.)),
                index: i,
                is_emoji: false,
            })
            .collect();
        let src = LineLayout {
            font_size: px(10.),
            width: px(80.),
            ascent: px(8.),
            descent: px(2.),
            runs: vec![ShapedRun {
                font_id: FontId(0),
                glyphs,
            }],
            len: text.len(),
        };
        let (l, wraps) = super::break_rows(&src, &[0..2, 4..6, 7..8]);
        assert_eq!(
            wraps,
            vec![
                WrapBoundary {
                    run_ix: 0,
                    glyph_ix: 4
                },
                WrapBoundary {
                    run_ix: 0,
                    glyph_ix: 7
                }
            ]
        );
        let xs: Vec<f32> = l.runs[0]
            .glyphs
            .iter()
            .map(|g| f32::from(g.position.x))
            .collect();
        // the two spaces sit at the end of "ab", "cd" right after them, then " " at its end, "e"
        assert_eq!(xs, vec![0., 10., 20., 20., 20., 30., 40., 40.]);
        assert_eq!(l.width, px(50.));
        // rows as wide as the board's lines: "ab", "cd", "e"
        let ends = [px(20.), px(40.), l.width];
        let starts: Vec<f32> = std::iter::once(0.)
            .chain(wraps.iter().map(|w| xs[w.glyph_ix]))
            .collect();
        assert_eq!(
            starts
                .iter()
                .zip(ends)
                .map(|(a, b)| f32::from(b) - a)
                .collect::<Vec<_>>(),
            vec![20., 20., 10.]
        );
    }

    /// Editor text shapes CJK through CoreText's PingFang fallback, while CJK
    /// punctuation loads the PingFang SC family (`CJK_PUNCT_FONT`): both must
    /// keep drawing the right glyphs.
    ///
    /// CoreText's fallback copy of PingFang SC shares its PostScript name with
    /// the PingFang SC family but not its glyph table (vendor patch
    /// fallback-font-identity). Shapes the text in the system font before and
    /// after loading that family, and checks every glyph against its face.
    #[test]
    fn cjk_fallback_glyphs() {
        use gpui::{FontFallbacks, FontRun, PlatformTextSystem, px};
        let text = "周末规划一背景本季度目标";
        let fonts = gpui_platform_apple::AppleTextSystem::new();
        let mut ui = gpui::font(".SystemUIFont");
        ui.fallbacks = Some(FontFallbacks::from_fonts(vec!["PingFang SC".into()]));
        let font_id = fonts.font_id(&ui).unwrap();
        for pass in 0..2 {
            if pass == 1 {
                fonts.font_id(&gpui::font("PingFang SC")).unwrap();
            }
            let layout = fonts.layout_line(
                text,
                px(16.),
                &[FontRun {
                    font_id,
                    len: text.len(),
                }],
            );
            for run in &layout.runs {
                for g in &run.glyphs {
                    let ch = text[g.index..].chars().next().unwrap_or_default();
                    assert_eq!(
                        fonts.glyph_for_char(run.font_id, ch),
                        Some(g.id),
                        "{ch:?} drawn from the wrong face (pass {pass})"
                    );
                }
            }
        }
    }

    /// Native Arabic and Hebrew go through the system's own fallback faces (SFArabic, SFHebrew):
    /// every glyph must come from a face that has its character, never a LastResort box. The web
    /// build has no system faces and registers `script_fonts` instead.
    #[test]
    fn arabic_and_hebrew_fall_back_to_system_fonts() {
        use gpui::{FontRun, PlatformTextSystem, px};
        let text = "مرحبا שלום";
        let fonts = gpui_platform_apple::AppleTextSystem::new();
        // The app's own fallback list (`font_for`), not a bare system font.
        let mut ui = gpui::font(".SystemUIFont");
        ui.fallbacks = Some(gpui::FontFallbacks::from_fonts(vec![
            "PingFang SC".into(),
            "Apple Color Emoji".into(),
        ]));
        let font_id = fonts.font_id(&ui).unwrap();
        let layout = fonts.layout_line(
            text,
            px(16.),
            &[FontRun {
                font_id,
                len: text.len(),
            }],
        );
        for run in &layout.runs {
            for g in &run.glyphs {
                let ch = text[g.index..].chars().next().unwrap_or_default();
                assert!(
                    fonts.glyph_for_char(run.font_id, ch).is_some(),
                    "{ch:?} has no glyph in the face CoreText fell back to"
                );
            }
        }
    }

    /// The face CoreText falls back to for a CJK character is kept and given
    /// to later lines (vendor patch reuse-coretext-fonts). Those lines
    /// must come out exactly as CoreText's own fallback has them on a fresh
    /// text system: the same glyphs, places and outlines (bold staying bold
    /// after regular text kept its faces), across runs of alternating sizes.
    #[test]
    fn kept_cjk_fallbacks_shape_like_coretext() {
        use gpui::{FontRun, FontWeight, PlatformTextSystem, px};
        let text = "他说“好”。用 Delupad 打开（文件），再按「保存」：完成！";
        let split = text.char_indices().nth(9).unwrap().0;
        let shape = |fonts: &gpui_platform_apple::AppleTextSystem, weight, parts: usize| {
            let id = fonts
                .font_id(&gpui::Font {
                    weight,
                    ..gpui::font(".SystemUIFont")
                })
                .unwrap();
            let runs = if parts == 1 {
                vec![FontRun {
                    font_id: id,
                    len: text.len(),
                }]
            } else {
                vec![
                    FontRun {
                        font_id: id,
                        len: split,
                    },
                    FontRun {
                        font_id: id,
                        len: text.len() - split,
                    },
                ]
            };
            let layout = fonts.layout_line(text, px(16.), &runs);
            layout
                .runs
                .iter()
                .flat_map(|r| {
                    r.glyphs.iter().map(move |g| {
                        (
                            g.id,
                            g.index,
                            g.position,
                            fonts.glyph_outline(r.font_id, g.id),
                        )
                    })
                })
                .collect::<Vec<_>>()
        };
        let kept = gpui_platform_apple::AppleTextSystem::new();
        for weight in [FontWeight::NORMAL, FontWeight::BOLD] {
            for parts in [1, 2] {
                let fresh = shape(&gpui_platform_apple::AppleTextSystem::new(), weight, parts);
                for pass in 0..2 {
                    assert!(
                        shape(&kept, weight, parts) == fresh,
                        "{weight:?}, {parts} runs, pass {pass}"
                    );
                }
            }
        }
    }

    /// #419: curly quotes are drawn in `QUOTE_FONT` whatever the run's weight
    /// and style, so it must be a family the platform has: a missing one
    /// resolves every weight and style to one regular fallback face.
    #[test]
    fn quote_font_keeps_bold_and_italic() {
        use gpui::{FontStyle, FontWeight};
        let ts = gpui::TextSystem::new(std::sync::Arc::new(
            gpui_platform_apple::AppleTextSystem::new(),
        ));
        let id = |family: &str, weight, style| {
            ts.resolve_font(&gpui::Font {
                weight,
                style,
                ..gpui::font(family.to_string())
            })
        };
        for family in [super::QUOTE_FONT, "No Such Family"] {
            let regular = id(family, FontWeight::NORMAL, FontStyle::Normal);
            let differ = regular != id(family, FontWeight::BOLD, FontStyle::Normal)
                && regular != id(family, FontWeight::NORMAL, FontStyle::Italic);
            assert_eq!(differ, family == super::QUOTE_FONT, "{family}");
        }
    }

    /// Round 4: no tuck. The chip keeps its full WIKI_PAD room after its last
    /// glyph whatever follows, so the fill's inside pad is even on both sides
    /// and punctuation stands outside the fill, after that room.
    #[test]
    fn a_chip_tucks_punctuation_in() {
        use super::{WIKI_PAD, wiki_right_pad};
        assert_eq!(wiki_right_pad(Some('.')), WIKI_PAD);
        assert_eq!(wiki_right_pad(Some(',')), WIKI_PAD);
        assert_eq!(wiki_right_pad(Some(')')), WIKI_PAD);
        assert_eq!(wiki_right_pad(Some('?')), WIKI_PAD);
        assert_eq!(wiki_right_pad(Some('y')), WIKI_PAD);
        assert_eq!(wiki_right_pad(None), WIKI_PAD);
    }

    /// Item 5 (rounds 3-4): the fill's inside pad is WIKI_PAD on both sides of
    /// the link's own words in every case, punctuation outside the fill after
    /// that room: the fill extends nothing past the segment rect, whose right
    /// edge already carries the full right room, at the end as mid-text.
    #[test]
    fn a_chip_fill_is_symmetric() {
        use super::wiki_fill_right;
        assert_eq!(wiki_fill_right(Some(' '), false), 0.);
        assert_eq!(wiki_fill_right(Some('y'), false), 0.);
        assert_eq!(wiki_fill_right(Some(','), false), 0.);
        assert_eq!(wiki_fill_right(Some('.'), false), 0.);
        assert_eq!(wiki_fill_right(Some(')'), false), 0.);
        assert_eq!(wiki_fill_right(None, true), 0.);
        assert_eq!(wiki_fill_right(Some('.'), true), 0.);
    }

    #[test]
    fn field_scroll() {
        use super::hscroll;
        use gpui::px;
        let w = px(100.);
        // Short text never scrolls; a caret at the end shows the tail.
        assert_eq!(hscroll(px(60.), px(60.), w, px(0.)), px(0.));
        assert_eq!(hscroll(px(300.), px(300.), w, px(0.)), px(208.));
        // Moving the caret back reveals the text around it.
        assert_eq!(hscroll(px(300.), px(0.), w, px(208.)), px(0.));
        assert_eq!(hscroll(px(300.), px(150.), w, px(0.)), px(58.));
        // Shorter text clamps the old offset.
        assert_eq!(hscroll(px(120.), px(120.), w, px(208.)), px(28.));
    }

    /// F3b (android sweep): the IME composition carries a 1 px underline
    /// (design-notes 11.8) under exactly the marked run, and no other run is
    /// underlined for it.
    #[test]
    fn marked_run_is_underlined() {
        let text = crate::model::RichText::plain("One linehouse");
        let spec = super::TextSpec::body();
        let runs = super::build_runs(&text, &spec, Some(&(8..13)), None);
        let mut at = 0usize;
        let mut underlined: Vec<String> = Vec::new();
        for r in &runs {
            if r.underline.is_some() {
                underlined.push(text.text[at..at + r.len].to_owned());
            }
            at += r.len;
        }
        assert_eq!(underlined, vec!["house".to_owned()]);
    }
}

#[cfg(test)]
mod window_tests {
    use super::{LineRows, Prepared, RowWindow};
    use gpui::px;
    use std::rc::Rc;

    /// A block of `lines` lines of `rows` 20 px rows each, the first line starting at 0.
    fn prepared(lines: &[(usize, f32)]) -> Prepared {
        let mut rows = vec![];
        let mut line_rows = vec![];
        let mut top = px(0.);
        for &(n, uniform_at) in lines {
            let first = rows.len();
            for i in 0..n {
                // One row per line may be taller than the line, as an equation row is.
                let h = if uniform_at >= 0. && i as f32 == uniform_at {
                    px(30.)
                } else {
                    px(20.)
                };
                rows.push((h, px(0.)));
            }
            let height: gpui::Pixels = rows[first..].iter().map(|(h, _)| *h).sum();
            line_rows.push(LineRows {
                first,
                top,
                height,
                rows: n,
                uniform: rows[first..].iter().all(|(h, _)| *h == px(20.)),
                rtl: false,
            });
            top += height;
        }
        Prepared {
            lines: Rc::new(vec![]),
            wrap_width: None,
            line_height: px(20.),
            rows,
            line_rows,
            height: top,
            width: px(100.),
            eqs: vec![],
            morph: None,
        }
    }

    /// The window from the line extents is the window a walk of every row gives: the first
    /// row whose bottom is past the top, through every row whose top is before the bottom.
    #[test]
    fn window_rows_match_a_walk_of_the_rows() {
        let p = prepared(&[(5, -1.), (7, 3.), (4, -1.)]);
        let rows: Vec<(f32, f32)> = p.rows.iter().map(|(h, _)| (f32::from(*h), 0.)).collect();
        let mut top = 0f32;
        let walk: Vec<(f32, f32)> = rows
            .iter()
            .map(|(h, _)| {
                let y = top;
                let h = *h;
                top += h;
                (y, h)
            })
            .collect();
        for t in [0., 7., 20., 21., 55., 130., 219., 220., 221., 999.] {
            for b in [t, t + 1., t + 20., 55., 130., 219., 220., 230., 999.] {
                let want_first = walk
                    .iter()
                    .position(|(y, h)| y + h > t)
                    .unwrap_or(walk.len());
                let want_end = walk.iter().position(|(y, _)| *y >= b).unwrap_or(walk.len());
                let got = p.window_rows(px(t), px(b));
                assert_eq!(
                    got,
                    (want_first, want_end.saturating_sub(want_first)),
                    "mask {t}..{b}"
                );
            }
        }
        // A row that starts exactly on the bottom edge is out; one that starts above it is
        // in, even when the edge cuts it.
        assert_eq!(p.window_rows(px(0.), px(20.)), (0, 1));
        assert_eq!(p.window_rows(px(0.), px(21.)), (0, 2));
        // The equation row (30 px) shifts the rows below it: the line extents know.
        let tall = prepared(&[(5, 2.)]);
        assert_eq!(
            tall.row_at_y(px(60.)),
            2,
            "row 2 starts at 40 and is 30 tall"
        );
        assert_eq!(tall.row_at_y(px(70.)), 3, "past the tall row's end");
    }

    /// A window is a contiguous run and never needs a `Row` to resolve.
    #[test]
    fn a_row_window_is_the_masks_rows() {
        let p = prepared(&[(4, -1.), (4, -1.)]);
        let (first, count) = p.window_rows(px(10.), px(50.));
        assert_eq!((first, count), (0, 3));
        let w = RowWindow { first, count };
        assert_eq!(w.first, 0);
        assert_eq!(w.count, 3);
    }
}

/// The layout key's tests: pure hashing, run on every platform (A02-11).
#[cfg(test)]
mod layout_key_tests {
    /// QA 54 G: a mark change reshapes the line. Bold, italic and code choose other faces, so
    /// the layout key must move; it used to see only the text, and a bold toggle repainted the
    /// regular's layout (the screenshots were pixel-identical).
    #[test]
    fn a_hidden_run_moves_the_layout_key() {
        let spec = super::TextSpec::body();
        let text = crate::model::RichText::plain("a lifted run");
        let id = crate::model::BlockId(1);
        let plain = super::layout_seed(id, &text.text, &text.runs, None, None, None, &spec);
        let hidden =
            super::layout_seed(id, &text.text, &text.runs, None, None, Some(&(0..6)), &spec);
        assert_ne!(plain, hidden, "the lifted run is a new layout");
    }

    #[test]
    fn a_mark_change_moves_the_layout_key() {
        let spec = super::TextSpec::body();
        let mut text = crate::model::RichText::plain("a bold word");
        let id = crate::model::BlockId(1);
        let seed = |t: &crate::model::RichText| {
            super::layout_seed(id, &t.text, &t.runs, None, None, None, &spec)
        };
        let plain = seed(&text);
        assert_eq!(plain, seed(&text), "the same text and marks: one layout");
        text.runs[0].marks.bold = true;
        let bold = seed(&text);
        assert_ne!(plain, bold, "bold is a new layout");
        text.runs[0].marks.bold = false;
        text.runs[0].marks.italic = true;
        assert_ne!(plain, seed(&text), "italic is a new layout");
        text.runs[0].marks.italic = false;
        text.runs[0].marks.code = true;
        assert_ne!(plain, seed(&text), "code is a new layout");
        text.runs[0].marks.code = false;
        text.runs[0].marks.underline = true;
        assert_ne!(plain, seed(&text), "underline is a new layout");
        text.runs[0].marks.underline = false;
        text.runs[0].marks.strike = true;
        assert_ne!(plain, seed(&text), "strike is a new layout");
    }

    /// A02-06: the binary search over a lexer's ordered spans colours runs exactly as the
    /// linear scan does for any other list.
    #[test]
    fn ordered_highlight_spans_colour_like_the_scan() {
        let spec = super::TextSpec::body();
        let text = crate::model::RichText::plain("let x = 10; // done");
        let (red, blue, grey) = (
            gpui::hsla(0., 1., 0.5, 1.),
            gpui::hsla(0.6, 1., 0.5, 1.),
            gpui::hsla(0., 0., 0.5, 1.),
        );
        let ordered = vec![
            (0..3, red, false),
            (8..10, blue, false),
            (12..19, grey, true),
        ];
        let mut shuffled = ordered.clone();
        shuffled.reverse();
        let look = |h: &Vec<crate::highlight::Span>| {
            super::build_runs(&text, &spec, None, Some(h))
                .into_iter()
                .map(|r| (r.len, r.color, r.font.style))
                .collect::<Vec<_>>()
        };
        let a = look(&ordered);
        assert_eq!(a, look(&shuffled));
        assert_eq!(a.iter().map(|r| r.0).sum::<usize>(), text.text.len());
        assert_eq!(a[0].1, red);
    }

    /// A02-07: colour, dimming, strike and underline are baked into the shaped runs, so each
    /// one moves the key (a ticked to-do must not keep its old colour).
    #[test]
    fn a_colour_or_decoration_change_moves_the_layout_key() {
        let base = super::TextSpec::body();
        let text = crate::model::RichText::plain("buy milk");
        let id = crate::model::BlockId(1);
        let seed = |s: &super::TextSpec| {
            super::layout_seed(id, &text.text, &text.runs, None, None, None, s)
        };
        let plain = seed(&base);
        let mut s = super::TextSpec::body();
        s.color = gpui::hsla(0.5, 0.5, 0.5, 1.);
        assert_ne!(plain, seed(&s), "colour");
        let mut s = super::TextSpec::body();
        s.strike_all = !s.strike_all;
        assert_ne!(plain, seed(&s), "strike");
        let mut s = super::TextSpec::body();
        s.dim_marks = !s.dim_marks;
        assert_ne!(plain, seed(&s), "dim");
        let mut s = super::TextSpec::body();
        s.link_underline = !s.link_underline;
        assert_ne!(plain, seed(&s), "underline");
    }
}
