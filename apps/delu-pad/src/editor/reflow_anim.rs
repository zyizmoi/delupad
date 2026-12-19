//! Animated re-wrap: when the text column's width or place changes — the sidebar's room lands,
//! a window or panel is resized or rotated, Android split-screen, focus mode, the margin
//! appears, a breakpoint — the new wrap is laid out once and every word is painted where it was
//! last painted, then glides to its new place. Rows after a paragraph whose height changed are
//! painted moved by that change, and the margin cards read the same shifts, so they follow
//! their paragraph.
//!
//! One coordinate space per change. A word's leg runs from its last painted place to its laid
//! place in the new layout, with the column's move folded into the leg's x once (never also
//! applied at the row level). A block's vertical leg is computed from this change's height
//! deltas alone: each registered block stores `(rows now - rows before this change) * line
//! height`, and a block's start is its current painted offset minus the deltas above it — no
//! reference width or accumulated push survives from an earlier glide to mix layout pairs.
//!
//! Paint only. The layout is GPUI's new one; [`text_reflow`] gives each unit's old and new place
//! from the already-shaped unwrapped line (no shaping here), and the text element paints its rows
//! with the per-unit offset table the text drag already uses ([`ReflowPaint`]). The glide is a
//! closed-form critically damped spring of [`glide`]'s length: it ends on time, never overshoots,
//! and a width that changes again carries the painted place and the velocity into the next leg.
//!
//! Nothing runs at rest: a paragraph is registered only on a frame whose width or column moved,
//! the editor asks for frames only while a leg moves, and the tables are dropped the frame the
//! glide lands. Paragraphs over [`MAX_UNITS`] and all but [`MAX_BLOCKS`] visible paragraphs snap.
/// A width that keeps changing — a window live-resize, a sidebar or panel drag, a rotation —
/// is debounced: the first change glides, a further change inside [`STREAM_WINDOW`] cancels
/// the glide and the wrap paints live at each new width until the width lies still again
/// (then nothing more: the live layout is the settled one). Restarting a glide per frame is
/// what made the text glitch under the hand.
use gpui::{
    AnyElement, App, Bounds, Element, ElementId, GlobalElementId, InspectorElementId, IntoElement,
    LayoutId, Pixels, Point, Window, point, px,
};
use rustc_hash::FxHashMap;
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;
use web_time::Instant;

use super::text::{GlyphPaint, ReflowPaint, UnitShift};
use super::text_reflow;
use crate::design::motion;
use crate::model::BlockId;

/// Units (a word with its spaces) in one paragraph that may glide; past it the paragraph snaps.
/// Prose runs about nine units a line, so this is a column of text a screen tall.
pub(crate) const MAX_UNITS: usize = 480;
/// Paragraphs that may glide at once: the visible rows of a few screens, never the whole note.
const MAX_BLOCKS: usize = 240;

/// How still the width must lie before a change glides again. A further change inside it
/// opens a stream: while the stream lasts the wrap paints live at the new width with no
/// glide, so a drag or resize tracks the hand instead of restarting a glide per frame.
/// The first change of a burst still glides; the second cancels it into the snap, and
/// nothing more happens when the stream settles — the live layout is the settled one.
const STREAM_WINDOW: Duration = Duration::from_millis(150);

/// The glide's length at each level. Off has none; Gentle is shorter and still has no overshoot.
pub(crate) fn glide() -> Duration {
    if !motion::reflow_animates() {
        return Duration::ZERO;
    }
    match motion::level() {
        motion::Level::Off => Duration::ZERO,
        motion::Level::Gentle => Duration::from_millis(110),
        _ => Duration::from_millis(160),
    }
}

/// A critically damped response from `from` at `velocity`, `t` into a move that lasts `over`:
/// `x(t) = (from + (velocity + rate·from)·t)·e^(-rate·t)`, `rate = 6.6 / over`. It starts at
/// `velocity`, never overshoots its end (0), and is within a pixel of it when `t = over`.
pub(crate) fn spring(from: f32, velocity: f32, over: Duration, t: Duration) -> (f32, f32) {
    let over_s = over.as_secs_f32().max(1e-4);
    let rate = 6.6 / over_s;
    let t = t.as_secs_f32().clamp(0., over_s);
    let decay = (-rate * t).exp();
    let b = velocity + rate * from;
    ((from + b * t) * decay, (b - rate * (from + b * t)) * decay)
}

/// The velocity a new leg may start with: one that carries the painted place onward, never one
/// that moves it away from the new end first. A retarget takes the previous leg's velocity; when
/// that velocity points back across the start it is dropped to rest, so the glide is monotonic
/// from its first frame and a 1–2 px back-step at the seam is gone. Position stays continuous.
pub(crate) fn toward(from: gpui::Point<Pixels>, vel: gpui::Point<Pixels>) -> gpui::Point<Pixels> {
    let axis = |f: Pixels, v: Pixels| {
        let (f, v) = (f32::from(f), f32::from(v));
        px(if f > 0. {
            v.min(0.)
        } else if f < 0. {
            v.max(0.)
        } else {
            0.
        })
    };
    point(axis(from.x, vel.x), axis(from.y, vel.y))
}

/// The fade anchors for a word whose target row changed mid-glide: keep the
/// anchor that was painting it (the nearer of its two rows) as the row it
/// leaves, and make its new target row the row it arrives on. The ink at the
/// current painted row is then the value it already had, and rest is full ink.
pub(crate) fn ink_anchors(painted_y: f32, y_old: f32, y_new: f32, target_y: f32) -> (f32, f32) {
    let d_old = (painted_y - y_old).abs();
    let d_new = (painted_y - y_new).abs();
    (if d_old <= d_new { y_old } else { y_new }, target_y)
}

/// The one eligibility predicate for per-glyph stream painting (docs/plans/glyph-flow.md §1.3):
/// animation on, no RTL, no hard break or inline object, and both caps respected. Every writer
/// asks here; an ineligible paragraph leaves `glyphs` empty and the word table paints (B).
pub(crate) fn stream_glyphs_for(text: &str, unit_count: usize, cluster_count: usize) -> bool {
    motion::animating()
        && unit_count <= MAX_UNITS
        && cluster_count <= text_reflow::MAX_CLUSTERS
        && !text.contains('\n')
        && !text.contains('\u{fffc}')
        && !super::bidi::has_rtl(text)
}

// Test-only accumulator for the isolated stream-registration bench (`stream_registration_cost`):
// one duration per paragraph registration, covering exactly the work B never does
// (`build_flow_glyphs` plus its first `expand_flow` in [`ReflowAnim::paragraph`]).
#[cfg(test)]
thread_local! {
    static STREAM_REG_TIMES: std::cell::RefCell<Vec<std::time::Duration>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// Drains the per-paragraph stream-registration durations recorded since the last drain.
#[cfg(test)]
pub(crate) fn take_stream_reg_times() -> Vec<std::time::Duration> {
    STREAM_REG_TIMES.with(|times| std::mem::take(&mut *times.borrow_mut()))
}

/// One glyph entry's offset from its laid place, given its word's table offset `by_word` (also
/// from the word's laid place): same-row glyphs slide with their word; line-changing glyphs
/// take the corridor path ([`motion::stream_point`], glyph-flow §3a: dip into the
/// leading, travel in the gap past the line end, settle into the slot), and their ink
/// is [`motion::stream_ink`] on the path's y (0.40 floor in the corridor). The glyph inherits
/// the word leg's progress fraction — the word's remaining travel projected on its own
/// seed-to-target delta — applied to the glyph's own delta, so at the seed frame the glyph
/// paints exactly at `from_at` (its own last painted place, §1.5 rule 4) and at landing
/// exactly at `to_at`, for any table whose laid place differs from its target too.
pub(crate) fn flow_glyph_by(
    g: &GlyphPaint,
    by_word: Point<Pixels>,
    lh: f32,
) -> (Point<Pixels>, f32) {
    let from = (f32::from(g.from_at.x), f32::from(g.from_at.y));
    let to = (f32::from(g.to_at.x), f32::from(g.to_at.y));
    let laid = (f32::from(g.laid_at.x), f32::from(g.laid_at.y));
    if (to.1 - from.1).abs() < 0.5 {
        return (by_word, 1.);
    }
    let dx = f32::from(g.dx);
    let word_to = (to.0 - dx, to.1);
    let word_delta = (
        f32::from(g.from_word.x) - word_to.0,
        f32::from(g.from_word.y) - word_to.1,
    );
    let word_remaining = (
        laid.0 + f32::from(by_word.x) - to.0,
        laid.1 + f32::from(by_word.y) - to.1,
    );
    let len2 = word_delta.0 * word_delta.0 + word_delta.1 * word_delta.1;
    let frac = if len2 < 0.25 {
        0.
    } else {
        ((word_remaining.0 * word_delta.0 + word_remaining.1 * word_delta.1) / len2).clamp(0., 1.)
    };
    let remaining = ((from.0 - to.0) * frac, (from.1 - to.1) * frac);
    let (x, y) = motion::stream_point(from, to, remaining, g.edge_from, g.edge_to, lh);
    (
        point(px(x - laid.0), px(y - laid.1)),
        motion::stream_ink(y, from.1, to.1, lh),
    )
}

/// Rewrite every glyph entry from its word's current offset and ink: the one expansion all
/// paint-table writers (re-wrap, held preview, same-block drag, target gap) share. A hidden
/// word (the lifted run) hides its glyphs; a same-row word's glyphs copy it exactly. Pure
/// function of the word leg, so a retarget cannot desynchronise glyphs from words (§1.5).
pub(crate) fn expand_flow(glyphs: &mut [GlyphPaint], words: &[UnitShift], lh: f32) {
    for g in glyphs.iter_mut() {
        let Some(w) = words.get(g.unit) else {
            continue;
        };
        if w.opacity <= 0. {
            g.by = w.by;
            g.opacity = 0.;
            continue;
        }
        let (by, opacity) = flow_glyph_by(g, w.by, lh);
        g.by = by;
        g.opacity = if (f32::from(g.to_at.y) - f32::from(g.from_at.y)).abs() < 0.5 {
            w.opacity
        } else {
            opacity
        };
    }
}

/// Build the per-cluster entries for one registration: shaped clusters from `line`, each with
/// its word's old (`from_of`) and new (`to_of`) places plus its `dx`. Returns empty when
/// [`stream_glyphs_for`] says the paragraph keeps the word table, or past
/// [`text_reflow::MAX_CLUSTERS`].
pub(crate) fn build_flow_glyphs(
    text: &str,
    line: &gpui::LineLayout,
    units: &[text_reflow::Unit],
    edge_from: f32,
    edge_to: f32,
    word_from_of: &dyn Fn(usize) -> Point<Pixels>,
    from_of: &dyn Fn(usize, Pixels, &std::ops::Range<usize>) -> Point<Pixels>,
    to_of: &dyn Fn(usize, Pixels, &std::ops::Range<usize>) -> Point<Pixels>,
) -> Vec<GlyphPaint> {
    if !stream_glyphs_for(text, units.len(), 0) {
        return Vec::new();
    }
    let clusters = text_reflow::clusters(line, text.len(), units);
    if clusters.is_empty() || !stream_glyphs_for(text, units.len(), clusters.len()) {
        return Vec::new();
    }
    clusters
        .iter()
        .map(|c| {
            let from_at = from_of(c.unit, c.dx, &c.range);
            let to_at = to_of(c.unit, c.dx, &c.range);
            GlyphPaint {
                range: c.range.clone(),
                unit: c.unit,
                dx: c.dx,
                from_at,
                to_at,
                laid_at: to_at,
                from_word: word_from_of(c.unit),
                by: from_at - to_at,
                opacity: 1.,
                edge_from,
                edge_to,
            }
        })
        .collect()
}

/// One leg of a glide: where it started, with what velocity, and when it began. `at` is set by
/// the first frame after registration, so the registering frame paints the start exactly.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Leg {
    /// Where this leg started, relative to its target place.
    pub(crate) from: Point<Pixels>,
    /// The velocity it carried into this leg.
    pub(crate) vel: Point<Pixels>,
    /// Set by the first frame after registration, so that frame paints the start exactly.
    pub(crate) at: Option<Instant>,
}

impl Leg {
    /// The dev clock's age, but never a jump inside the frames that drew the leg's first paint:
    /// a view can be rendered twice in one frame (the landing's render and a next-frame notify),
    /// and the frozen test clock would read the landing's age on the second one, ending the glide
    /// before it was ever painted. Two real milliseconds cover a same-frame render.
    fn age(at: Instant) -> Duration {
        if crate::clock::now().saturating_duration_since(at) < Duration::from_millis(2) {
            Duration::ZERO
        } else {
            motion::since(at)
        }
    }

    pub(crate) fn value(&self, over: Duration) -> Point<Pixels> {
        let Some(at) = self.at else {
            return self.from;
        };
        let t = Leg::age(at);
        if t >= over {
            return Point::default();
        }
        point(
            px(spring(f32::from(self.from.x), f32::from(self.vel.x), over, t).0),
            px(spring(f32::from(self.from.y), f32::from(self.vel.y), over, t).0),
        )
    }

    pub(crate) fn velocity(&self, over: Duration) -> Point<Pixels> {
        let Some(at) = self.at else {
            return self.vel;
        };
        let t = Leg::age(at);
        if t >= over {
            return Point::default();
        }
        point(
            px(spring(f32::from(self.from.x), f32::from(self.vel.x), over, t).1),
            px(spring(f32::from(self.from.y), f32::from(self.vel.y), over, t).1),
        )
    }

    pub(crate) fn landed(&self, over: Duration) -> bool {
        self.at.is_some_and(|at| Leg::age(at) >= over)
    }

    /// This leg has an offset to carry. A leg that never moved (a width leg when a resize only
    /// moves the column) has nothing to glide and must not keep `frame` saying moving: it would
    /// never be started, `landed` would answer false on every frame, and the editor would ask
    /// for a frame every frame at rest (web QA 74's 10 draws a second on an idle page).
    pub(crate) fn carries(&self) -> bool {
        self.from.x != px(0.) || self.from.y != px(0.)
    }
}

/// One unit's glide: where the last layout put it, and the leg that moves it.
#[derive(Clone, Copy, Debug)]
struct Unit {
    /// The place in the paragraph the layout of the last width gave it.
    laid: Point<Pixels>,
    leg: Leg,
    /// The rows the word is leaving and arriving on (paragraph coordinates): the ink fade reads
    /// the painted y against both, and a retarget keeps them so the ink never jumps.
    y_old: f32,
    y_new: f32,
}

/// One paragraph (or one row) that moves while the wrap changes.
struct Block {
    /// The table the text element paints its rows with; kept current by [`ReflowAnim::frame`].
    paint: Rc<ReflowPaint>,
    units: Vec<Unit>,
    /// The block's wrap width at the last registration.
    width: f32,
    /// Rows at the last registration.
    rows: u16,
    line_height: f32,
    /// The visible row this frame (document order).
    item: Option<usize>,
    /// This row was drawn this frame.
    seen: bool,
    /// This change's height delta: `(rows now - rows before this change) * line_height`.
    /// Written at registration, read by [`ReflowAnim::finish_change`] and by late joiners.
    delta: f32,
    /// The change generation [`delta`](Block::delta) belongs to.
    delta_gen: u64,
    /// The column's painted left edge (window coordinates) at the last registration: the x a
    /// retarget measures its last painted place from.
    col_x: f32,
    /// Registered at least once, so `rows`/`col_x` are a real layout's, not `ensure`'s blanks.
    registered: bool,
    /// The row's own vertical offset (the paragraphs before it changed height).
    shift: Leg,
}

impl Block {
    fn empty(id: BlockId) -> Self {
        Self {
            paint: Rc::new(ReflowPaint {
                block: id,
                units: Rc::new(RefCell::new(Vec::new())),
                glyphs: Rc::new(RefCell::new(Vec::new())),
            }),
            units: Vec::new(),
            width: 0.,
            rows: 0,
            line_height: 0.,
            item: None,
            seen: false,
            delta: 0.,
            delta_gen: 0,
            col_x: 0.,
            registered: false,
            shift: Leg::default(),
        }
    }
}

/// The re-wrap state one drawn frame exposes to the browser's `__delu.rewrap()` probe.
#[cfg(feature = "debug-api")]
#[derive(Clone, Copy, Default, Debug)]
pub struct Probe {
    pub units: u32,
    pub at_none: u32,
    pub frames_called: u32,
    pub frames_moving: u32,
    pub active: bool,
    pub blocks: u32,
    pub change: Option<(f32, f32)>,
    pub width: f32,
    pub column_x: f32,
    pub cards_x: f32,
    pub column_at: bool,
    pub width_at: bool,
    pub over_ms: f32,
    pub streaming: bool,
    pub since_last_ms: f32,
}

/// What a text element offers the animation on a frame whose width changed.
pub(super) struct Paragraph<'a> {
    pub id: BlockId,
    pub text: &'a str,
    pub line: &'a gpui::LineLayout,
    pub line_height: Pixels,
    pub wrap_width: Option<Pixels>,
    pub placeholder: bool,
}

/// The re-wrap animation of one editor: the text column's width, the width changes the visible
/// rows should glide, and the legs of every row and unit that is moving.
#[derive(Default)]
pub struct ReflowAnim {
    /// The text column's width at the last layout.
    width: f32,
    /// The width change the rows should register this frame: (before, after).
    change: Option<(f32, f32)>,
    /// The current change's generation, bumped at each new width/column change: a block's
    /// stored delta belongs to exactly one change, so rows from two layout pairs never mix.
    generation: u64,
    /// The column move of the change in flight: (column x before, column x now), captured by
    /// the first `set_column` after the change began and folded into fresh legs' x.
    column_pair: Option<(f32, f32)>,
    /// The shifts' starts need computing for this width (after the rows registered).
    dirty: bool,
    /// The glide's length for the change in flight.
    over: Duration,
    /// The painted left edge of the text column at the last frame (window coordinates).
    last_column: Option<f32>,
    /// The column's x glide when the column's place changes (a resize, the landing's centring).
    /// Kept for the margin cards and the probe only: rows no longer paint through it (the
    /// column move is folded into each word's leg), so `row_offset` never applies it.
    column: Leg,
    /// The column's width glide, so the card column follows the text's right edge while the text
    /// re-wraps under it.
    width_leg: Leg,
    /// When the last width/column change landed, on the motion clock: the stream debounce
    /// reads it, so a burst of changes inside [`STREAM_WINDOW`] snaps instead of gliding.
    /// Survives [`ReflowAnim::clear`] (landing a glide must not forget the stream's timing);
    /// only [`ReflowAnim::cancel`] resets it.
    last_change: Option<Instant>,
    /// A change stream is in flight: changes snap (no glide) until the width lies still
    /// for [`STREAM_WINDOW`].
    streaming: bool,
    /// This frame's change was already counted: `set_width` and `set_column` arrive
    /// together for one logical change, so only the first counts. Cleared by `frame`.
    stepped: bool,
    blocks: FxHashMap<BlockId, Block>,
    /// Glide frames this animation asked for (tests: a held drag must ask for none).
    #[cfg(test)]
    requests: std::cell::Cell<u32>,
    /// Probe counters: frame() calls, and how many of them said "moving".
    #[cfg(any(test, feature = "debug-api"))]
    frames_called: u32,
    #[cfg(any(test, feature = "debug-api"))]
    frames_moving: u32,
}

impl ReflowAnim {
    /// Test-only: (units gliding, the largest painted offset, the largest row shift).
    #[cfg(test)]
    pub(crate) fn debug_paint(&self) -> (usize, f32, f32) {
        let mut units = 0;
        let mut by = 0.0f32;
        let mut shift = 0.0f32;
        for b in self.blocks.values() {
            units += b.units.len();
            for u in &b.units {
                let p = u.leg.value(self.over);
                by = by.max(f32::from(p.x).abs().max(f32::from(p.y).abs()));
            }
            shift = shift.max(f32::from(b.shift.value(self.over).y).abs());
        }
        // the column and width legs paint rows/cards too
        by = by.max(f32::from(self.column.value(self.over).x).abs());
        (units, by, shift)
    }

    /// Tests: one frame was asked for while a re-wrap moved.
    #[cfg(test)]
    pub(crate) fn note_request(&self) {
        self.requests.set(self.requests.get() + 1);
    }

    /// Tests: take how many glide frames were asked for since the last call.
    #[cfg(test)]
    pub(crate) fn take_requests(&self) -> u32 {
        self.requests.replace(0)
    }

    /// The re-wrap state for the browser's `__delu.rewrap()` probe (`debug-api` builds only).
    #[cfg(feature = "debug-api")]
    pub fn probe(&self) -> Probe {
        let units = self.blocks.values().map(|b| b.units.len() as u32).sum();
        let mut at_none = 0;
        if self.column.at.is_none() && self.column.from != Point::default() {
            at_none += 1;
        }
        if self.width_leg.at.is_none() && self.width_leg.from != Point::default() {
            at_none += 1;
        }
        for b in self.blocks.values() {
            if b.shift.at.is_none() {
                at_none += 1;
            }
            at_none += b.units.iter().filter(|u| u.leg.at.is_none()).count() as u32;
        }
        Probe {
            units,
            at_none,
            frames_called: self.frames_called,
            frames_moving: self.frames_moving,
            active: self.active(),
            blocks: self.blocks.len() as u32,
            change: self.change,
            width: self.width,
            column_x: f32::from(self.column_x()),
            cards_x: f32::from(self.cards_x()),
            column_at: self.column.at.is_some(),
            width_at: self.width_leg.at.is_some(),
            over_ms: self.over.as_secs_f32() * 1000.,
            streaming: self.streaming,
            since_last_ms: self
                .last_change
                .map_or(-1., |at| motion::since(at).as_secs_f32() * 1000.),
        }
    }

    /// Test-only: (active, rows gliding, the width change, the column's x offset, the leg length).
    #[cfg(test)]
    pub(crate) fn debug(&self) -> (bool, usize, Option<(f32, f32)>, Pixels, Duration) {
        (
            self.active(),
            self.blocks.len(),
            self.change,
            self.column.value(self.over).x + self.width_leg.value(self.over).x,
            self.over,
        )
    }

    /// The editor's frame, before its render: starts new legs, steps the moving ones, drops the
    /// tables the frame a glide lands, and says whether another frame is needed.
    pub fn frame(&mut self) -> bool {
        #[cfg(any(test, feature = "debug-api"))]
        {
            self.frames_called = self.frames_called.wrapping_add(1);
        }
        self.stepped = false;
        let out = self.frame_inner();
        #[cfg(any(test, feature = "debug-api"))]
        if out {
            self.frames_moving = self.frames_moving.wrapping_add(1);
        }
        out
    }

    /// Tests: one entry per moving word: (range, painted offset, ink, the row it leaves, the row
    /// it arrives on, the row height).
    #[cfg(test)]
    pub(crate) fn debug_units(
        &self,
        id: BlockId,
    ) -> Vec<(
        std::ops::Range<usize>,
        Point<Pixels>,
        f32,
        f32,
        f32,
        f32,
        f32,
    )> {
        let Some(b) = self.blocks.get(&id) else {
            return vec![];
        };
        let over = self.over;
        b.units
            .iter()
            .enumerate()
            .filter_map(|(i, u)| {
                let s = b.paint.units.borrow().get(i).cloned()?;
                Some((
                    s.range.clone(),
                    u.leg.value(over),
                    s.opacity,
                    u.y_old,
                    u.y_new,
                    b.line_height,
                    f32::from(u.laid.y),
                ))
            })
            .collect()
    }

    /// Tests: the glyph-stream table of a moving block (empty when B paints or at rest).
    #[cfg(test)]
    pub(crate) fn debug_glyphs(&self, id: BlockId) -> Vec<GlyphPaint> {
        self.blocks
            .get(&id)
            .map_or_else(Vec::new, |b| b.paint.glyphs.borrow().clone())
    }

    /// Tests: (units, legs waiting for a start, frame() calls, calls that said moving).
    #[cfg(test)]
    pub(crate) fn debug_legs(&self) -> (u32, u32, u32, u32) {
        let units = self.blocks.values().map(|b| b.units.len() as u32).sum();
        let mut at_none = 0;
        if self.column.at.is_none() && self.column.carries() {
            at_none += 1;
        }
        if self.width_leg.at.is_none() && self.width_leg.carries() {
            at_none += 1;
        }
        for b in self.blocks.values() {
            if b.shift.at.is_none() {
                at_none += 1;
            }
            at_none += b.units.iter().filter(|u| u.leg.at.is_none()).count() as u32;
        }
        (units, at_none, self.frames_called, self.frames_moving)
    }

    fn frame_inner(&mut self) -> bool {
        // Off (and the test switch): a change can be in flight when the level switches (the page
        // reads `?motion=off` after its first frames, or Settings is switched); Off paints the
        // new wrap at once and leaves no table behind (web QA 70 F3).
        if glide().is_zero() {
            self.clear();
            return false;
        }
        // Rows not drawn last frame are gone; the visible set is rebuilt by `ensure`.
        self.blocks.retain(|_, b| b.seen);
        for b in self.blocks.values_mut() {
            b.seen = false;
            b.item = None;
        }
        self.finish_change();
        let over = self.over;
        let column_pending = (self.column.at.is_none() && f32::from(self.column.from.x) != 0.)
            || (self.width_leg.at.is_none() && f32::from(self.width_leg.from.x) != 0.);
        if self.blocks.is_empty() && self.column.at.is_none() && !column_pending {
            // A width change with nothing to glide (no visible paragraph re-wrapped, the column
            // did not move): its frame is the rest layout, and the loop ends here.
            self.clear();
            return false;
        }
        if over.is_zero() {
            self.clear();
            return false;
        }
        let now = crate::clock::now();
        let mut moving = false;
        let (column_carries, width_carries) = (self.column.carries(), self.width_leg.carries());
        if self.column.at.is_none() && column_carries {
            self.column.at = Some(now);
            moving = true;
        } else if column_carries && !self.column.landed(over) {
            moving = true;
        }
        if self.width_leg.at.is_none() && width_carries {
            self.width_leg.at = Some(now);
            moving = true;
        } else if width_carries && !self.width_leg.landed(over) {
            moving = true;
        }
        for b in self.blocks.values_mut() {
            if b.shift.at.is_none() {
                b.shift.at = Some(now);
                moving = true;
            } else if !b.shift.landed(over) {
                moving = true;
            }
            let mut table = b.paint.units.borrow_mut();
            for (i, u) in b.units.iter_mut().enumerate() {
                if u.leg.at.is_none() {
                    u.leg.at = Some(now);
                    moving = true;
                } else if !u.leg.landed(over) {
                    moving = true;
                }
                if let Some(s) = table.get_mut(i) {
                    let by = u.leg.value(over);
                    s.by = by;
                    let y = f32::from(u.laid.y) + f32::from(by.y);
                    s.opacity = motion::ink_fade(y, u.y_old, u.y_new, b.line_height);
                }
            }
            if !b.paint.glyphs.borrow().is_empty() {
                let mut glyphs = b.paint.glyphs.borrow_mut();
                expand_flow(&mut glyphs, &table, b.line_height);
            }
        }
        if !moving {
            self.clear();
            return false;
        }
        moving
    }
    /// Counts this frame's width/column change and says whether it should snap instead of
    /// glide: a change inside [`STREAM_WINDOW`] of the last one opens (or continues) a
    /// stream and snaps; the first change after a still window glides. `set_width` and
    /// `set_column` arrive together for one change, so only the first call in a frame
    /// counts (`frame` clears `stepped` each render, before the catalogue reads the width).
    fn snaps(&mut self) -> bool {
        if self.stepped {
            return self.streaming;
        }
        self.stepped = true;
        let still = self
            .last_change
            .is_none_or(|at| motion::since(at) >= STREAM_WINDOW);
        self.streaming = !still;
        self.last_change = Some(motion::now());
        self.streaming
    }

    /// The text column's width this layout: a change sets the change the rows register for it
    /// and says whether it animated (the caller starts the column glide on that frame too, even
    /// while the sidebar's own slide is still moving the page). `live` is false while a text drag
    /// owns the paint.
    pub fn set_width(&mut self, content: f32, live: bool) -> bool {
        let last = self.width;
        self.width = content;
        if last <= 0. || (content - last).abs() < 0.5 {
            return false;
        }
        let smooth = live;
        if !smooth {
            self.clear();
            self.width = content;
            return false;
        }
        let over = glide();
        if over.is_zero() {
            self.clear();
            self.change = None;
            return false;
        }
        if self.snaps() {
            // A stream (a drag or resize still arriving): the live layout already wraps at
            // the new width, so paint it at once and drop any glide this burst started.
            self.clear();
            return false;
        }
        let current = f32::from(self.width_leg.value(self.over).x);
        let velocity = f32::from(self.width_leg.velocity(self.over).x);
        self.over = over;
        self.change = Some((last, content));
        self.generation = self.generation.wrapping_add(1);
        self.column_pair = None;
        self.dirty = true;
        let from = point(px(current + last - content), px(0.));
        self.width_leg = Leg {
            from,
            vel: toward(from, point(px(velocity), px(0.))),
            at: None,
        };
        true
    }

    /// The painted left edge of the text column this frame, in window coordinates. While the
    /// sidebar's own slide moves the page the column's place is the slide's business; only a
    /// settled frame may start a glide (a resize, a panel drag, the landing's re-centring).
    /// The move is recorded as this change's column pair — folded into each word leg's x at
    /// registration, once — and the column leg kept for the margin cards. A move with no width
    /// change (the column re-centres at a held 620) activates a `(width, width)` change so the
    /// rows register their uniform x legs instead of jumping with the column.
    pub fn set_column(&mut self, x: f32, settled: bool, live: bool) {
        let last = self.last_column.replace(x);
        let (Some(last), true) = (last, settled && live) else {
            return;
        };
        if (x - last).abs() < 0.5 {
            return;
        }
        let over = glide();
        if over.is_zero() {
            self.clear();
            return;
        }
        if self.snaps() {
            // The same stream, arriving by the column's place alone: snap with it.
            self.clear();
            return;
        }
        self.over = over;
        let current = f32::from(self.column.value(over).x);
        let velocity = f32::from(self.column.velocity(over).x);
        let from = point(px(current + last - x), px(0.));
        self.column = Leg {
            from,
            vel: toward(from, point(px(velocity), px(0.))),
            at: None,
        };
        if self.column_pair.is_none() {
            self.column_pair = Some((last, x));
        }
        if self.change.is_none() {
            self.change = Some((self.width, self.width));
            self.generation = self.generation.wrapping_add(1);
            self.dirty = true;
        }
    }

    /// The column's painted x offset this frame (0 once its glide lands).
    pub fn column_x(&self) -> Pixels {
        self.column.value(self.over).x
    }

    /// The card column's x offset: the column's place and its width, so the cards follow the
    /// text column's right edge while the prose re-wraps under them.
    pub fn cards_x(&self) -> Pixels {
        self.column_x() + self.width_leg.value(self.over).x
    }

    /// Whether any row, unit or the column is moving (or waits to be wrapped): the editor wraps
    /// the visible rows and draws their painted place while this is true.
    pub fn active(&self) -> bool {
        !self.blocks.is_empty()
            || self.change.is_some()
            || self.column.at.is_some()
            || self.width_leg.at.is_some()
            || (self.column.at.is_none() && f32::from(self.column.from.x) != 0.)
            || (self.width_leg.at.is_none() && f32::from(self.width_leg.from.x) != 0.)
    }

    /// A text element's paragraph for this frame's width change, if it can glide: a plain single
    /// hard line of wrapped text, at most [`MAX_UNITS`] units, whose wrap or places moved.
    pub(super) fn paragraph(&mut self, p: Paragraph<'_>) -> Option<Rc<ReflowPaint>> {
        let (before, after) = self.change?;
        // Off (and the test switch): no table at all, so the element paints the new wrap at once.
        if glide().is_zero() {
            return None;
        }
        if p.placeholder || p.text.contains('\n') || p.text.contains('\u{fffc}') {
            return None;
        }
        let width = p.wrap_width?;
        let lh = p.line_height;
        let new_w = f32::from(width);
        let col_now = self.last_column.unwrap_or(0.);
        let col_pair_delta = self.column_pair.map(|(old, new)| old - new).unwrap_or(0.);
        // The measured layout can run more than once for a block, and the element's tree is laid
        // out a frame after the width is read: a block already registered at this width for this
        // change has its glide and its start; a second call must not retarget it to a standing
        // start. (A column-only change at the same width has a new generation, so it registers.)
        if let Some(b) = self.blocks.get(&p.id)
            && (b.width - new_w).abs() < 0.5
            && b.delta_gen == self.generation
        {
            return None;
        }
        let old_w = new_w + (before - after);
        if old_w < 32. || new_w < 32. {
            return None;
        }
        let mut units = text_reflow::units(p.text, p.line, 0..0);
        if units.is_empty() || units.len() > MAX_UNITS {
            return None;
        }
        let new_rows = text_reflow::place(&mut units, px(new_w), lh) as u16;
        // A row already on screen carries the place its paint has reached. A fresh row carries
        // the wrap it had before the change — placed at the old width from the same shaped line —
        // so the change's first frame paints every word where it was, never at the paragraph's
        // origin (web QA 70 F3's pile-up: that first frame is what a throttled tab shows).
        // `rows_prev` is the row count at the layout before this change (the entry's last
        // registration, or the old-width placement for a fresh row): this change's height delta
        // is `(new_rows - rows_prev)`, from this layout pair alone.
        let mut old = None;
        let (have_prev, unchanged, rows_prev, prev_col_x) = match self.blocks.get(&p.id) {
            Some(b) if b.units.len() == units.len() => (
                true,
                b.rows == new_rows
                    && (b.col_x - col_now).abs() < 0.5
                    && units
                        .iter()
                        .zip(&b.units)
                        .all(|(new, prev)| new.at == prev.laid),
                b.rows,
                b.col_x,
            ),
            _ => {
                let mut placed = units.clone();
                let old_rows = text_reflow::place(&mut placed, px(old_w), lh) as u16;
                let same = old_rows == new_rows
                    && col_pair_delta.abs() < 0.5
                    && units.iter().zip(&placed).all(|(n, o)| n.at == o.at);
                old = Some(placed);
                (false, same, old_rows, col_now)
            }
        };
        if unchanged {
            let b = self
                .blocks
                .entry(p.id)
                .or_insert_with(|| Block::empty(p.id));
            b.width = new_w;
            b.rows = new_rows;
            b.line_height = f32::from(lh);
            b.delta = 0.;
            b.delta_gen = self.generation;
            b.col_x = col_now;
            b.registered = true;
            return None;
        }
        // A row registering after this change's shifts were computed (it was below the old
        // fold, so the page did not draw it on the change frame) computes its own vertical
        // start from the deltas above it, joining at the change's own start like its words.
        let late_push = if !self.dirty {
            self.blocks.get(&p.id).and_then(|b| b.item).map(|ix| {
                self.title_delta()
                    + self
                        .blocks
                        .values()
                        .filter(|b| {
                            b.delta_gen == self.generation && b.item.is_some_and(|j| j < ix)
                        })
                        .map(|b| b.delta)
                        .sum::<f32>()
            })
        } else {
            None
        };
        let over = self.over;
        let entry = self
            .blocks
            .entry(p.id)
            .or_insert_with(|| Block::empty(p.id));
        entry.width = new_w;
        entry.line_height = f32::from(lh);
        entry.rows = new_rows;
        entry.delta = (f32::from(new_rows) - f32::from(rows_prev)) * f32::from(lh);
        entry.delta_gen = self.generation;
        entry.col_x = col_now;
        entry.registered = true;
        if let Some(push_before) = late_push {
            let current = f32::from(entry.shift.value(over).y);
            let velocity = f32::from(entry.shift.velocity(over).y);
            let from = point(px(0.), px(current - push_before));
            entry.shift = Leg {
                from,
                vel: toward(from, point(px(0.), px(velocity))),
                at: if have_prev { None } else { self.width_leg.at },
            };
        }
        let mut table = entry.paint.units.borrow_mut();
        table.clear();
        let prev_glyphs = std::mem::take(&mut *entry.paint.glyphs.borrow_mut());
        let mut word_froms: Vec<Point<Pixels>> = Vec::with_capacity(units.len());
        let mut prev_bys: Vec<Point<Pixels>> = Vec::with_capacity(units.len());
        // Reuse the row's unit storage: the old legs are read in place and overwritten, so a
        // resize in flight allocates nothing per frame (web QA 70 F7's long frame).
        let mut prev = std::mem::take(&mut entry.units);
        prev.resize(
            units.len(),
            Unit {
                laid: Point::default(),
                leg: Leg::default(),
                y_old: 0.,
                y_new: 0.,
            },
        );
        for (i, u) in units.iter().enumerate() {
            let laid = u.at;
            // One coordinate space: the leg runs from the word's last painted place (window
            // space, column move included once) to its laid place. A fresh row's last painted
            // place is its old-wrap place under the old column; a retarget's is its previous
            // laid place plus its leg, under the column it was registered at (`prev_col_x`).
            let (from, vel) = if have_prev {
                let was = &prev[i];
                let from =
                    was.laid + was.leg.value(over) - laid + point(px(prev_col_x - col_now), px(0.));
                (from, toward(from, was.leg.velocity(over)))
            } else {
                (
                    old.as_ref().map_or(Point::default(), |o| o[i].at) - laid
                        + point(px(col_pair_delta), px(0.)),
                    Point::default(),
                )
            };
            // A paragraph whose element lays out late (the page reuses a cached row for a
            // frame) joins the glide already in flight at the change's own start, not at its
            // own registration frame: otherwise its words start from the old place while the
            // paragraphs before it are partway across, a visible seam (and the frame walk's
            // largest offset can rise). A retarget keeps `None`: it carries the painted place
            // and velocity from here.
            let at = if have_prev { None } else { self.width_leg.at };
            let leg = Leg { from, vel, at };
            // The fade's anchors are the row the word leaves and the row it arrives on.
            // A retarget keeps the anchor that is painting it and makes its new row the
            // arrival, so the ink carries on and rests at full ink on the target row.
            let (y_old, y_new) = if have_prev {
                let was = &prev[i];
                let painted_y = f32::from(was.laid.y) + f32::from(was.leg.value(over).y);
                ink_anchors(painted_y, was.y_old, was.y_new, f32::from(laid.y))
            } else {
                (
                    f32::from(old.as_ref().map_or(laid, |o| o[i].at).y),
                    f32::from(laid.y),
                )
            };
            let by = leg.value(over);
            word_froms.push(laid + by);
            prev_bys.push(if have_prev {
                prev[i].leg.value(over)
            } else {
                Point::default()
            });
            prev[i] = Unit {
                laid,
                leg,
                y_old,
                y_new,
            };
            table.push(UnitShift {
                range: u.range.clone(),
                by,
                opacity: motion::ink_fade(
                    f32::from(laid.y) + f32::from(by.y),
                    y_old,
                    y_new,
                    f32::from(lh),
                ),
            });
        }
        {
            let from_of = |unit: usize, dx: Pixels, range: &std::ops::Range<usize>| {
                let i = prev_glyphs.partition_point(|g| g.range.start < range.start);
                if let Some(pg) = prev_glyphs
                    .get(i)
                    .filter(|g| g.range.start == range.start && g.unit == unit)
                {
                    let by_word = prev_bys.get(unit).copied().unwrap_or_default();
                    // The previous glyph's painted place in this layout's paragraph space: its
                    // old column offset folds in here too (once, with the word legs).
                    return pg.laid_at
                        + flow_glyph_by(pg, by_word, f32::from(lh)).0
                        + point(px(prev_col_x - col_now), px(0.));
                }
                word_froms.get(unit).copied().unwrap_or_default() + point(dx, px(0.))
            };
            let to_of = |unit: usize, dx: Pixels, _: &std::ops::Range<usize>| {
                units.get(unit).map_or(Point::default(), |u| u.at) + point(dx, px(0.))
            };
            #[cfg(test)]
            let reg_started = std::time::Instant::now();
            let word_from_of = |unit: usize| word_froms.get(unit).copied().unwrap_or_default();
            let mut glyphs = build_flow_glyphs(
                p.text,
                p.line,
                &units,
                old_w
                    + if have_prev {
                        prev_col_x - col_now
                    } else {
                        col_pair_delta
                    },
                new_w,
                &word_from_of,
                &from_of,
                &to_of,
            );
            expand_flow(&mut glyphs, &table, f32::from(lh));
            #[cfg(test)]
            STREAM_REG_TIMES.with(|times| times.borrow_mut().push(reg_started.elapsed()));
            *entry.paint.glyphs.borrow_mut() = glyphs;
        }
        entry.units = prev;
        Some(entry.paint.clone())
    }

    /// The visible row of a block this frame (the list draws rows in document order): needed to
    /// sum the height changes of the rows before it.
    pub fn ensure(&mut self, id: BlockId, item: usize) {
        if !self.active() || self.blocks.len() >= MAX_BLOCKS && !self.blocks.contains_key(&id) {
            return;
        }
        let entry = self.blocks.entry(id).or_insert_with(|| Block::empty(id));
        entry.item = Some(item);
        entry.seen = true;
    }

    /// The painted vertical offset of a block's row this frame (0 once its glide lands).
    pub fn shift_for(&mut self, id: BlockId) -> f32 {
        self.finish_change();
        let Some(b) = self.blocks.get(&id) else {
            return 0.;
        };
        let over = self.over;
        if over.is_zero() {
            return 0.;
        }
        f32::from(b.shift.value(over).y)
    }

    /// The row's painted offset this frame: vertical only. The column's move is folded into
    /// each word's leg (once, at registration), so applying it here too would count it twice —
    /// the doubled offset that piled blocks at the old column on a resize's first frame.
    pub fn row_offset(&mut self, id: BlockId) -> (Pixels, Pixels) {
        (px(0.), px(self.shift_for(id)))
    }

    /// The paint table of a moving block, for its text element.
    pub(super) fn paint(&self, id: BlockId) -> Option<Rc<ReflowPaint>> {
        self.blocks
            .get(&id)
            .filter(|b| !b.units.is_empty())
            .map(|b| b.paint.clone())
    }

    /// The title's height delta for the change in flight (0 when it did not register for it):
    /// the header item takes no vertical leg, but every block below it repaints relative to it.
    fn title_delta(&self) -> f32 {
        self.blocks
            .get(&super::core::TITLE)
            .filter(|b| b.delta_gen == self.generation)
            .map(|b| b.delta)
            .unwrap_or(0.)
    }

    /// Every row's shift for the width just registered, from this change's layout pair alone:
    /// each block's start is its current painted offset minus the height deltas of the rows
    /// above it (the title's included), and the painted place is kept across a further change
    /// (a resize in flight chases the new layout). Nothing here reads a reference width or an
    /// accumulated push from an earlier glide — mixing those pairs is what piled the blocks.
    /// Called from `frame` before any row is drawn this frame: if no row has been drawn yet
    /// (`item` cleared there), the computation waits for the first `shift_for` in prepaint,
    /// after every visible row has registered, instead of consuming the change empty-handed.
    fn finish_change(&mut self) {
        if !self.dirty {
            return;
        }
        let generation = self.generation;
        let mut order: Vec<(usize, BlockId)> = self
            .blocks
            .iter()
            .filter(|(_, b)| b.delta_gen == generation)
            .filter_map(|(id, b)| b.item.map(|ix| (ix, *id)))
            .collect();
        if order.is_empty() && !self.blocks.is_empty() {
            return;
        }
        self.dirty = false;
        order.sort_unstable_by_key(|(ix, _)| *ix);
        let over = self.over;
        let mut push = self.title_delta();
        let mut starts: Vec<(BlockId, f32, f32)> = Vec::with_capacity(order.len());
        for (_, id) in order {
            let Some(b) = self.blocks.get(&id) else {
                continue;
            };
            let current = f32::from(b.shift.value(over).y);
            let velocity = f32::from(b.shift.velocity(over).y);
            starts.push((id, current - push, velocity));
            push += b.delta;
        }
        for (id, from, velocity) in starts {
            if let Some(b) = self.blocks.get_mut(&id) {
                let from = point(px(0.), px(from));
                b.shift = Leg {
                    from,
                    vel: toward(from, point(px(0.), px(velocity))),
                    at: None,
                };
            }
        }
    }

    /// Stops the glide at once (a text drag took the paint, or the view restarted): the next
    /// frame paints the plain layout.
    pub fn cancel(&mut self) {
        self.clear();
        self.last_change = None;
        self.streaming = false;
        self.stepped = false;
    }

    fn clear(&mut self) {
        self.blocks.clear();
        self.change = None;
        self.column_pair = None;
        self.dirty = false;
        self.over = Duration::ZERO;
        self.column = Leg::default();
        self.width_leg = Leg::default();
    }
}

/// Paints a row moved by the animated shift (a paragraph above it changed height), without laying
/// anything out again. The value is read in prepaint, after every visible row has registered its
/// height for the frame.
pub(super) struct BlockShift {
    child: AnyElement,
    anim: Rc<RefCell<ReflowAnim>>,
    id: BlockId,
}

impl BlockShift {
    pub(super) fn wrap(
        child: impl IntoElement,
        anim: Rc<RefCell<ReflowAnim>>,
        id: BlockId,
    ) -> AnyElement {
        BlockShift {
            child: child.into_any_element(),
            anim,
            id,
        }
        .into_any_element()
    }
}

impl Element for BlockShift {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let (dx, dy) = self.anim.borrow_mut().row_offset(self.id);
        if dx.abs() < px(0.01) && dy.abs() < px(0.01) {
            self.child.prepaint(window, cx);
        } else {
            window.with_element_offset(point(dx, dy), |window| self.child.prepaint(window, cx));
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.paint(window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn glide_over() -> Duration {
        Duration::from_millis(160)
    }

    #[test]
    fn the_spring_starts_at_its_pace_and_lands_once() {
        let over = glide_over();
        let (at_zero, velocity) = spring(10., 0., over, Duration::ZERO);
        assert_eq!(at_zero, 10.);
        assert_eq!(velocity, 0.);
        let (half, v_half) = spring(10., 0., over, over / 2);
        assert!(half > 0. && half < 10., "{half}");
        assert!(v_half < 0., "moving towards the end: {v_half}");
        let (end, _) = spring(10., 0., over, over);
        assert!(end.abs() < 0.15, "{end}");
        assert_eq!(spring(10., 0., over, over * 2).0, end);
    }

    #[test]
    fn a_leg_that_never_glided_carries_nothing() {
        assert!(
            !Leg::default().carries(),
            "an untouched leg has nothing to glide"
        );
        let moved = Leg {
            from: point(px(12.), px(0.)),
            ..Leg::default()
        };
        assert!(moved.carries(), "a leg with an offset glides");
        assert!(
            !moved.landed(glide_over()),
            "and it has not landed before it starts"
        );
    }

    #[test]
    fn a_spring_never_overshoots_with_a_carried_velocity() {
        let over = glide_over();
        for v in [-400., -100., 0., 100., 400.] {
            for i in 0..=32 {
                let t = over * i / 32;
                let (x, _) = spring(20., v, over, t);
                assert!((0. - 16. ..=20. + 16.).contains(&x), "v {v} t {t:?}: {x}");
            }
        }
    }

    #[test]
    fn glyph_paint_is_bounded() {
        let entry = std::mem::size_of::<GlyphPaint>();
        assert!(entry <= 80, "GlyphPaint is {entry} B, over the 80 B bound");
        assert!(
            text_reflow::MAX_CLUSTERS * entry <= 2400 * 80,
            "a maximal paragraph's glyph table exceeds 187 KiB"
        );
    }

    /// The expansion half of the stream cost, measured (not asserted). Run with
    /// `cargo test --release -p delu-pad --bin delu-pad stream_expansion_cost -- --ignored
    /// --nocapture`; GPUI's test-only probe is debug-gated, so a release test build needs
    /// `CARGO_PROFILE_RELEASE_DEBUG_ASSERTIONS=true` (this bench does not use the probe).
    /// A maximal paragraph is 480 words by 5 clusters at the caps.
    #[test]
    #[ignore = "wall-clock bench: run with --release --ignored --nocapture"]
    fn stream_expansion_cost() {
        let words: Vec<UnitShift> = (0..480)
            .map(|i| UnitShift {
                range: i * 20..i * 20 + 16,
                by: point(px(-40. - i as f32 * 0.1), px(31.)),
                opacity: 0.8,
            })
            .collect();
        let mut glyphs: Vec<GlyphPaint> = Vec::with_capacity(2400);
        for w in 0..480 {
            for k in 0..5 {
                glyphs.push(GlyphPaint {
                    range: w * 20 + k * 3..w * 20 + k * 3 + 3,
                    unit: w,
                    dx: px(k as f32 * 9.),
                    from_at: point(px(100. + k as f32 * 9.), px(0.)),
                    to_at: point(px(60. + k as f32 * 9.), px(31.)),
                    laid_at: point(px(60. + k as f32 * 9.), px(31.)),
                    from_word: point(px(100.), px(0.)),
                    by: point(px(40.), px(-31.)),
                    opacity: 1.,
                    edge_from: 600.,
                    edge_to: 600.,
                });
            }
        }
        // Best of five batches: a single batch's mean absorbs shared-machine load spikes.
        let iters = 2000;
        let mut per_frame_us = f64::INFINITY;
        for _ in 0..5 {
            let t = std::time::Instant::now();
            for _ in 0..iters {
                expand_flow(&mut glyphs, &words, 31.);
            }
            per_frame_us = per_frame_us.min(t.elapsed().as_secs_f64() * 1e6 / iters as f64);
        }
        println!(
            "stream expansion: {per_frame_us:.1} us/frame for {} glyphs; GlyphPaint {} B, \
             maximal paragraph table {} KiB, typical 400-cluster paragraph {} KiB",
            glyphs.len(),
            std::mem::size_of::<GlyphPaint>(),
            glyphs.len() * std::mem::size_of::<GlyphPaint>() / 1024,
            400 * std::mem::size_of::<GlyphPaint>() / 1024
        );
    }
}
