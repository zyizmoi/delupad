//! The note page as one element (Zed's `EditorElement` pattern): the element owns the page's rows and positions them
//! itself, and the blocks are still child elements, so nothing about how a block draws changes.
//!
//! Zed's editor is one custom element that lays out only the visible display rows
//! (`zed:crates/editor/src/element.rs:1170`, `:10665`), not a `List` of views. This is the same
//! shape: `Editor::render` builds one [`NotePageElement`], which renders the `Item` builders for
//! the rows around the viewport, measures them, and prepaints and paints them itself.
//!
//! [`PageState`] keeps what `ListState` kept for the page: each row's measured height (at the
//! current width) and the row at the page's top with the offset into it. The estimate rules for
//! the scrollbar are `ListState`'s (`vendor/gpui/crates/gpui/src/elements/list.rs`,
//! `estimated_scroll_metrics`, `max_offset_for_scrollbar`), so the thumb moves as it did.

use super::scrollbar::OVERDRAW;
use gpui::*;
use rustc_hash::FxHashMap;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;
use std::time::Duration;
use web_time::Instant;

/// A row's offset pending a remeasure, applied once the row is measured again.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Pending {
    /// The row keeps this many pixels scrolled past its top.
    Absolute(Pixels),
    /// The row keeps this share of its height scrolled past its top.
    Share(f32),
}

/// What a pending remeasure keeps once its row is measured again.
fn pending_offset(pending: Pending, height: Pixels) -> Pixels {
    match pending {
        Pending::Absolute(into) => into.min(height),
        Pending::Share(share) => height * share,
    }
}

/// A Fenwick node: the summed heights of its range and the measured rows among them.
type Sum = (Pixels, u32);

/// The measured rows and the scroll offset of the note page.
///
/// The offset is the row at the page's top plus the pixels into it, as a row's height can
/// change while it is read (an image decodes, a fold opens). Heights are kept only for the
/// width they were measured at: a resize forgets them, and the rows on screen measure again.
#[derive(Clone)]
pub struct PageState(Rc<RefCell<PageInner>>);

#[derive(Default)]
struct PageInner {
    /// Each row's height; 0 until measured at `width`.
    heights: Vec<Pixels>,
    /// Whether each row has been measured at `width`.
    known: Vec<bool>,
    /// Fenwick tree over (summed heights, measured rows), 1-based; node 0 is unused.
    ///
    /// The page only ever needs a prefix sum, so this is its `SumTree`: O(log n) lookups on a
    /// 73k-row note, two arrays of 8 bytes a row.
    sums: Vec<Sum>,
    /// Rows measured at `width`.
    measured: usize,
    /// The row at the page's top and the offset into it; `None` is the page's top.
    top: Option<ListOffset>,
    /// The page's top in the frame last laid out: a reveal moves `top` after its frame.
    drawn: Option<ListOffset>,
    /// A remeasure's offset, applied once its row is measured.
    pending: Option<Pending>,
    /// The next prepaint opens the page at its top if the whole note fits ([`PageState::reopen_at`]).
    reopening: bool,
    /// A page key's scroll, applied by the next prepaint: it measures the rows it passes,
    /// which [`PageState::scroll_by`] would count as nothing.
    step: Pixels,
    /// A point the next prepaint keeps on the page: a row, and how far under its top
    /// ([`PageState::hold`]).
    keep: Option<(usize, Pixels)>,
    /// The page's bounds in the window, from the last prepaint (zeros before the first).
    viewport: Bounds<Pixels>,
    /// The content width the heights were measured at.
    width: Option<Pixels>,
    overdraw: Pixels,
    /// The mark column width the decoration pass measured for the row being built this frame:
    /// a page-root list item reserves it with a plain spacer and shapes no number itself.
    mark_width: Option<Pixels>,
    /// Body text's line height, set by the editor each frame: a page step is the viewport
    /// less two of these (paper-mode spec section 1).
    body_line: Pixels,
    /// Paged scrolling's wheel gesture: deltas add up to one page step per gesture, and the
    /// rest of the gesture is ignored until 150 ms pass with no wheel event.
    wheel_accum: f32,
    wheel_at: Option<Instant>,
    wheel_ignore_until: Option<Instant>,
    /// Paged scrolling's touch pan: deltas add up while the finger is down and turn one page
    /// on release past 48 px; `touch_done` swallows the fling steps that follow.
    touch_accum: f32,
    touch_done: bool,
}

impl Default for PageState {
    fn default() -> Self {
        Self::new()
    }
}

impl PageState {
    /// The mark column width the decoration pass measured this frame, if any.
    pub fn mark_width(&self) -> Option<Pixels> {
        self.0.borrow().mark_width
    }

    fn set_mark_width(&self, width: Option<Pixels>) {
        self.0.borrow_mut().mark_width = width;
    }

    /// A page with no rows, laying out [`OVERDRAW`] beyond the viewport.
    pub fn new() -> Self {
        Self(Rc::new(RefCell::new(PageInner {
            overdraw: px(OVERDRAW),
            ..PageInner::default()
        })))
    }

    /// Rows measured at the current width.
    #[cfg(test)]
    pub fn measured_rows(&self) -> usize {
        self.0.borrow().measured
    }

    /// The number of rows.
    pub fn item_count(&self) -> usize {
        self.0.borrow().heights.len()
    }

    /// The row at the page's top and the offset into it.
    pub fn logical_scroll_top(&self) -> ListOffset {
        self.0.borrow().top.unwrap_or_default()
    }

    /// The top the rows on screen were laid out at, which their positions go with.
    pub fn drawn_top(&self) -> ListOffset {
        self.0.borrow().drawn.unwrap_or_default()
    }

    /// The page's scroll offset in pixels: the rows above the top, and the offset into it.
    pub fn scroll_top_px(&self) -> Pixels {
        let state = self.0.borrow();
        let top = state.top.unwrap_or_default();
        state.prefix(top.item_ix).0 + top.offset_in_item
    }

    /// The reported rows have been replaced by `count` rows at `range`: their heights are
    /// measured again, and the scroll offset keeps its row, as `ListState::splice` did.
    pub fn splice(&self, range: std::ops::Range<usize>, count: usize) {
        let state = &mut *self.0.borrow_mut();
        let len = state.heights.len();
        let range = range.start.min(len)..range.end.min(len);
        if range.len() == count {
            for ix in range.clone() {
                state.set_height(ix, None);
            }
        } else {
            state
                .heights
                .splice(range.clone(), std::iter::repeat_n(px(0.), count));
            state
                .known
                .splice(range.clone(), std::iter::repeat_n(false, count));
            state.rebuild();
        }
        let Some(top) = state.top else { return };
        if range.contains(&top.item_ix) {
            state.top = Some(ListOffset {
                item_ix: range.start,
                offset_in_item: px(0.),
            });
            state.pending = None;
        } else if range.end <= top.item_ix {
            state.top = Some(ListOffset {
                item_ix: top.item_ix - range.len() + count,
                offset_in_item: top.offset_in_item,
            });
        }
    }

    /// [`Self::splice`] for rows told apart by key, equal keys looking the same: a new row that
    /// reads like one of those replaced keeps its measured height. Rows that only changed
    /// places are then never measured again off screen, however far they went.
    pub fn splice_keyed(&self, range: std::ops::Range<usize>, old: &[u64], new: &[u64]) {
        let known: FxHashMap<u64, Pixels> = {
            let state = self.0.borrow();
            range
                .clone()
                .zip(old)
                .filter_map(|(ix, key)| Some((*key, state.known(ix)?)))
                .collect()
        };
        let start = range.start.min(self.item_count());
        self.splice(range, new.len());
        let state = &mut *self.0.borrow_mut();
        for (i, key) in new.iter().enumerate() {
            if let Some(height) = known.get(key) {
                state.set_height(start + i, Some(*height));
            }
        }
    }

    /// Scrolls so that `top` is the row at the page's top. A row past the last is the page's
    /// end, as `ListState::scroll_to` clamped it.
    pub fn scroll_to(&self, top: ListOffset) {
        let state = &mut *self.0.borrow_mut();
        let count = state.heights.len();
        let mut top = top;
        if top.item_ix >= count {
            top = ListOffset {
                item_ix: count,
                offset_in_item: px(0.),
            };
        }
        state.top = Some(top);
        state.pending = None;
        state.step = px(0.);
        state.keep = None;
    }

    /// Every row's top from the note's top and its height, a row not measured yet taken at the
    /// average of those that are.
    pub fn row_spans(&self) -> Vec<(Pixels, Pixels)> {
        let state = self.0.borrow();
        let count = state.heights.len();
        let (height, known) = state.prefix(count);
        let average = state.average(height, known as usize);
        let mut top = px(0.);
        (0..count)
            .map(|ix| {
                let height = state.row_height(ix, average);
                let span = (top, height);
                top += height;
                span
            })
            .collect()
    }

    /// The top of row `ix` from the note's top, over the rows measured.
    pub fn row_top(&self, ix: usize) -> Pixels {
        self.0.borrow().prefix(ix).0
    }

    /// Puts the page's top `down` below the top of row `from` at the next prepaint, which
    /// measures the rows it passes: they may be new. The page's top goes no lower than
    /// `keep`, a point so far under a row's top.
    pub fn hold(&self, from: usize, down: Pixels, keep: Option<(usize, Pixels)>) {
        self.scroll_to(ListOffset {
            item_ix: from,
            offset_in_item: px(0.),
        });
        let state = &mut *self.0.borrow_mut();
        state.step = down;
        state.keep = keep;
    }

    /// Opens a note at `top`, the place remembered for it. A note that fits on screen whole
    /// opens at its top instead: every row but the last, which is the space under the note.
    /// Only known once the rows are measured, so the next prepaint decides.
    pub fn reopen_at(&self, top: ListOffset) {
        self.scroll_to(top);
        self.0.borrow_mut().reopening = true;
    }

    /// Scrolls by `distance` pixels, from the page's top as it stands.
    pub fn scroll_by(&self, distance: Pixels) {
        if distance == px(0.) {
            return;
        }
        let mut state = self.0.borrow_mut();
        let top = state.top.unwrap_or_default();
        let y = (state.prefix(top.item_ix).0 + top.offset_in_item + distance).max(px(0.));
        state.top = Some(state.at_y(y));
        state.pending = None;
    }

    /// Scrolls by `distance` at the next prepaint, through rows not measured yet. Calls before
    /// that frame add up.
    pub fn step(&self, distance: Pixels) {
        self.0.borrow_mut().step += distance;
    }

    /// Whether a [`PageState::step`] waits for the next prepaint.
    pub fn stepping(&self) -> bool {
        self.0.borrow().step != px(0.)
    }

    /// The pixels from `from` to `to`, over rows measured since [`PageState::step`].
    pub fn distance(&self, from: ListOffset, to: ListOffset) -> Pixels {
        let state = self.0.borrow();
        let at = |o: ListOffset| state.prefix(o.item_ix).0 + o.offset_in_item;
        at(to) - at(from)
    }

    /// Body text's line height this frame (the editor sets it in its render): a page step
    /// is the viewport height less two of these.
    pub fn set_body_line(&self, line: Pixels) {
        self.0.borrow_mut().body_line = line;
    }

    /// Steps one page (+1 forward, -1 back) under Paper mode's paged scrolling.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "the page tests drive it; the paint path steps through paged_scroll"
        )
    )]
    pub fn page_step(&self, dir: i32) {
        self.0.borrow_mut().step_page(dir);
    }

    /// Lands the view on a page boundary (the scrollbar drag's end, under paged scrolling).
    pub fn snap_to_page(&self) {
        self.0.borrow_mut().snap_page();
    }

    /// The page's bounds in the window from the last prepaint.
    pub fn viewport_bounds(&self) -> Bounds<Pixels> {
        self.0.borrow().viewport
    }

    /// How far beyond the viewport to lay rows out (none while a scrollbar thumb is held).
    pub fn set_overdraw(&self, overdraw: Pixels) {
        self.0.borrow_mut().overdraw = overdraw;
    }

    /// How far beyond the viewport the page lays its rows out.
    pub fn overdraw(&self) -> Pixels {
        self.0.borrow().overdraw
    }

    /// Measures every row again, keeping the top row's share of the page (`ListState::remeasure`).
    pub fn remeasure(&self) {
        let state = &mut *self.0.borrow_mut();
        if let Some(top) = state.top {
            let known = state.known.get(top.item_ix).copied().unwrap_or(false);
            let height = state.heights.get(top.item_ix).copied().unwrap_or_default();
            state.pending = Some(if known && height > px(0.) {
                Pending::Share(f32::from(top.offset_in_item) / f32::from(height))
            } else {
                Pending::Absolute(top.offset_in_item)
            });
        }
        state.forget();
    }

    /// The scroll offset, content height and viewport height the scrollbar draws from
    /// (`ListState::estimated_scroll_metrics`). Rows never on screen count at the average
    /// measured height.
    pub fn estimated_scroll_metrics(&self) -> (Pixels, Pixels, Pixels) {
        let state = self.0.borrow();
        let (height, known) = state.total();
        let avg = state.average(height, known as usize);
        let top = state.top.unwrap_or_default();
        let (before, before_known) = state.prefix(top.item_ix);
        let offset = before
            + avg * top.item_ix.saturating_sub(before_known as usize) as f32
            + top.offset_in_item;
        let content = height + avg * (state.heights.len() - known as usize) as f32;
        (offset, content, state.viewport.size.height)
    }

    /// Scrolls so the estimated `offset` (`estimated_scroll_metrics`) is the page's top
    /// (`ListState::scroll_to_estimated_offset`).
    pub fn scroll_to_estimated_offset(&self, offset: Pixels) {
        let mut state = self.0.borrow_mut();
        let count = state.heights.len();
        if count == 0 {
            return;
        }
        let (height, known) = state.total();
        let avg = state.average(height, known as usize);
        // The first row whose bottom would pass `offset`, else the last row (the walk in
        // `ListState` takes the same row).
        let (mut lo, mut hi) = (0, count - 1);
        while lo < hi {
            let mid = (lo + hi) / 2;
            if state.estimated_bottom(mid, avg) <= offset {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        let top = state.estimated_top(lo, avg);
        let into = (offset - top).clamp(px(0.), state.row_height(lo, avg));
        state.top = Some(ListOffset {
            item_ix: lo,
            offset_in_item: into,
        });
        state.pending = None;
    }

    /// The scrollbar was dragged to `point` (`ListState::set_offset_from_scrollbar`).
    pub fn set_offset_from_scrollbar(&self, point: Point<Pixels>) {
        let mut state = self.0.borrow_mut();
        let (content, _) = state.total();
        let scroll_max = (content - state.viewport.size.height).max(px(0.));
        let y = (-point.y).max(px(0.)).min(scroll_max);
        state.top = Some(state.at_y(y));
        state.pending = None;
    }

    /// The largest offset the measured content allows (`ListState::max_offset_for_scrollbar`).
    pub fn max_offset_for_scrollbar(&self) -> Point<Pixels> {
        let state = self.0.borrow();
        let (content, _) = state.total();
        point(px(0.), (content - state.viewport.size.height).max(px(0.)))
    }

    /// The current offset as the scrollbar sees it (`ListState::scroll_px_offset_for_scrollbar`).
    pub fn scroll_px_offset_for_scrollbar(&self) -> Point<Pixels> {
        point(px(0.), -self.scroll_top_px())
    }
}

impl PageInner {
    fn prefix(&self, end: usize) -> Sum {
        let end = end.min(self.heights.len());
        let mut sum = px(0.);
        let mut known = 0;
        let mut i = end;
        while i > 0 {
            sum += self.sums[i].0;
            known += self.sums[i].1;
            i -= i.isolate_lowest_one();
        }
        (sum, known)
    }

    fn total(&self) -> Sum {
        self.prefix(self.heights.len())
    }

    fn add(&mut self, ix: usize, height: Pixels, known: i32) {
        let mut i = ix + 1;
        while i < self.sums.len() {
            self.sums[i].0 += height;
            self.sums[i].1 = (self.sums[i].1 as i32 + known) as u32;
            i += i.isolate_lowest_one();
        }
    }

    /// Sets a row's height, or forgets it when `height` is `None`.
    fn set_height(&mut self, ix: usize, height: Option<Pixels>) {
        if ix >= self.heights.len() {
            return;
        }
        let was = u32::from(self.known[ix]);
        let now = u32::from(height.is_some());
        let old = self.heights[ix];
        let new = height.unwrap_or_default();
        self.add(ix, new - old, now as i32 - was as i32);
        self.measured -= was as usize;
        self.measured += now as usize;
        self.heights[ix] = new;
        self.known[ix] = height.is_some();
    }

    /// Forgets every height: the rows measure again at a new width or after a remeasure.
    fn forget(&mut self) {
        self.heights.fill(px(0.));
        self.known.fill(false);
        self.measured = 0;
        self.rebuild();
    }

    /// Rebuilds the Fenwick tree from the row heights (the row count moved), in O(n).
    fn rebuild(&mut self) {
        let n = self.heights.len();
        self.sums.clear();
        self.sums.resize(n + 1, (px(0.), 0));
        self.measured = 0;
        for ix in 0..n {
            let known = u32::from(self.known[ix]);
            self.measured += known as usize;
            self.sums[ix + 1] = (if known == 1 { self.heights[ix] } else { px(0.) }, known);
        }
        for i in 1..=n {
            let node = self.sums[i];
            let j = i + i.isolate_lowest_one();
            if j <= n {
                self.sums[j].0 += node.0;
                self.sums[j].1 += node.1;
            }
        }
    }

    fn average(&self, height: Pixels, known: usize) -> Pixels {
        if known == 0 {
            px(24.)
        } else {
            px(f32::from(height) / known as f32)
        }
    }

    fn row_height(&self, ix: usize, avg: Pixels) -> Pixels {
        if self.known.get(ix).copied().unwrap_or(false) {
            self.heights[ix]
        } else {
            avg
        }
    }

    fn estimated_top(&self, ix: usize, avg: Pixels) -> Pixels {
        let (height, known) = self.prefix(ix);
        height + avg * (ix - known as usize) as f32
    }

    fn estimated_bottom(&self, ix: usize, avg: Pixels) -> Pixels {
        self.estimated_top(ix, avg) + self.row_height(ix, avg)
    }

    /// The row at `y`, measured heights only, with the offset into it; a `y` past the content
    /// is the page's end (`ListState::list_offset_at_y` and its seek past the end).
    fn at_y(&self, y: Pixels) -> ListOffset {
        let y = y.max(px(0.));
        let count = self.heights.len();
        // The number of row boundaries at or below `y`: the largest prefix at or below it
        // (Bias::Right, so rows of no height at `y` are stepped over).
        let mut idx = 0;
        let mut sum = px(0.);
        if count > 0 {
            let mut step = 1 << (usize::BITS - 1 - count.leading_zeros());
            while step > 0 {
                let next = idx + step;
                if next <= count && sum + self.sums[next].0 <= y {
                    idx = next;
                    sum += self.sums[next].0;
                }
                step >>= 1;
            }
        }
        ListOffset {
            item_ix: idx,
            offset_in_item: y - sum,
        }
    }

    /// A wheel step (`ListState::scroll`), applied from the offset the frame was laid out at.
    /// Whether the page moved, or `None` for a step with no vertical part.
    fn scroll(&mut self, from: ListOffset, height: Pixels, dy: Pixels) -> Option<bool> {
        if dy == px(0.) {
            return None;
        }
        let start = self.prefix(from.item_ix).0 + from.offset_in_item;
        let (content, _) = self.total();
        let scroll_max = (content - height).max(px(0.));
        let y = (start - dy).max(px(0.)).min(scroll_max);
        self.top = Some(self.at_y(y));
        self.pending = None;
        // More than the rounding of a row's prefix sum.
        Some((y - start).abs() > px(0.01))
    }

    /// One page step: the viewport height less two body lines, so the last line read stays
    /// on screen as the first of the next page (paper-mode spec section 1). Half the viewport
    /// on a page too short for that.
    fn page_step(&self) -> Pixels {
        let h = self.viewport.size.height;
        if h <= px(0.) {
            return px(0.);
        }
        let step = h - self.body_line * 2.;
        if step <= px(0.) { h / 2. } else { step }
    }

    /// Steps one page in `dir` (+1 forward, -1 back), clamped to the note's ends; true when
    /// the view moved.
    fn step_page(&mut self, dir: i32) -> bool {
        let step = self.page_step();
        if step <= px(0.) || dir == 0 {
            return false;
        }
        let top = self.top.unwrap_or_default();
        let y = self.prefix(top.item_ix).0 + top.offset_in_item;
        let (content, _) = self.total();
        let max = (content - self.viewport.size.height).max(px(0.));
        let ny = (y + step * dir as f32).clamp(px(0.), max);
        if ny == y {
            return false;
        }
        self.top = Some(self.at_y(ny));
        self.pending = None;
        true
    }

    /// Lands the view on a page boundary (a scrollbar drag's end, in Paper mode).
    fn snap_page(&mut self) {
        let step = self.page_step();
        if step <= px(0.) {
            return;
        }
        let top = self.top.unwrap_or_default();
        let y = self.prefix(top.item_ix).0 + top.offset_in_item;
        let (content, _) = self.total();
        let max = (content - self.viewport.size.height).max(px(0.));
        let ny = (step * (f32::from(y) / f32::from(step)).round()).clamp(px(0.), max);
        self.top = Some(self.at_y(ny));
        self.pending = None;
    }

    /// One scroll event under Paper mode's paged scrolling (spec section 1): the page never
    /// follows a wheel notch or a finger; a gesture turns one page. Wheel and trackpad deltas
    /// add up to 40 px, then the rest of the gesture is ignored until 150 ms pass with no
    /// wheel event. A touch pan adds up while the finger is down and turns one page on
    /// release past 48 px, with no fling. True when the view stepped.
    fn paged_scroll(&mut self, event: &ScrollEvent, now: Instant) -> bool {
        const GESTURE_GAP: Duration = Duration::from_millis(150);
        const WHEEL_PX: f32 = 40.;
        const SWIPE_PX: f32 = 48.;
        let dy = f32::from(event.delta.pixel_delta(px(20.)).y);
        if event.source == ScrollSource::Touch {
            return match event.touch_phase {
                TouchPhase::Cancelled => {
                    self.touch_accum = 0.;
                    self.touch_done = true;
                    false
                }
                TouchPhase::Started => {
                    self.touch_accum = 0.;
                    self.touch_done = false;
                    false
                }
                TouchPhase::Ended if !self.touch_done => {
                    let acc = self.touch_accum;
                    self.touch_accum = 0.;
                    self.touch_done = true;
                    // dy<0 is a forward (upward) swipe: the next page.
                    if acc.abs() >= SWIPE_PX {
                        self.step_page(if acc < 0. { 1 } else { -1 })
                    } else {
                        false
                    }
                }
                _ => {
                    if !self.touch_done {
                        self.touch_accum += dy;
                    }
                    false
                }
            };
        }
        if self.wheel_ignore_until.is_some_and(|u| now < u) {
            self.wheel_ignore_until = Some(now + GESTURE_GAP);
            self.wheel_at = Some(now);
            return false;
        }
        if self
            .wheel_at
            .is_some_and(|t| now.duration_since(t) >= GESTURE_GAP)
        {
            self.wheel_accum = 0.;
        }
        self.wheel_at = Some(now);
        self.wheel_accum += dy;
        if self.wheel_accum.abs() >= WHEEL_PX {
            let dir = if self.wheel_accum < 0. { 1 } else { -1 };
            self.wheel_accum = 0.;
            self.wheel_ignore_until = Some(now + GESTURE_GAP);
            self.step_page(dir)
        } else {
            false
        }
    }
}

/// The page element: the visible rows of the note, positioned here.
pub struct NotePageElement {
    state: PageState,
    render_item: Box<dyn FnMut(usize, &mut Window, &mut App) -> AnyElement + 'static>,
    /// Phase 4: decorations the page hosts itself at a row's origin (fold buttons, and the
    /// rest of the row-anchored set as they move here), as `(offset, size, element)`.
    decorations: Box<dyn FnMut(usize, &mut Window, &mut App) -> Vec<Decoration> + 'static>,
    style: StyleRefinement,
}

/// The visible rows a prepaint built, for the paint pass.
pub struct PagePrepaint {
    hitbox: Hitbox,
    items: Vec<AnyElement>,
    decorations: Vec<AnyElement>,
}

/// A decoration the page element hosts itself at a row (phase 4).
pub enum Decoration {
    /// At the row's origin plus `offset`, laid out with a definite `size`.
    At {
        offset: Point<Pixels>,
        size: Size<Pixels>,
        /// The row's own paint shift (a held text drag moves the rows after its gap).
        shift: Pixels,
        el: AnyElement,
    },
    /// A list mark: its natural size, centred on the block's first line, at the row's left
    /// edge (the right edge for a right-to-left line). The row keeps an invisible copy so the
    /// text starts at the same place.
    LineMark {
        /// Insets from the row's left and right edges (the text column's margins): a
        /// left-reading mark starts at `left`, a right-reading one ends at `width - right`.
        left: Pixels,
        right: Pixels,
        /// The row's collapsed margin above the block: the first line starts this far
        /// below the row top, and the mark centres on it.
        gap: Pixels,
        rtl: bool,
        line_height: Pixels,
        /// The mark's flex margin on the text side: the row's spacer is this wider than the
        /// mark's measured box, so the text starts at the same place without a margin.
        trailing: Pixels,
        /// The row's own paint shift (see [`Decoration::At`]).
        shift: Pixels,
        el: AnyElement,
    },
}

/// Builds the note page element.
pub fn note_page(
    state: PageState,
    render_item: impl FnMut(usize, &mut Window, &mut App) -> AnyElement + 'static,
    decorations: impl FnMut(usize, &mut Window, &mut App) -> Vec<Decoration> + 'static,
) -> NotePageElement {
    NotePageElement {
        state,
        render_item: Box::new(render_item),
        decorations: Box::new(decorations),
        style: StyleRefinement::default(),
    }
}

impl Styled for NotePageElement {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

/// The space a row is laid out in: the page's width, as tall as it needs.
fn row_space(width: Pixels) -> Size<AvailableSpace> {
    size(AvailableSpace::Definite(width), AvailableSpace::MinContent)
}

impl NotePageElement {
    /// Row `ix`'s height at `width`, measuring it when it is not known.
    fn height_of(&mut self, ix: usize, width: Pixels, window: &mut Window, cx: &mut App) -> Pixels {
        // The borrow ends before measuring, which needs `borrow_mut`.
        let known = self.state.0.borrow().known(ix);
        if let Some(h) = known {
            return h;
        }
        let mut el = (self.render_item)(ix, window, cx);
        let size = el.layout_as_root(row_space(width), window, cx);
        self.state.0.borrow_mut().set_height(ix, Some(size.height));
        size.height
    }
}

impl Element for NotePageElement {
    type RequestLayoutState = ();
    type PrepaintState = PagePrepaint;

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
        // The page is as big as the room it is given (`size_full`): its content never grows it,
        // it scrolls inside it.
        let mut style = Style::default();
        style.overflow.y = Overflow::Scroll;
        style.refine(&self.style);
        let layout_id = window.with_text_style(style.text_style().cloned(), |window| {
            window.request_layout(style, None, cx)
        });
        (layout_id, ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let width = bounds.size.width;
        let height = bounds.size.height;
        let state = self.state.clone();
        state.0.borrow_mut().begin(width);
        let count = state.item_count();
        let overdraw = state.0.borrow().overdraw;
        if count == 0 || height <= px(0.) {
            let top = state.logical_scroll_top();
            state.0.borrow_mut().end(top, bounds);
            return PagePrepaint {
                hitbox: window.insert_hitbox(bounds, HitboxBehavior::Normal),
                items: vec![],
                decorations: vec![],
            };
        }

        // A reopened note that fits opens at its top. Measuring stops once a screenful is
        // passed, so a long note costs no more than its first frame at the top would.
        if std::mem::take(&mut state.0.borrow_mut().reopening) {
            let mut used = px(0.);
            let mut ix = 0;
            while ix + 1 < count && used <= height {
                used += self.height_of(ix, width, window, cx);
                ix += 1;
            }
            if used <= height {
                let mut inner = state.0.borrow_mut();
                inner.top = None;
                inner.pending = None;
            }
        }

        let mut top = state.logical_scroll_top();
        let mut pending = state.0.borrow().pending;

        // A page key's step, through rows that may never have been on screen. The end is held
        // below, where the page fills from the rows above.
        let step = std::mem::take(&mut state.0.borrow_mut().step);
        if step != px(0.) {
            let mut ix = top.item_ix.min(count);
            let mut y = top.offset_in_item + step;
            while y < px(0.) && ix > 0 {
                ix -= 1;
                y += self.height_of(ix, width, window, cx);
            }
            while ix < count {
                let h = self.height_of(ix, width, window, cx);
                if y < h {
                    break;
                }
                y -= h;
                ix += 1;
            }
            top = ListOffset {
                item_ix: ix,
                offset_in_item: y.max(px(0.)),
            };
            pending = None;
        }

        let keep = state.0.borrow_mut().keep.take();
        if let Some((mut row, mut into)) = keep {
            while row < count {
                let h = self.height_of(row, width, window, cx);
                if into < h {
                    break;
                }
                into -= h;
                row += 1;
            }
            if top.item_ix > row || (top.item_ix == row && top.offset_in_item > into) {
                top = ListOffset {
                    item_ix: row,
                    offset_in_item: into,
                };
            }
        }

        // Measure the rows just above the page's top, so scrolling back up finds their heights
        // ready (the List measured its leading overdraw the same way).
        {
            let mut lead = top.offset_in_item;
            let mut ix = top.item_ix.min(count);
            while lead < overdraw && ix > 0 {
                ix -= 1;
                lead += self.height_of(ix, width, window, cx);
            }
        }

        // The rows in and below the viewport, down to the overdraw. A visible row's
        // decorations are built and measured first, so a root list item's row can reserve the
        // mark column with a plain spacer (no second mark element, no shaping in the row).
        let mut rendered = px(0.);
        let mut offset = top.offset_in_item;
        let mut items: VecDeque<(AnyElement, Vec<(AnyElement, Point<Pixels>)>)> = VecDeque::new();
        let start = top.item_ix.min(count);
        let mut ix = start;
        while ix < count {
            let visible = rendered - offset;
            if visible >= height + overdraw {
                break;
            }
            let known = state.0.borrow().known(ix);
            let show = visible < height;
            let mut decs: Vec<(AnyElement, Point<Pixels>)> = vec![];
            let mut mark_width = None;
            if show {
                for dec in (self.decorations)(ix, window, cx) {
                    match dec {
                        Decoration::At {
                            offset,
                            size,
                            shift,
                            mut el,
                        } => {
                            el.layout_as_root(
                                gpui::size(
                                    AvailableSpace::Definite(size.width),
                                    AvailableSpace::Definite(size.height),
                                ),
                                window,
                                cx,
                            );
                            decs.push((el, point(offset.x, offset.y + shift)));
                        }
                        Decoration::LineMark {
                            left,
                            right,
                            gap,
                            rtl,
                            line_height,
                            trailing,
                            shift,
                            mut el,
                        } => {
                            let measured = el.layout_as_root(
                                gpui::size(AvailableSpace::MinContent, AvailableSpace::MinContent),
                                window,
                                cx,
                            );
                            mark_width = Some(measured.width + trailing);
                            let x = if rtl {
                                (width - right - measured.width).max(px(0.))
                            } else {
                                left
                            };
                            let y = gap + ((line_height - measured.height) / 2.).max(px(0.));
                            decs.push((el, point(x, y + shift)));
                        }
                    }
                }
            }
            state.set_mark_width(mark_width);
            let h = match known {
                Some(h) if !show => h,
                _ => {
                    let mut el = (self.render_item)(ix, window, cx);
                    let size = el.layout_as_root(row_space(width), window, cx);
                    state.0.borrow_mut().set_height(ix, Some(size.height));
                    if ix == start
                        && let Some(p) = pending.take()
                    {
                        offset = pending_offset(p, size.height);
                        top.offset_in_item = offset;
                    }
                    if show {
                        items.push_back((el, decs));
                    }
                    size.height
                }
            };
            rendered += h;
            ix += 1;
        }
        state.set_mark_width(None);

        // Fewer rows than the page is tall: fill it from the rows above (the page's end, or
        // the first frame after a jump).
        if rendered - offset < height {
            let mut first = start;
            while rendered < height {
                let Some(prev) = first.checked_sub(1) else {
                    break;
                };
                first = prev;
                let mut decs = vec![];
                let mut mark_width = None;
                for dec in (self.decorations)(first, window, cx) {
                    match dec {
                        Decoration::At {
                            offset,
                            size,
                            shift,
                            mut el,
                        } => {
                            el.layout_as_root(
                                gpui::size(
                                    AvailableSpace::Definite(size.width),
                                    AvailableSpace::Definite(size.height),
                                ),
                                window,
                                cx,
                            );
                            decs.push((el, point(offset.x, offset.y + shift)));
                        }
                        Decoration::LineMark {
                            left,
                            right,
                            gap,
                            rtl,
                            line_height,
                            trailing,
                            shift,
                            mut el,
                        } => {
                            let measured = el.layout_as_root(
                                gpui::size(AvailableSpace::MinContent, AvailableSpace::MinContent),
                                window,
                                cx,
                            );
                            mark_width = Some(measured.width + trailing);
                            let x = if rtl {
                                (width - right - measured.width).max(px(0.))
                            } else {
                                left
                            };
                            let y = gap + ((line_height - measured.height) / 2.).max(px(0.));
                            decs.push((el, point(x, y + shift)));
                        }
                    }
                }
                state.set_mark_width(mark_width);
                let mut el = (self.render_item)(first, window, cx);
                let size = el.layout_as_root(row_space(width), window, cx);
                state.0.borrow_mut().set_height(first, Some(size.height));
                rendered += size.height;
                items.push_front((el, decs));
            }
            offset = (rendered - height).max(px(0.));
            top = ListOffset {
                item_ix: first,
                offset_in_item: offset,
            };
        }

        state.0.borrow_mut().end(top, bounds);
        let origin = point(bounds.left(), bounds.top() - offset);
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        let mask = ContentMask { bounds };
        let mut at = origin;
        let mut rows = Vec::new();
        let mut decorations = Vec::new();
        for ((el, decs), ix) in items.into_iter().zip(top.item_ix..) {
            let mut el = el;
            window.with_content_mask(Some(mask), |window| {
                el.prepaint_at(at, window, cx);
            });
            for (mut dec, offset) in decs {
                window.with_content_mask(Some(mask), |window| {
                    dec.prepaint_at(at + offset, window, cx);
                });
                decorations.push(dec);
            }
            rows.push(el);
            at.y += state.0.borrow().heights[ix];
        }
        PagePrepaint {
            hitbox,
            items: rows,
            decorations,
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let state = self.state.clone();
        let current_view = window.current_view();
        let height = bounds.size.height;
        // The offset this frame was laid out at: every wheel event in the frame is applied
        // from it, as the List did (one frame of scrolling, not a sum of the frame's events).
        let from = state.logical_scroll_top();
        let hitbox_id = prepaint.hitbox.id;
        let mut accumulated = ScrollDelta::default();
        // Registered before the rows paint: a nested scroller (a table, an unwrapped code
        // block) handles the wheel in its own paint and stops it here.
        window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
            if phase == DispatchPhase::Bubble && hitbox_id.should_handle_scroll(window) {
                if crate::design::paper::paged() {
                    // A turned page never follows a fling, so a touch has nothing to catch.
                    window.report_scroll(false);
                    if state
                        .0
                        .borrow_mut()
                        .paged_scroll(event, crate::clock::now())
                    {
                        cx.notify(current_view);
                    }
                } else {
                    accumulated = accumulated.coalesce(event.delta);
                    let delta = accumulated.pixel_delta(px(20.));
                    if let Some(moved) = state.0.borrow_mut().scroll(from, height, delta.y) {
                        window.report_scroll(moved);
                        cx.notify(current_view);
                    }
                }
            }
        });

        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            for el in &mut prepaint.items {
                el.paint(window, cx);
            }
            // Above the rows: the fold handler sits left of the text but its tooltip and
            // hover state layer with the page's children.
            for el in &mut prepaint.decorations {
                el.paint(window, cx);
            }
        });
    }
}

impl PageInner {
    /// Starts a frame at `width`: rows measured at another width are measured again.
    fn begin(&mut self, width: Pixels) {
        if self.width != Some(width) {
            self.width = Some(width);
            self.forget();
        }
    }

    fn end(&mut self, top: ListOffset, bounds: Bounds<Pixels>) {
        self.top = Some(top);
        self.drawn = Some(top);
        self.viewport = bounds;
        self.pending = None;
    }

    fn known(&self, ix: usize) -> Option<Pixels> {
        self.known
            .get(ix)
            .copied()
            .unwrap_or(false)
            .then(|| self.heights[ix])
    }
}

#[cfg(test)]
mod tests {
    // `gpui::*` re-exports its own `test` attribute, which a glob here would shadow the built-in
    // one with; import what the tests use instead.
    use super::{PageState, Pending, pending_offset};
    use gpui::{Bounds, ListOffset, point, px, size};

    fn page(heights: &[f32]) -> PageState {
        let state = PageState::new();
        state.splice(0..0, heights.len());
        state.0.borrow_mut().begin(px(600.));
        for (ix, h) in heights.iter().enumerate() {
            state.0.borrow_mut().set_height(ix, Some(px(*h)));
        }
        state
    }

    fn top(state: &PageState) -> (usize, f32) {
        let top = state.logical_scroll_top();
        (top.item_ix, f32::from(top.offset_in_item))
    }

    #[test]
    fn a_scroll_lands_on_the_row_it_passes() {
        let state = page(&[100., 100., 100., 100.]);
        state.scroll_by(px(50.));
        assert_eq!(top(&state), (0, 50.));
        state.scroll_by(px(50.));
        assert_eq!(top(&state), (1, 0.));
        // Past the last row, the page is its end (as `ListState` seeked past it).
        state.scroll_by(px(375.));
        assert_eq!(top(&state), (4, 75.));
        assert_eq!(state.scroll_top_px(), px(475.));
        // The top holds.
        state.scroll_by(px(-500.));
        assert_eq!(top(&state), (0, 0.));
    }

    #[test]
    fn a_step_past_the_end_says_the_page_did_not_move() {
        let state = page(&[400., 400.]);
        let mut inner = state.0.borrow_mut();
        let mut step = |dy: f32| {
            let from = inner.top.unwrap_or_default();
            inner.scroll(from, px(600.), px(dy))
        };
        assert_eq!(step(-50.), Some(true));
        assert_eq!(step(-500.), Some(true), "the last step reaches the end");
        assert_eq!(step(-10.), Some(false));
        assert_eq!(step(0.), None, "a sideways step is not the page's");
        assert_eq!(step(30.), Some(true));
    }

    #[test]
    fn a_scroll_to_a_row_keeps_the_offset_into_it() {
        let state = page(&[100., 50., 100.]);
        state.scroll_to(ListOffset {
            item_ix: 2,
            offset_in_item: px(20.),
        });
        assert_eq!(top(&state), (2, 20.));
        assert_eq!(state.scroll_top_px(), px(170.));
        // Past the last row the page is its end.
        state.scroll_to(ListOffset {
            item_ix: 9,
            offset_in_item: px(30.),
        });
        assert_eq!(top(&state), (3, 0.));
    }

    #[test]
    fn a_splice_keeps_the_row_at_the_top() {
        let state = page(&[100., 100., 100.]);
        state.scroll_to(ListOffset {
            item_ix: 2,
            offset_in_item: px(10.),
        });
        // A row above changes height: the top row stays, and the page follows its new height.
        state.splice(0..1, 1);
        assert_eq!(top(&state), (2, 10.));
        state.0.borrow_mut().set_height(0, Some(px(300.)));
        assert_eq!(state.scroll_top_px(), px(410.));
        // Rows above are inserted: the top row moves with them.
        state.splice(0..0, 2);
        assert_eq!(top(&state), (4, 10.));
        // The top row itself is replaced: the page goes to its first row.
        state.splice(4..5, 1);
        assert_eq!(top(&state), (4, 0.));
    }

    /// Forgetting a row lowers the measured count the estimate uses, and measuring it again
    /// raises it: the two must stay in step with the row count (a stale count underflowed).
    #[test]
    fn forgetting_and_measuring_a_row_keeps_the_estimate_in_step() {
        let state = page(&[100., 100., 100.]);
        state.splice(0..1, 1);
        state.0.borrow_mut().set_height(0, Some(px(50.)));
        let (_, content, _) = state.estimated_scroll_metrics();
        assert_eq!(content, px(250.));
        for _ in 0..5 {
            state.splice(0..1, 1);
            state.0.borrow_mut().set_height(0, Some(px(40.)));
        }
        let (_, content, _) = state.estimated_scroll_metrics();
        assert_eq!(content, px(240.));
    }

    #[test]
    fn the_scrollbar_estimate_counts_unknown_rows_at_the_average() {
        let state = PageState::new();
        state.splice(0..0, 10);
        state.0.borrow_mut().begin(px(600.));
        for (ix, h) in [100., 200.].into_iter().enumerate() {
            state.0.borrow_mut().set_height(ix, Some(px(h)));
        }
        // 300 measured in two rows, so an unknown row counts 150.
        state.scroll_to(ListOffset {
            item_ix: 4,
            offset_in_item: px(0.),
        });
        let (offset, content, view) = state.estimated_scroll_metrics();
        assert_eq!(f32::from(offset), 300. + 150. * 2.);
        assert_eq!(f32::from(content), 300. + 150. * 8.);
        assert_eq!(f32::from(view), 0.);
        // Aiming by the estimate lands on the row the estimate puts there.
        state.scroll_to_estimated_offset(px(750.));
        assert_eq!(top(&state), (5, 0.));
        state.scroll_to_estimated_offset(px(940.));
        assert_eq!(top(&state), (6, 40.));
    }

    #[test]
    fn the_scrollbar_metrics_match_the_measured_rows() {
        let state = page(&[100., 100., 100., 100.]);
        state.0.borrow_mut().viewport =
            Bounds::new(point(px(0.), px(0.)), size(px(600.), px(300.)));
        assert_eq!(state.max_offset_for_scrollbar().y, px(100.));
        state.scroll_to(ListOffset {
            item_ix: 1,
            offset_in_item: px(50.),
        });
        assert_eq!(state.scroll_px_offset_for_scrollbar().y, px(-150.));
        state.set_offset_from_scrollbar(point(px(0.), px(-80.)));
        assert_eq!(top(&state), (0, 80.));
        // Past the end the drag stops at it.
        state.set_offset_from_scrollbar(point(px(0.), px(-800.)));
        assert_eq!(top(&state), (1, 0.));
    }

    #[test]
    fn the_scrollbar_drag_lands_the_page_at_the_thumb() {
        let state = PageState::new();
        state.splice(0..0, 10);
        state.0.borrow_mut().begin(px(600.));
        for ix in 0..10 {
            state.0.borrow_mut().set_height(ix, Some(px(400.)));
        }
        state.0.borrow_mut().viewport =
            Bounds::new(point(px(0.), px(0.)), size(px(600.), px(300.)));
        let (_, content, view) = state.estimated_scroll_metrics();
        let travel = content - view;
        // A thumb at f aims the page at f of the way through it (`scrollbar::aim`).
        for f in [0., 0.25, 0.5, 0.75, 1.] {
            let aim = if f >= 1. { travel } else { travel * f };
            state.set_offset_from_scrollbar(point(px(0.), -aim));
            let (offset, ..) = state.estimated_scroll_metrics();
            assert!((offset - aim).abs() <= px(1.), "{f}: {offset:?} vs {aim:?}");
        }
    }

    #[test]
    fn a_remeasure_keeps_the_tops_share_of_its_row() {
        let state = page(&[100., 200.]);
        state.scroll_to(ListOffset {
            item_ix: 1,
            offset_in_item: px(50.),
        });
        state.remeasure();
        assert_eq!(state.0.borrow().pending, Some(Pending::Share(0.25)));
        // The share is 25% of whatever the row measures next; an absolute offset is capped
        // by the row it is in.
        assert_eq!(pending_offset(Pending::Share(0.25), px(400.)), px(100.));
        assert_eq!(pending_offset(Pending::Absolute(px(50.)), px(20.)), px(20.));
    }

    /// Twenty 100px rows through a 300px viewport, body lines 25px: a page step is 250px.
    fn paged_page() -> PageState {
        let state = page(&[100f32; 20]);
        {
            let mut inner = state.0.borrow_mut();
            inner.viewport = Bounds::new(point(px(0.), px(0.)), size(px(600.), px(300.)));
            inner.body_line = px(25.);
        }
        state
    }
    fn scroll_event(
        dy: f32,
        source: gpui::ScrollSource,
        phase: gpui::TouchPhase,
    ) -> gpui::ScrollEvent {
        gpui::ScrollEvent {
            position: point(px(0.), px(0.)),
            delta: gpui::ScrollDelta::Pixels(point(px(0.), px(dy))),
            modifiers: gpui::Modifiers::none(),
            touch_phase: phase,
            source,
        }
    }

    #[test]
    fn a_page_step_is_the_viewport_less_two_lines_and_clamps() {
        let state = paged_page();
        state.page_step(1);
        assert_eq!(state.scroll_top_px(), px(250.));
        state.page_step(1);
        assert_eq!(state.scroll_top_px(), px(500.));
        state.page_step(-1);
        assert_eq!(state.scroll_top_px(), px(250.));
        // The last page clamps to the note's end (2000 of rows, 300 seen: 1700).
        state.page_step(1);
        state.page_step(1);
        state.page_step(1);
        state.page_step(1);
        state.page_step(1);
        state.page_step(1);
        state.page_step(1);
        assert_eq!(state.scroll_top_px(), px(1700.));
        state.page_step(1);
        assert_eq!(
            state.scroll_top_px(),
            px(1700.),
            "a step past the end moved"
        );
        state.scroll_to(ListOffset::default());
        state.page_step(-1);
        assert_eq!(
            state.scroll_top_px(),
            px(0.),
            "a step before the start moved"
        );
    }

    #[test]
    fn snap_to_page_lands_on_a_boundary() {
        let state = paged_page();
        state.scroll_by(px(300.));
        state.snap_to_page();
        assert_eq!(state.scroll_top_px(), px(250.));
        state.scroll_by(px(200.));
        state.snap_to_page();
        assert_eq!(state.scroll_top_px(), px(500.));
    }

    #[test]
    fn the_wheel_accumulator_steps_once_per_gesture() {
        use gpui::{ScrollSource, TouchPhase};
        use std::time::Duration;
        let state = paged_page();
        let t0 = crate::clock::now();
        let wheel = |dy: f32, at: web_time::Instant| {
            state.0.borrow_mut().paged_scroll(
                &scroll_event(dy, ScrollSource::Pointer, TouchPhase::Moved),
                at,
            )
        };
        assert!(!wheel(-39., t0), "39px stepped");
        assert_eq!(state.scroll_top_px(), px(0.));
        assert!(wheel(-1., t0), "40px did not step");
        assert_eq!(state.scroll_top_px(), px(250.));
        // The rest of the gesture is ignored, however large.
        assert!(!wheel(-400., t0 + Duration::from_millis(10)));
        assert_eq!(state.scroll_top_px(), px(250.));
        // 150 ms still ends the gesture (the -400 renewed the still window to +160 ms):
        // a fresh accumulation steps again.
        assert!(!wheel(-30., t0 + Duration::from_millis(200)));
        assert!(
            wheel(-20., t0 + Duration::from_millis(210)),
            "the second gesture did not step"
        );
        assert_eq!(state.scroll_top_px(), px(500.));
        // And back up.
        assert!(wheel(50., t0 + Duration::from_millis(500)));
        assert_eq!(state.scroll_top_px(), px(250.));
    }

    #[test]
    fn a_touch_swipe_turns_one_page_on_release_and_never_flings() {
        use gpui::{ScrollSource, TouchPhase};
        let state = paged_page();
        let t0 = crate::clock::now();
        let touch = |dy: f32, phase: TouchPhase| {
            state
                .0
                .borrow_mut()
                .paged_scroll(&scroll_event(dy, ScrollSource::Touch, phase), t0)
        };
        assert!(!touch(0., TouchPhase::Started));
        assert!(!touch(-30., TouchPhase::Moved));
        assert!(!touch(-30., TouchPhase::Moved));
        assert_eq!(
            state.scroll_top_px(),
            px(0.),
            "the page followed the finger"
        );
        assert!(
            touch(0., TouchPhase::Ended),
            "the release did not turn the page"
        );
        assert_eq!(state.scroll_top_px(), px(250.));
        // The fling steps after the finger lifts move nothing.
        assert!(!touch(-200., TouchPhase::Moved));
        assert_eq!(state.scroll_top_px(), px(250.));
        // A short swipe turns nothing.
        assert!(!touch(0., TouchPhase::Started));
        assert!(!touch(-20., TouchPhase::Moved));
        assert!(!touch(0., TouchPhase::Ended));
        assert_eq!(state.scroll_top_px(), px(250.));
        // A cancelled pan commits nothing.
        assert!(!touch(0., TouchPhase::Started));
        assert!(!touch(-100., TouchPhase::Moved));
        assert!(!touch(0., TouchPhase::Cancelled));
        assert!(!touch(0., TouchPhase::Ended));
        assert_eq!(state.scroll_top_px(), px(250.));
        // A downward swipe turns back.
        assert!(!touch(0., TouchPhase::Started));
        assert!(!touch(60., TouchPhase::Moved));
        assert!(touch(0., TouchPhase::Ended));
        assert_eq!(state.scroll_top_px(), px(0.));
    }
}
