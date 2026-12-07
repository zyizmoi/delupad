//! Moving a run of text by pointer: press inside a selection, pass the
//! threshold, and the selected glyphs themselves leave their place, follow
//! the pointer and sit in a gap the paragraph opens at the nearest word edge.
//! Release moves the text through
//! [`delu_doc::editor::core::Core::move_range`]; Esc, a lost window or an
//! invalid target puts everything back. The document is not edited until the
//! drop.
//!
//! The speculative paragraph layout, the exact-width gap and the per-word
//! spring live in this module; no glyph is shaped while the drag animates.

use super::core::{Pos, Selection, TITLE};
use super::text::{ReflowPaint, UnitShift};
use super::text_reflow;
use super::view::Editor;
use crate::design::motion;
use crate::model::*;
use gpui::*;
use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;
use std::time::Duration;
use web_time::Instant;

/// How far the pointer moves before a press inside a selection becomes a drag.
const ARM_PX: f32 = 3.;
/// The edge zone and speed of the page's autoscroll while dragging.
const EDGE: f32 = 20.;
const SPEED: f32 = 600.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Phase {
    /// Pressed inside the selection; the threshold has not been passed.
    Armed,
    /// The run is lifted and following the pointer.
    Moving,
    /// Esc or a lost window: the run is sliding back to its source.
    Cancelling,
}

/// The plain-text overlay used when the carried run leaves its paragraph or
/// spans several blocks. It is not a card: body face, body size, selection
/// fill, no border or shadow. Its source glyphs and fill are hidden.
#[derive(Clone)]
struct Carried {
    text: String,
    width: Pixels,
    rows: Vec<Pixels>,
    ranges: Vec<(BlockId, Range<usize>)>,
}

pub(super) struct TextDrag {
    pub source: Selection,
    pub press: Point<Pixels>,
    pub at: Point<Pixels>,
    pub phase: Phase,
    /// The last valid insertion point under the pointer.
    pub target: Option<Pos>,
    /// Pointer minus the run's top-left at the lift (window coordinates).
    pub grab: Point<Pixels>,
    /// The live reflow of the run's paragraph while it is Moving or returning.
    reflow: Option<Reflow>,
    /// The gap opened in the block under the pointer when the run is not
    /// carried by its own glyphs (another block, or a multi-block run).
    gap_reflow: Option<GapReflow>,
    /// The previous target's gap, closing while the pointer moves on.
    closing_gap: Option<GapReflow>,
    /// The plain-text carried run for the cross-block / multi-block path.
    carried: Option<Carried>,
    /// The run's own glyphs carry it (same block); false uses `carried`.
    inline: bool,
    /// One bounded wake at the spring deadline; dropped with the drag.
    snap_task: Option<Task<()>>,
}

impl TextDrag {
    fn new(source: Selection, press: Point<Pixels>) -> Self {
        TextDrag {
            source,
            press,
            at: press,
            phase: Phase::Armed,
            target: None,
            grab: Point::default(),
            reflow: None,
            gap_reflow: None,
            closing_gap: None,
            carried: None,
            inline: false,
            snap_task: None,
        }
    }
}

/// The speculative layout of one paragraph during a drag: its units, the
/// source-closed base, the current target (the base plus the gap), and the
/// per-unit offsets between the old layout and the target. Layout only; the
/// document is not edited.
struct Reflow {
    block: BlockId,
    units: Vec<text_reflow::Unit>,
    base: Vec<text_reflow::Unit>,
    run: Range<usize>,
    /// The insertion slot in `base` the gap is currently at.
    insert: usize,
    /// The slot the run came from, so a pointer over the carried run opens
    /// no second gap at the source.
    source_insert: usize,
    from: Vec<Point<Pixels>>,
    vel: Vec<Point<Pixels>>,
    to: Vec<Point<Pixels>>,
    delay: Vec<f32>,
    opacity: Vec<f32>,
    wrap: Vec<bool>,
    paint: Rc<ReflowPaint>,
    origin: Point<Pixels>,
    line_height: Pixels,
    width: Pixels,
    old_rows: u16,
    base_rows: u16,
    target_rows: u16,
    /// Blocks after the paragraph, drawn moved by the rows it opens or closes.
    after: Vec<BlockId>,
    /// The gap's slots per row, paragraph coordinates.
    gap: Vec<Bounds<Pixels>>,
    /// The run's source bounds, paragraph coordinates.
    source_rect: Bounds<Pixels>,
    /// Pointer minus the run's top-left at the lift, for following outside.
    grab: Point<Pixels>,
    /// The rows after the paragraph are drawn moved by this many pixels.
    shift: f32,
    shift_vel: f32,
    shift_to: f32,
    last: Instant,
    deadline: Instant,
    settled: bool,
}

impl Reflow {
    /// Build the speculative layout from the block's last shaped line. None
    /// for a paragraph with a hard break, an inline object, another block's
    /// run, or a unit set that cannot be laid out.
    fn start(ed: &Editor, block: BlockId, source: Selection, at: Point<Pixels>) -> Option<Self> {
        let (text, line, bounds, lh) = {
            let cache = ed.cache.borrow();
            let l = cache.get(&block)?;
            if l.lines.len() != 1 {
                return None;
            }
            (
                ed.core.text_of(block)?.text.clone(),
                l.lines[0].1.clone(),
                l.bounds,
                l.line_height,
            )
        };
        if text.contains('\n') || text.contains('\u{fffc}') {
            return None;
        }
        let (a, b) = if source.anchor.offset <= source.head.offset {
            (source.anchor.offset, source.head.offset)
        } else {
            (source.head.offset, source.anchor.offset)
        };
        let width = bounds.size.width;
        let mut units = text_reflow::units(&text, &line.unwrapped_layout, a..b);
        if units.is_empty() {
            return None;
        }
        let old_rows = text_reflow::place(&mut units, width, lh) as u16;
        let run = text_reflow::run(&units, a..b);
        if run.is_empty() {
            return None;
        }
        let mut base = units.clone();
        base.drain(run.clone());
        let base_rows = text_reflow::place(&mut base, width, lh) as u16;
        let source_insert = text_reflow::insertion(&base, units[run.start].range.start);
        let source_rect = run_rect(&units, run.clone(), lh);
        let grab = point(
            at.x - bounds.origin.x - source_rect.left(),
            at.y - bounds.origin.y - source_rect.top(),
        );
        let paint = Rc::new(ReflowPaint {
            block,
            units: Rc::new(RefCell::new(
                units
                    .iter()
                    .map(|u| UnitShift {
                        range: u.range.clone(),
                        by: Point::default(),
                        opacity: 1.,
                    })
                    .collect(),
            )),
            carried: text_reflow::hidden(&units, run.clone()),
        });
        let us = ed.core.units();
        let at_i = us.iter().position(|u| u.id == block)?;
        let after = us[at_i + 1..].iter().map(|u| u.id).collect();
        let n = units.len();
        let mut r = Reflow {
            block,
            units,
            base,
            run,
            insert: source_insert,
            source_insert,
            from: vec![Point::default(); n],
            vel: vec![Point::default(); n],
            to: vec![Point::default(); n],
            delay: vec![0.; n],
            opacity: vec![1.; n],
            wrap: vec![false; n],
            paint,
            origin: bounds.origin,
            line_height: lh,
            width,
            old_rows,
            base_rows,
            target_rows: base_rows,
            after,
            gap: vec![],
            source_rect,
            grab,
            shift: 0.,
            shift_vel: 0.,
            shift_to: 0.,
            last: Instant::now(),
            deadline: Instant::now() + Duration::from_millis(450),
            settled: false,
        };
        r.retarget(None, Some(at));
        Some(r)
    }

    fn run_unit(&self, i: usize) -> bool {
        self.run.contains(&i)
    }

    /// The insertion slot under a pointer in paragraph coordinates, using the
    /// stable source-closed base. The current gap and the source run are
    /// sticky, so the words moving under the pointer cannot move the slot.
    fn slot_at(&self, local: Point<Pixels>) -> Option<usize> {
        if self.insert != self.source_insert {
            let p = local;
            let pad = px(2.);
            if self.gap.iter().any(|b| {
                Bounds::new(
                    b.origin - point(pad, pad),
                    b.size + size(pad * 2., pad * 2.),
                )
                .contains(&p)
            }) {
                return Some(self.insert);
            }
        }
        if self.insert == self.source_insert {
            let pad = px(3.);
            let p = local;
            if Bounds::new(
                self.source_rect.origin - point(pad, pad),
                self.source_rect.size + size(pad * 2., pad * 2.),
            )
            .contains(&p)
            {
                return Some(self.source_insert);
            }
        }
        text_reflow::slot_at(
            &self.base,
            self.line_height,
            local.x,
            local.y,
            Some(self.insert),
            &self.gap,
        )
    }

    /// Whether a pointer in paragraph coordinates is over this paragraph.
    fn in_block(&self, local: Point<Pixels>) -> bool {
        // A pointer outside the text column still maps to the nearest row's
        // end; only the vertical band decides whether this block answers.
        local.y >= px(-8.) && local.y <= px(self.old_rows as f32 * f32::from(self.line_height) + 8.)
    }

    /// Redirect every unit from where it is now to its place in `target`, or
    /// to the source-closed base plus the carried run when there is no valid
    /// target. The run follows `at` while no gap is open. One set of springs;
    /// nothing queues.
    fn retarget(&mut self, target: Option<usize>, at: Option<Point<Pixels>>) {
        let (t, follow) = if let Some(insert) = target {
            self.insert = insert.min(self.base.len());
            let mut t = text_reflow::target(&self.units, self.run.clone(), self.insert);
            self.target_rows = text_reflow::place(&mut t, self.width, self.line_height) as u16;
            self.gap = self.gap_rects(&t);
            (t, None)
        } else {
            self.insert = self.source_insert;
            self.target_rows = self.base_rows;
            self.gap.clear();
            (self.base.clone(), at.map(|p| self.follow(p)))
        };
        for i in 0..self.units.len() {
            let to = if self.run_unit(i) {
                if target.is_some() {
                    t.iter()
                        .find(|u| u.range == self.units[i].range)
                        .map_or(Point::default(), |u| u.at - self.units[i].at)
                } else {
                    follow.unwrap_or_default()
                }
            } else {
                t.iter()
                    .find(|u| u.range == self.units[i].range)
                    .map_or(Point::default(), |u| u.at - self.units[i].at)
            };
            self.to[i] = to;
            self.wrap[i] = !self.run_unit(i)
                && t.iter()
                    .find(|u| u.range == self.units[i].range)
                    .is_some_and(|u| u.row != self.units[i].row);
            let dist = if self.run_unit(i) {
                0.
            } else {
                (i as f32 - self.insert as f32).abs()
            };
            self.delay[i] = (dist * 0.004).min(0.060);
            self.opacity[i] = if self.wrap[i] { 0.05 } else { 1. };
        }
        self.shift_to =
            (f32::from(self.target_rows) - f32::from(self.old_rows)) * f32::from(self.line_height);
        self.last = Instant::now();
        self.deadline = Instant::now() + Duration::from_millis(450);
        if motion::level() == motion::Level::Off {
            self.snap();
        } else {
            self.settled = false;
        }
    }

    /// The translation of the run's top-left when it follows a pointer.
    fn follow(&self, at: Point<Pixels>) -> Point<Pixels> {
        point(
            at.x - self.origin.x - self.grab.x - self.source_rect.left(),
            at.y - self.origin.y - self.grab.y - self.source_rect.top(),
        )
    }

    /// The gap slots of the run in `target`: one per row it covers.
    fn gap_rects(&self, target: &[text_reflow::Unit]) -> Vec<Bounds<Pixels>> {
        let mut rows: Vec<(u16, f32, f32)> = Vec::new();
        for u in target {
            let in_run = self.units[self.run.clone()]
                .iter()
                .any(|r| r.range == u.range);
            if !in_run {
                continue;
            }
            let x = f32::from(u.at.x);
            let w = f32::from(u.width);
            match rows.iter_mut().find(|(r, _, _)| *r == u.row) {
                Some((_, lo, hi)) => {
                    *lo = lo.min(x);
                    *hi = hi.max(x + w);
                }
                None => rows.push((u.row, x, x + w)),
            }
        }
        rows.into_iter()
            .map(|(row, lo, hi)| {
                Bounds::new(
                    point(px(lo), px(row as f32 * f32::from(self.line_height) + 2.)),
                    size(px(hi - lo), self.line_height - px(4.)),
                )
            })
            .collect()
    }

    /// Put every unit at its target now, for reduced motion and the final
    /// frame. No bounce, no fade.
    fn snap(&mut self) {
        for i in 0..self.units.len() {
            self.from[i] = self.to[i];
            self.vel[i] = Point::default();
            self.opacity[i] = 1.;
        }
        self.shift = self.shift_to;
        self.shift_vel = 0.;
        self.settled = true;
        let mut paint = self.paint.units.borrow_mut();
        for (i, s) in paint.iter_mut().enumerate() {
            s.by = self.from[i];
            s.opacity = 1.;
        }
    }

    /// Step the springs and write the eased offsets into the paint table.
    fn frame(&mut self) -> bool {
        if self.settled {
            return false;
        }
        if motion::level() == motion::Level::Off {
            self.snap();
            return false;
        }
        let now = Instant::now();
        if now >= self.deadline {
            self.snap();
            return false;
        }
        let dt = (now - self.last).as_secs_f32().min(0.04);
        self.last = now;
        let lh = f32::from(self.line_height);
        let k: f32 = 260.;
        let c = 2. * 0.70 * k.sqrt();
        let mut moving = false;
        let mut paint = self.paint.units.borrow_mut();
        for i in 0..self.units.len() {
            if self.delay[i] > 0. {
                self.delay[i] -= dt;
                moving = true;
            } else {
                let ax = -k * (f32::from(self.from[i].x) - f32::from(self.to[i].x))
                    - c * f32::from(self.vel[i].x);
                let ay = -k * (f32::from(self.from[i].y) - f32::from(self.to[i].y))
                    - c * f32::from(self.vel[i].y);
                self.vel[i].x += px(ax * dt);
                self.vel[i].y += px(ay * dt);
                self.from[i].x += self.vel[i].x * dt;
                self.from[i].y += self.vel[i].y * dt;
                let near = (f32::from(self.from[i].x) - f32::from(self.to[i].x)).abs() < 0.06
                    && (f32::from(self.from[i].y) - f32::from(self.to[i].y)).abs() < 0.06
                    && f32::from(self.vel[i].x).abs() < 0.08
                    && f32::from(self.vel[i].y).abs() < 0.08;
                if near {
                    self.from[i] = self.to[i];
                    self.vel[i] = Point::default();
                } else {
                    moving = true;
                }
            }
            self.opacity[i] = if self.wrap[i] {
                let d = (f32::from(self.from[i].y) - f32::from(self.to[i].y)).abs();
                (1. - d / (lh * 1.2)).clamp(0.05, 1.)
            } else {
                1.
            };
            if let Some(s) = paint.get_mut(i) {
                s.by = self.from[i];
                s.opacity = self.opacity[i];
            }
        }
        let ax = -k * (self.shift - self.shift_to) - c * self.shift_vel;
        self.shift_vel += ax * dt;
        self.shift += self.shift_vel * dt;
        if (self.shift - self.shift_to).abs() < 0.06 && self.shift_vel.abs() < 0.08 {
            self.shift = self.shift_to;
            self.shift_vel = 0.;
        } else {
            moving = true;
        }
        self.settled = !moving;
        moving
    }
}

/// A target block's speculative gap: the block's own units, a synthetic
/// gap of the carried width at the pointer's slot, and per-unit springs.
/// The carried text is a separate plain-text overlay; this struct only opens
/// the hole and moves the block's words.
struct GapReflow {
    block: BlockId,
    text: String,
    units: Vec<text_reflow::Unit>,
    gap_rows: Vec<Pixels>,
    from: Vec<Point<Pixels>>,
    vel: Vec<Point<Pixels>>,
    to: Vec<Point<Pixels>>,
    delay: Vec<f32>,
    opacity: Vec<f32>,
    wrap: Vec<bool>,
    paint: Rc<ReflowPaint>,
    origin: Point<Pixels>,
    line_height: Pixels,
    glyph_dy: Pixels,
    width: Pixels,
    old_rows: u16,
    target_rows: u16,
    after: Vec<BlockId>,
    gap: Vec<Bounds<Pixels>>,
    insert: usize,
    shift: f32,
    shift_vel: f32,
    shift_to: f32,
    last: Instant,
    deadline: Instant,
    settled: bool,
}

impl GapReflow {
    fn start(ed: &Editor, block: BlockId, gap_rows: Vec<Pixels>) -> Option<Self> {
        let (text, units, bounds, lh, glyph_dy) = {
            let cache = ed.cache.borrow();
            let l = cache.get(&block)?;
            if l.lines.len() != 1 {
                return None;
            }
            let text = ed.core.text_of(block)?.text.clone();
            let line = &l.lines[0].1.unwrapped_layout;
            let units = text_reflow::units_painted(&text, line, l, 0..0);
            let glyph_dy = (l.line_height - line.ascent - line.descent) / 2. + line.ascent;
            (text, units, l.bounds, l.line_height, glyph_dy)
        };
        if text.contains('\n') || text.contains('\u{fffc}') {
            return None;
        }
        let width = bounds.size.width;
        let units = units;
        if units.is_empty() {
            return None;
        }
        let old_rows = units.iter().map(|u| u.row).max().map_or(1, |r| r + 1);
        let paint = Rc::new(ReflowPaint {
            block,
            units: Rc::new(RefCell::new(
                units
                    .iter()
                    .map(|u| UnitShift {
                        range: u.range.clone(),
                        by: Point::default(),
                        opacity: 1.,
                    })
                    .collect(),
            )),
            carried: 0..0,
        });
        let us = ed.core.units();
        let at_i = us.iter().position(|u| u.id == block)?;
        let after = us[at_i + 1..].iter().map(|u| u.id).collect();
        let n = units.len();
        let mut g = GapReflow {
            block,
            text,
            units,
            gap_rows: if gap_rows.is_empty() {
                vec![px(48.)]
            } else {
                gap_rows
            },
            from: vec![Point::default(); n],
            vel: vec![Point::default(); n],
            to: vec![Point::default(); n],
            delay: vec![0.; n],
            opacity: vec![1.; n],
            wrap: vec![false; n],
            paint,
            origin: bounds.origin,
            glyph_dy,
            line_height: lh,
            width,
            old_rows,
            target_rows: old_rows,
            after,
            gap: vec![],
            insert: 0,
            shift: 0.,
            shift_vel: 0.,
            shift_to: 0.,
            last: Instant::now(),
            deadline: Instant::now() + Duration::from_millis(450),
            settled: true,
        };
        g.retarget(0);
        Some(g)
    }

    fn slot_at(&self, local: Point<Pixels>) -> Option<usize> {
        text_reflow::slot_at_word_edge(
            &self.units,
            &self.text,
            self.line_height,
            local.x,
            local.y,
            Some(self.insert),
            &self.gap,
        )
    }

    fn in_block(&self, local: Point<Pixels>) -> bool {
        // A pointer outside the text column still maps to the nearest row's
        // end; only the vertical band decides whether this block answers.
        local.y >= px(-8.) && local.y <= px(self.old_rows as f32 * f32::from(self.line_height) + 8.)
    }

    fn retarget(&mut self, insert: usize) {
        if insert == self.insert && !self.gap.is_empty() {
            return;
        }
        self.insert = insert.min(self.units.len());
        let t = text_reflow::place_gap(
            &self.units,
            self.insert,
            &self.gap_rows,
            self.width,
            self.line_height,
        );
        self.target_rows = t.iter().map(|u| u.row).max().map_or(1, |r| r + 1);
        self.gap = t
            .iter()
            .filter(|u| u.range.start == usize::MAX)
            .map(|u| {
                Bounds::new(
                    point(u.at.x, u.at.y + self.glyph_dy),
                    size(u.width, self.line_height),
                )
            })
            .collect();
        for i in 0..self.units.len() {
            let u = &self.units[i];
            let to = t
                .iter()
                .find(|t| t.range == u.range)
                .map_or(Point::default(), |t| t.at - u.at);
            self.to[i] = to;
            self.wrap[i] = t
                .iter()
                .find(|t| t.range == u.range)
                .is_some_and(|t| t.row != u.row);
            let dist = (i as f32 - self.insert as f32).abs();
            self.delay[i] = (dist * 0.004).min(0.060);
            self.opacity[i] = if self.wrap[i] { 0.05 } else { 1. };
        }
        self.shift_to =
            (f32::from(self.target_rows) - f32::from(self.old_rows)) * f32::from(self.line_height);
        self.last = Instant::now();
        self.deadline = Instant::now() + Duration::from_millis(450);
        if motion::level() == motion::Level::Off {
            self.snap();
        } else {
            self.settled = false;
        }
    }

    /// Animate the gap closed while the pointer is off any text block.
    fn close(&mut self) {
        if self.gap.is_empty() && self.to.iter().all(|p| *p == Point::default()) {
            return;
        }
        self.gap.clear();
        self.insert = 0;
        self.target_rows = self.old_rows;
        for i in 0..self.units.len() {
            self.to[i] = Point::default();
            self.wrap[i] = false;
        }
        self.shift_to = 0.;
        self.last = Instant::now();
        self.deadline = Instant::now() + Duration::from_millis(450);
        if motion::level() == motion::Level::Off {
            self.snap();
        } else {
            self.settled = false;
        }
    }

    fn snap(&mut self) {
        for i in 0..self.units.len() {
            self.from[i] = self.to[i];
            self.vel[i] = Point::default();
            self.opacity[i] = 1.;
        }
        self.shift = self.shift_to;
        self.shift_vel = 0.;
        self.settled = true;
        let mut paint = self.paint.units.borrow_mut();
        for (i, s) in paint.iter_mut().enumerate() {
            s.by = self.from[i];
            s.opacity = 1.;
        }
    }

    fn frame(&mut self) -> bool {
        if self.settled {
            return false;
        }
        if motion::level() == motion::Level::Off {
            self.snap();
            return false;
        }
        let now = Instant::now();
        if now >= self.deadline {
            self.snap();
            return false;
        }
        let dt = (now - self.last).as_secs_f32().min(0.04);
        self.last = now;
        let lh = f32::from(self.line_height);
        let k: f32 = 260.;
        let c = 2. * 0.70 * k.sqrt();
        let mut moving = false;
        let mut paint = self.paint.units.borrow_mut();
        for i in 0..self.units.len() {
            if self.delay[i] > 0. {
                self.delay[i] -= dt;
                moving = true;
            } else {
                let ax = -k * (f32::from(self.from[i].x) - f32::from(self.to[i].x))
                    - c * f32::from(self.vel[i].x);
                let ay = -k * (f32::from(self.from[i].y) - f32::from(self.to[i].y))
                    - c * f32::from(self.vel[i].y);
                self.vel[i].x += px(ax * dt);
                self.vel[i].y += px(ay * dt);
                self.from[i].x += self.vel[i].x * dt;
                self.from[i].y += self.vel[i].y * dt;
                let near = (f32::from(self.from[i].x) - f32::from(self.to[i].x)).abs() < 0.06
                    && (f32::from(self.from[i].y) - f32::from(self.to[i].y)).abs() < 0.06
                    && f32::from(self.vel[i].x).abs() < 0.08
                    && f32::from(self.vel[i].y).abs() < 0.08;
                if near {
                    self.from[i] = self.to[i];
                    self.vel[i] = Point::default();
                } else {
                    moving = true;
                }
            }
            self.opacity[i] = if self.wrap[i] {
                let d = (f32::from(self.from[i].y) - f32::from(self.to[i].y)).abs();
                (1. - d / (lh * 1.2)).clamp(0.05, 1.)
            } else {
                1.
            };
            if let Some(s) = paint.get_mut(i) {
                s.by = self.from[i];
                s.opacity = self.opacity[i];
            }
        }
        let ax = -k * (self.shift - self.shift_to) - c * self.shift_vel;
        self.shift_vel += ax * dt;
        self.shift += self.shift_vel * dt;
        if (self.shift - self.shift_to).abs() < 0.06 && self.shift_vel.abs() < 0.08 {
            self.shift = self.shift_to;
            self.shift_vel = 0.;
        } else {
            moving = true;
        }
        self.settled = !moving;
        moving
    }
}

fn run_rect(units: &[text_reflow::Unit], run: Range<usize>, lh: Pixels) -> Bounds<Pixels> {
    let Some(first) = units.get(run.start) else {
        return Bounds::default();
    };
    let mut lo = first.at;
    let mut hi = point(first.at.x + first.width, first.at.y + lh);
    for u in &units[run] {
        lo.x = lo.x.min(u.at.x);
        lo.y = lo.y.min(u.at.y);
        hi.x = hi.x.max(u.at.x + u.width);
        hi.y = hi.y.max(u.at.y + lh);
    }
    Bounds::from_corners(lo, hi)
}

impl Editor {
    fn reflow_of(&self, id: BlockId) -> Option<&Reflow> {
        self.text_drag
            .as_ref()?
            .reflow
            .as_ref()
            .filter(|r| r.block == id)
    }

    /// The live reflow of `id` for this frame, when the drag moves its words.
    pub(super) fn text_reflow_paint(&self, id: BlockId) -> Option<Rc<ReflowPaint>> {
        let d = self.text_drag.as_ref()?;
        if !d.inline {
            // Close the source block when the target is another block; a
            // same-block carried run keeps the block still (one paint table
            // cannot hold both the close and the gap).
            let same = d.gap_reflow.as_ref().is_some_and(|g| g.block == id);
            if !same && let Some(r) = d.reflow.as_ref().filter(|r| r.block == id) {
                return Some(r.paint.clone());
            }
        }
        if let Some(g) = d.gap_reflow.as_ref().filter(|g| g.block == id) {
            return Some(g.paint.clone());
        }
        if let Some(g) = d.closing_gap.as_ref().filter(|g| g.block == id) {
            return Some(g.paint.clone());
        }
        if d.inline {
            self.reflow_of(id).map(|r| r.paint.clone())
        } else {
            None
        }
    }

    /// The source run hidden for the plain-text carried path; the inline path
    /// paints its own glyphs and hides nothing.
    pub(super) fn text_reflow_hidden(&self, id: BlockId) -> Option<Range<usize>> {
        let d = self.text_drag.as_ref()?;
        if d.inline {
            return None;
        }
        d.carried
            .as_ref()?
            .ranges
            .iter()
            .find(|(b, _)| *b == id)
            .map(|(_, r)| r.clone())
    }

    /// How far a block after the paragraph is drawn moved by the rows the
    /// reflow opens or closes, on the same spring as the words.
    pub(super) fn text_reflow_shift(&self, id: BlockId) -> Option<((f32, f32), f32)> {
        let d = self.text_drag.as_ref()?;
        let mut shift = d
            .reflow
            .as_ref()
            .filter(|r| r.after.contains(&id))
            .map_or(0., |r| r.shift);
        shift += d
            .gap_reflow
            .as_ref()
            .filter(|g| g.after.contains(&id))
            .map_or(0., |g| g.shift);
        shift += d
            .closing_gap
            .as_ref()
            .filter(|g| g.after.contains(&id))
            .map_or(0., |g| g.shift);
        (shift.abs() > 0.5).then_some(((0., shift), 0.))
    }

    /// Step the reflow once a frame. True while another frame is due.
    pub(super) fn tick_text_reflow(&mut self) -> bool {
        let Some(d) = self.text_drag.as_mut() else {
            return false;
        };
        let mut moving = false;
        if d.inline {
            if let Some(r) = d.reflow.as_mut() {
                moving |= r.frame();
            }
        } else {
            let same = d
                .gap_reflow
                .as_ref()
                .zip(d.reflow.as_ref())
                .is_some_and(|(g, r)| g.block == r.block);
            if !same && let Some(r) = d.reflow.as_mut() {
                moving |= r.frame();
            }
            if let Some(g) = d.gap_reflow.as_mut() {
                moving |= g.frame();
            }
        }
        let mut closing_settled = false;
        if let Some(g) = d.closing_gap.as_mut() {
            moving |= g.frame();
            closing_settled = g.settled;
        }
        if closing_settled {
            d.closing_gap = None;
        }
        let done = !moving && d.phase == Phase::Cancelling;
        if done {
            self.text_drag = None;
            self.touch_lift = false;
            self.drag_at = None;
            self.drag_scrolled = None;
            self.drag_active = None;
            self.toolbar_hidden = false;
        }
        moving
    }

    /// Whether a press at `pos` can take the run under it: a non-empty text
    /// selection, plain pointer, and a block that can move text. The title,
    /// code, tables, atomic blocks and an open composition keep their old
    /// click behaviour.
    pub(super) fn can_arm_text_drag(&self, pos: Pos) -> bool {
        !self.read_only
            && self.text_drag.is_none()
            && self.marked.is_none()
            && !self.core.sel.is_collapsed()
            && self.core.block_sel.is_none()
            && self.core.cell_sel.is_none()
            && self.core.selection_holds(pos)
            && pos.block != TITLE
            && self.core.text_of(pos.block).is_some()
            && !self.core.is_code(pos.block)
            && !self.core.is_in_table(pos.block)
            && self.core.sel.anchor.block != TITLE
            && self.core.sel.head.block != TITLE
    }

    /// A press inside the selection arms a move. A release without moving
    /// collapses to the press, as a click does.
    pub(super) fn arm_text_drag(
        &mut self,
        _pos: Pos,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.core.clear_block_sel();
        self.goal_x = None;
        self.dragging = false;
        self.marquee = None;
        self.gap_press = None;
        self.text_drag = Some(TextDrag::new(self.core.sel, at));
        self.restart_blink(window, cx);
    }

    pub(crate) fn text_drag_active(&self) -> bool {
        self.text_drag.is_some()
    }

    /// The carried run keeps its selection fill in its own paragraph; the
    /// per-word offsets move that fill with the glyphs.
    pub(super) fn text_drag_covers(&self, id: BlockId) -> bool {
        self.text_drag
            .as_ref()
            .filter(|d| !d.inline)
            .and_then(|d| d.carried.as_ref())
            .is_some_and(|c| c.ranges.iter().any(|(b, _)| *b == id))
    }

    /// The source run's painted window bounds before the lift.
    fn selection_bounds(&self) -> Option<Bounds<Pixels>> {
        let us = self.core.units();
        let (a, b) = self.core.ordered_in(&us);
        let ia = us.iter().position(|u| u.id == a.block)?;
        let ib = us.iter().position(|u| u.id == b.block)?;
        let mut out: Option<Bounds<Pixels>> = None;
        for u in &us[ia.min(ib)..=ia.max(ib)] {
            if !u.text {
                continue;
            }
            let Some(r) = self.core.range_in(u.id, &us) else {
                continue;
            };
            if let Some(l) = self.cache.borrow().get(&u.id) {
                for rect in l.rects_for(r) {
                    out = Some(match out {
                        Some(o) => Bounds::from_corners(
                            point(o.left().min(rect.left()), o.top().min(rect.top())),
                            point(o.right().max(rect.right()), o.bottom().max(rect.bottom())),
                        ),
                        None => rect,
                    });
                }
            }
        }
        out
    }

    /// The run as plain text, its source ranges and the widest row it covers.
    /// Used when the run leaves its paragraph or spans several blocks.
    fn selection_carried(&self) -> Option<Carried> {
        let text = self.core.selected_text().replace('\n', " ");
        if text.trim().is_empty() {
            return None;
        }
        let us = self.core.units();
        let (a, b) = self.core.ordered_in(&us);
        let ia = us.iter().position(|u| u.id == a.block)?;
        let ib = us.iter().position(|u| u.id == b.block)?;
        let mut ranges = vec![];
        let mut rows = vec![];
        let mut width = px(0.);
        for u in &us[ia.min(ib)..=ia.max(ib)] {
            if !u.text {
                continue;
            }
            let Some(r) = self.core.range_in(u.id, &us) else {
                continue;
            };
            if let Some(l) = self.cache.borrow().get(&u.id) {
                for b in l.rects_for(r.clone()) {
                    width = width.max(b.size.width);
                    rows.push(b.size.width);
                }
            }
            ranges.push((u.id, r));
        }
        if ranges.is_empty() {
            return None;
        }
        Some(Carried {
            text,
            width: width.max(px(48.)),
            rows,
            ranges,
        })
    }

    /// One timer at the spring deadline: a browser that stops delivering
    /// frames at rest still lands the reflow, then stops.
    fn schedule_snap(&mut self, cx: &mut Context<Self>) {
        if motion::level() == motion::Level::Off {
            return;
        }
        let task = cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(470))
                .await;
            let _ = this.update(cx, |e, cx| {
                let Some(d) = e.text_drag.as_mut() else {
                    return;
                };
                d.snap_task = None;
                let mut changed = false;
                if let Some(r) = d.reflow.as_mut()
                    && !r.settled
                {
                    r.snap();
                    changed = true;
                }
                if let Some(g) = d.gap_reflow.as_mut()
                    && !g.settled
                {
                    g.snap();
                    changed = true;
                }
                if let Some(g) = d.closing_gap.as_mut()
                    && !g.settled
                {
                    g.snap();
                    changed = true;
                }
                d.closing_gap = None;
                if changed {
                    cx.notify();
                }
            });
        });
        if let Some(d) = self.text_drag.as_mut() {
            d.snap_task = Some(task);
        }
    }

    /// Lift an armed run now: the pointer threshold (or a touch long press)
    /// has been passed. Starts the speculative reflow; the run's own glyphs
    /// close the source and follow the pointer, so no card is created.
    pub(crate) fn lift_text_drag(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        if self
            .text_drag
            .as_ref()
            .is_none_or(|d| d.phase != Phase::Armed)
        {
            return;
        }
        let Some(d) = self.text_drag.as_ref() else {
            return;
        };
        let (source, press) = (d.source, d.press);
        let reflow = (source.anchor.block == source.head.block)
            .then(|| Reflow::start(self, source.anchor.block, source, press))
            .flatten();
        let carried = self.selection_carried();
        let grab = self
            .selection_bounds()
            .map_or(Point::default(), |b| press - b.origin);
        let inline = reflow.is_some() && carried.as_ref().is_none_or(|c| c.rows.len() <= 1);
        if let Some(d) = self.text_drag.as_mut() {
            d.at = at;
            d.grab = grab;
            d.phase = Phase::Moving;
            d.reflow = reflow;
            d.carried = carried;
            d.inline = inline;
            d.gap_reflow = None;
            d.closing_gap = None;
        }
        self.menu = None;
        self.slash = None;
        self.toolbar_hidden = true;
        self.update_text_drag_target(at, cx);
        self.schedule_snap(cx);
    }

    pub(crate) fn text_drag_move(
        &mut self,
        at: Point<Pixels>,
        pressed: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((press, phase)) = self.text_drag.as_ref().map(|d| (d.press, d.phase)) else {
            return;
        };
        if let Some(d) = self.text_drag.as_mut() {
            d.at = at;
        }
        self.drag_at = Some(at);
        if !pressed {
            return self.drop_text_drag(Some(at), window, cx);
        }
        if phase == Phase::Cancelling {
            return;
        }
        if phase == Phase::Armed {
            let delta = at - press;
            if f32::from(delta.x).hypot(f32::from(delta.y)) < ARM_PX {
                return;
            }
            self.lift_text_drag(at, cx);
            return;
        }
        self.update_text_drag_target(at, cx);
        self.schedule_snap(cx);
        cx.notify();
    }

    /// The insertion point under `at` from the stable source-closed layout,
    /// or from the ordinary text hit test when this paragraph has no reflow.
    fn text_drag_target_at(&self, at: Point<Pixels>) -> Option<Pos> {
        let d = self.text_drag.as_ref()?;
        if d.phase != Phase::Moving {
            return None;
        }
        if !d.inline {
            if let Some(g) = d.gap_reflow.as_ref() {
                let local = at - g.origin;
                if !g.in_block(local) {
                    return None;
                }
                let slot = g.slot_at(local)?;
                let text_len = self.core.text_of(g.block).map_or(0, |t| t.text.len());
                let pos = Pos::new(g.block, text_reflow::offset_at(&g.units, text_len, slot));
                return self
                    .core
                    .can_move_range((d.source.anchor, d.source.head), pos)
                    .then_some(pos);
            }
        } else if let Some(r) = d.reflow.as_ref() {
            let local = at - r.origin;
            if r.in_block(local) {
                let slot = r.slot_at(local)?;
                let text_len = self.core.text_of(r.block).map_or(0, |t| t.text.len());
                let pos = Pos::new(r.block, text_reflow::offset_at(&r.base, text_len, slot));
                if slot == r.source_insert {
                    return None;
                }
                if self
                    .core
                    .can_move_range((d.source.anchor, d.source.head), pos)
                {
                    return Some(pos);
                }
                return None;
            }
        }
        self.pos_at(at).map(|(p, _)| p).filter(|p| {
            self.core
                .can_move_range((d.source.anchor, d.source.head), *p)
        })
    }

    /// Update the target, the gap and the carried run. The hit test reads the
    /// source-closed base, never the moved words; a pointer inside the open
    /// gap keeps its slot, and past a row's end maps to that row's end.
    pub(super) fn update_text_drag_target(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        // Autoscroll moves the paragraph under the pointer; the speculative
        // layouts are relative to their block, so only the window origin
        // changes.
        let origins: Vec<(BlockId, Point<Pixels>)> = {
            let Some(d) = self.text_drag.as_ref() else {
                return;
            };
            let mut blocks = vec![];
            if let Some(r) = d.reflow.as_ref() {
                blocks.push(r.block);
            }
            if let Some(g) = d.gap_reflow.as_ref() {
                blocks.push(g.block);
            }
            blocks
                .into_iter()
                .filter_map(|block| {
                    self.cache
                        .borrow()
                        .get(&block)
                        .map(|l| (block, l.bounds.origin))
                })
                .collect()
        };
        if let Some(d) = self.text_drag.as_mut() {
            for (block, origin) in origins {
                if let Some(r) = d.reflow.as_mut().filter(|r| r.block == block) {
                    r.origin = origin;
                }
                if let Some(g) = d.gap_reflow.as_mut().filter(|g| g.block == block) {
                    g.origin = origin;
                }
            }
        }

        let (source_block, can_inline, mut inline) = {
            let Some(d) = self.text_drag.as_ref() else {
                return;
            };
            (d.source.anchor.block, d.reflow.is_some(), d.inline)
        };
        let target_block = self.pos_at(at).map(|(p, _)| p.block);
        if inline && target_block != Some(source_block) {
            inline = false;
        }
        if !inline && can_inline && target_block == Some(source_block) {
            inline = true;
        }
        if let Some(d) = self.text_drag.as_mut() {
            let was_inline = d.inline;
            d.inline = inline;
            if inline {
                let old = d.gap_reflow.take();
                if let Some(mut old) = old {
                    old.close();
                    d.closing_gap = Some(old);
                }
            } else if was_inline && let Some(r) = d.reflow.as_mut() {
                r.retarget(None, None);
            }
        }
        let carried = self
            .text_drag
            .as_ref()
            .filter(|d| !d.inline)
            .and_then(|d| d.carried.as_ref())
            .cloned();
        if let Some(carried) = carried {
            let source = self.text_drag.as_ref().unwrap().source;
            let mut target_block = self.pos_at(at).map(|(p, _)| p.block).filter(|b| {
                *b != TITLE
                    && self.core.text_of(*b).is_some()
                    && !self.core.is_code(*b)
                    && !self.core.is_in_table(*b)
            });
            if target_block.is_none() {
                // Outside the text column: the nearest text block on the
                // pointer's row still answers, and its slot is the row end.
                let bb = self.block_bounds.borrow();
                target_block = bb
                    .iter()
                    .filter(|(id, b)| {
                        b.top() <= at.y
                            && at.y <= b.bottom()
                            && **id != TITLE
                            && self.core.text_of(**id).is_some()
                            && !self.core.is_code(**id)
                            && !self.core.is_in_table(**id)
                    })
                    .min_by_key(|(_, b)| {
                        let d = at.y - b.center().y;
                        f32::from(d).abs() as i32
                    })
                    .map(|(id, _)| *id);
            }
            let mut target = None;
            if let Some(block) = target_block {
                let need_start = self
                    .text_drag
                    .as_ref()
                    .and_then(|d| d.gap_reflow.as_ref())
                    .is_none_or(|g| g.block != block);
                if need_start {
                    let g = GapReflow::start(self, block, carried.rows.clone());
                    if let Some(d) = self.text_drag.as_mut() {
                        let old = d.gap_reflow.take();
                        if let Some(mut old) = old {
                            old.close();
                            d.closing_gap = Some(old);
                        }
                        d.gap_reflow = g;
                    }
                }
                let (block, slot) =
                    if let Some(g) = self.text_drag.as_mut().and_then(|d| d.gap_reflow.as_mut()) {
                        let local = at - g.origin;
                        if g.in_block(local) {
                            let slot = g.slot_at(local);
                            if let Some(slot) = slot {
                                g.retarget(slot);
                            }
                            (g.block, slot)
                        } else {
                            g.close();
                            (g.block, None)
                        }
                    } else {
                        (block, None)
                    };
                if let Some(slot) = slot {
                    let text_len = self.core.text_of(block).map_or(0, |t| t.text.len());
                    let (pos, end_pos) = {
                        let g = self
                            .text_drag
                            .as_ref()
                            .and_then(|d| d.gap_reflow.as_ref())
                            .expect("the gap just retargeted");
                        let local = at - g.origin;
                        let pos =
                            Pos::new(g.block, text_reflow::offset_at(&g.units, text_len, slot));
                        // At a column edge the painted caret is the word edge;
                        // the unit-based slot can land after the first word.
                        let pos = self
                            .pos_at(at)
                            .map(|(p, _)| p)
                            .filter(|p| p.block == g.block && p.offset == 0)
                            .unwrap_or(pos);
                        // A gap is already painted: a refused edit falls back
                        // to this row's end, never to a cancel.
                        let end_slot = g.slot_at(point(px(1_000_000.), local.y)).unwrap_or(slot);
                        let end_pos = Pos::new(
                            g.block,
                            text_reflow::offset_at(&g.units, text_len, end_slot),
                        );
                        (pos, end_pos)
                    };
                    let target_pos = if self.core.can_move_range((source.anchor, source.head), pos)
                    {
                        pos
                    } else {
                        end_pos
                    };
                    target = Some(target_pos);
                    if let Some(g) = self.text_drag.as_mut().and_then(|d| d.gap_reflow.as_mut()) {
                        let insert = text_reflow::insertion(&g.units, target_pos.offset);
                        if g.insert != insert {
                            g.retarget(insert);
                        }
                    }
                }
            } else if let Some(d) = self.text_drag.as_mut()
                && let Some(mut old) = d.gap_reflow.take()
            {
                old.close();
                d.closing_gap = Some(old);
            }
            if let Some(d) = self.text_drag.as_mut() {
                d.target = target;
            }
            cx.notify();
            return;
        }

        let target = self.text_drag_target_at(at);
        let Some(d) = self.text_drag.as_mut() else {
            return;
        };
        d.target = target;
        if let Some(r) = d.reflow.as_mut() {
            if target.is_some() {
                let local = at - r.origin;
                if r.in_block(local) {
                    let slot = r.slot_at(local).unwrap_or(r.source_insert);
                    if r.insert != slot || r.gap.is_empty() {
                        r.retarget(Some(slot), Some(at));
                    }
                } else {
                    r.retarget(None, Some(at));
                }
            } else {
                // The source itself is a valid preview target even when the
                // edit would be a no-op: open the gap under the pointer so
                // the run never paints over its own words.
                let local = at - r.origin;
                if r.in_block(local)
                    && let Some(slot) = r.slot_at(local)
                {
                    r.retarget(Some(slot), Some(at));
                } else {
                    r.retarget(None, Some(at));
                }
            }
        }
        self.schedule_snap(cx);
        cx.notify();
    }

    /// A key before a possible drag has moved finishes the press as a click:
    /// the caret lands at the press point and no run stays armed. This is what
    /// a mouse up does on a platform that delivered it late.
    pub(super) fn settle_armed_text_drag(&mut self, cx: &mut Context<Self>) {
        if !self
            .text_drag
            .as_ref()
            .is_some_and(|d| d.phase == Phase::Armed)
        {
            return;
        }
        let Some(d) = self.text_drag.take() else {
            return;
        };
        if let Some((p, row_end)) = self.pos_at(d.press) {
            self.set_caret(p, false);
            self.caret_row_end = row_end.then_some((p.block, p.offset));
            self.goal_x = None;
        }
        self.drag_at = None;
        self.drag_scrolled = None;
        self.drag_active = None;
        self.dragging = false;
        cx.notify();
    }

    /// Pointer up (or a cancel with `None`). A valid target is one edit; an
    /// armed press that never moved collapses to a caret. The target is the
    /// same stable slot the gap showed, not a second hit test on the moved
    /// words.
    pub(crate) fn drop_text_drag(
        &mut self,
        at: Option<Point<Pixels>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let phase = self.text_drag.as_ref().map(|d| d.phase);
        if phase == Some(Phase::Cancelling) {
            return;
        }
        let target = match phase {
            Some(Phase::Moving) => self.text_drag.as_ref().and_then(|d| d.target),
            _ => None,
        };
        let Some(d) = self.text_drag.take() else {
            return;
        };
        self.touch_lift = false;
        self.drag_at = None;
        self.drag_scrolled = None;
        self.drag_active = None;
        if let Some(at) = at {
            if d.phase == Phase::Armed {
                if let Some((p, row_end)) = self.pos_at(at) {
                    let text = self
                        .core
                        .text_of(p.block)
                        .map(|t| t.text.clone())
                        .unwrap_or_default();
                    self.set_caret(p, false);
                    self.caret_row_end = row_end.then_some((p.block, p.offset));
                    self.goal_x = None;
                    if text.is_empty() {
                        self.caret_row_end = None;
                    }
                }
            } else if let Some(target) = target {
                let source = (d.source.anchor, d.source.head);
                let moved = if d.source.anchor.block != d.source.head.block {
                    self.core.move_range_inline(source, target)
                } else {
                    self.core.move_range(source, target)
                };
                if moved.is_some() {
                    self.changed_preserving_viewport(window, cx);
                } else {
                    cx.notify();
                }
            } else {
                // The run goes back where it was; the selection never changed.
                cx.notify();
            }
        }
        self.toolbar_hidden = false;
        cx.notify();
    }

    /// The carried run's painted window bounds: pointer minus grab, one line,
    /// clamped only to the window. The margin and the block are not limits
    /// while held; a run wider than the room to its right may overlap them.
    fn carried_window_bounds(&self, win: Bounds<Pixels>) -> Option<Bounds<Pixels>> {
        let d = self.text_drag.as_ref()?;
        if d.phase != Phase::Moving || d.inline {
            return None;
        }
        let c = d.carried.as_ref()?;
        let line = px(crate::editor_theme::body_line());
        let w = c.width.min(win.size.width);
        let h = line;
        let mut x = d.at.x - d.grab.x;
        let mut y = d.at.y - d.grab.y;
        x = x.max(win.left()).min((win.right() - w).max(win.left()));
        y = y.max(win.top()).min((win.bottom() - h).max(win.top()));
        Some(Bounds::new(point(x, y), size(w, h)))
    }

    /// The carried run when it is not painted by its own paragraph glyphs.
    /// Body face, body size and selection fill; no border, shadow or card.
    pub(super) fn text_drag_overlay(&self, window: &Window) -> Option<AnyElement> {
        let c = self.text_drag.as_ref()?.carried.as_ref()?;
        let b = self.carried_window_bounds(window.bounds())?;
        let origin = self.content_origin.get();
        let text = div()
            .absolute()
            .left(b.left() - origin.x)
            .top(b.top() - origin.y)
            .w(b.size.width)
            .font_family(crate::editor_theme::body_font())
            .text_size(px(crate::editor_theme::body_size()))
            .line_height(px(crate::editor_theme::body_line()))
            .whitespace_nowrap()
            .text_color(crate::feishu_theme::Theme::text())
            .bg(crate::feishu_theme::Theme::selection().opacity(0.38))
            .child(SharedString::from(c.text.clone()));
        Some(deferred(text).with_priority(4).into_any_element())
    }

    /// A window that lost focus cannot animate; drop the drag state at once.
    pub(crate) fn abandon_text_drag(&mut self, cx: &mut Context<Self>) {
        if self.text_drag.take().is_none() {
            return;
        }
        self.touch_lift = false;
        self.drag_at = None;
        self.drag_scrolled = None;
        self.drag_active = None;
        self.toolbar_hidden = false;
        cx.notify();
    }

    /// Esc, a lost window or a pointer cancel: no edit, the selection is the
    /// one from before the lift. The state change is deferred: an action
    /// handler runs inside the window's input update, and starting the
    /// return frame from there re-enters the same update (QA 61 F1).
    pub(crate) fn cancel_text_drag(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.defer_in(window, |e, window, cx| e.cancel_text_drag_now(window, cx));
    }

    /// Esc animates the run home; an inactive window has no frames to animate
    /// in and clears at once. Runs after the input dispatch.
    fn cancel_text_drag_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(d) = self.text_drag.as_mut() else {
            return;
        };
        if d.phase == Phase::Moving
            && d.reflow.is_some()
            && window.is_window_active()
            && motion::level() != motion::Level::Off
        {
            d.phase = Phase::Cancelling;
            d.target = None;
            if let Some(r) = d.reflow.as_mut() {
                r.retarget(None, None);
            }
            if let Some(g) = d.gap_reflow.as_mut() {
                g.close();
            }
            self.touch_lift = false;
            self.drag_at = None;
            self.drag_scrolled = None;
            self.drag_active = None;
            cx.notify();
            return;
        }
        self.text_drag = None;
        self.touch_lift = false;
        self.drag_at = None;
        self.drag_scrolled = None;
        self.drag_active = None;
        self.toolbar_hidden = false;
        cx.notify();
    }

    /// The page scrolls while the pointer rests near the top or bottom edge.
    /// Unlike a selection drag, the selection does not follow: only the target
    /// under the pointer changes.
    pub(super) fn text_drag_autoscroll(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((phase, at)) = self.text_drag.as_ref().map(|d| (d.phase, d.at)) else {
            return;
        };
        if phase != Phase::Moving {
            return;
        }
        let active = window.is_window_active();
        if *self.drag_active.get_or_insert(active) && !active {
            self.abandon_text_drag(cx);
            return;
        }
        let v = self.page.viewport_bounds();
        let dir = if at.y < v.top() + px(EDGE) {
            -1.
        } else if at.y > v.bottom() - px(EDGE) {
            1.
        } else {
            self.drag_scrolled = None;
            return;
        };
        let now = Instant::now();
        let dt = self
            .drag_scrolled
            .map_or(0., |t| (now - t).as_secs_f32().min(0.05));
        self.drag_scrolled = Some(now);
        self.page.scroll_by(px(dir * SPEED * dt));
        self.update_text_drag_target(at, cx);
        self.schedule_snap(cx);
        window.request_animation_frame();
    }
}

#[cfg(test)]
pub(crate) type DragFrame = (
    Point<Pixels>,
    Point<Pixels>,
    BlockId,
    usize,
    bool,
    Vec<Bounds<Pixels>>,
    Option<Bounds<Pixels>>,
);

#[cfg(test)]
impl Editor {
    pub(crate) fn text_drag_selection_bounds_debug(&self) -> Option<Bounds<Pixels>> {
        self.selection_bounds()
    }

    pub(crate) fn text_drag_target_debug(&self) -> Option<Pos> {
        self.text_drag.as_ref().and_then(|d| d.target)
    }

    pub(crate) fn text_drag_grab_debug(&self) -> Option<Point<Pixels>> {
        self.text_drag.as_ref().map(|d| d.grab)
    }

    pub(crate) fn text_drag_overlay_debug(&self, window: Bounds<Pixels>) -> Option<Bounds<Pixels>> {
        self.carried_window_bounds(window)
    }

    pub(crate) fn text_drag_frame_debug(&self, window: Bounds<Pixels>) -> Option<DragFrame> {
        let d = self.text_drag.as_ref()?;
        if d.phase != Phase::Moving {
            return None;
        }
        let (block, slot, gap_rects) = if d.inline {
            let r = d.reflow.as_ref()?;
            (
                r.block,
                r.insert,
                r.gap
                    .iter()
                    .map(|b| Bounds::new(b.origin + r.origin, b.size))
                    .collect(),
            )
        } else {
            let g = d.gap_reflow.as_ref()?;
            (
                g.block,
                g.insert,
                g.gap
                    .iter()
                    .map(|b| Bounds::new(b.origin + g.origin, b.size))
                    .collect(),
            )
        };
        Some((
            d.at,
            d.grab,
            block,
            slot,
            d.inline,
            gap_rects,
            self.carried_window_bounds(window),
        ))
    }

    pub(crate) fn text_drag_glyphs_debug(&self, block: BlockId) -> Vec<Bounds<Pixels>> {
        let cache = self.cache.borrow();
        let Some(l) = cache.get(&block) else {
            return vec![];
        };
        let Some(text) = self.core.text_of(block) else {
            return vec![];
        };
        let Some((_, line)) = l.lines.first() else {
            return vec![];
        };
        let hidden = self.text_reflow_hidden(block);
        let paint = self.text_reflow_paint(block);
        let units = text_reflow::units(&text.text, &line.unwrapped_layout, 0..0);
        let mut out = vec![];
        for u in units {
            if hidden
                .as_ref()
                .is_some_and(|h| u.range.start < h.end && u.range.end > h.start)
            {
                continue;
            }
            let by = paint
                .as_ref()
                .and_then(|p| {
                    let units = p.units.borrow();
                    units.iter().find(|s| s.range == u.range).map(|s| s.by)
                })
                .unwrap_or_default();
            for r in l.rects_for(u.range) {
                out.push(Bounds::new(r.origin + by, r.size));
            }
        }
        out
    }

    pub(crate) fn text_drag_scroll_debug(&self) -> Pixels {
        self.page.scroll_top_px()
    }

    pub(crate) fn text_drag_closing_debug(&self) -> bool {
        self.text_drag
            .as_ref()
            .is_some_and(|d| d.closing_gap.is_some())
    }
}

#[cfg(test)]
impl Editor {
    /// Test-only: what the drag reads from `at`, and the target it kept.
    pub(crate) fn text_drag_phase_debug(&self) -> (Option<&'static str>, bool) {
        (
            self.text_drag.as_ref().map(|d| match d.phase {
                Phase::Armed => "armed",
                Phase::Moving => "moving",
                Phase::Cancelling => "cancelling",
            }),
            self.touch_lift,
        )
    }

    pub(crate) fn text_drag_carried_debug(&self) -> bool {
        self.text_drag.as_ref().is_some_and(|d| !d.inline)
    }

    pub(crate) fn text_drag_carried_rows_debug(&self) -> usize {
        self.text_drag
            .as_ref()
            .and_then(|d| d.carried.as_ref())
            .map_or(0, |c| c.rows.len())
    }

    /// Test-only: the stable insertion slot under `at`, never the animated
    /// positions and never the ordinary `pos_at` fallback.
    pub(crate) fn text_drag_slot_debug(&self, at: Point<Pixels>) -> Option<(BlockId, usize)> {
        let d = self.text_drag.as_ref()?;
        if d.phase != Phase::Moving {
            return None;
        }
        if !d.inline {
            let g = d.gap_reflow.as_ref()?;
            let local = at - g.origin;
            g.in_block(local)
                .then(|| g.slot_at(local).map(|s| (g.block, s)))
                .flatten()
        } else {
            let r = d.reflow.as_ref()?;
            let local = at - r.origin;
            r.in_block(local)
                .then(|| r.slot_at(local).map(|s| (r.block, s)))
                .flatten()
        }
    }

    pub(crate) fn text_drag_gap_debug(&self) -> Option<(BlockId, Vec<Bounds<Pixels>>)> {
        let d = self.text_drag.as_ref()?;
        if d.inline {
            let r = d.reflow.as_ref()?;
            return Some((
                r.block,
                r.gap
                    .iter()
                    .map(|b| Bounds::new(b.origin + r.origin, b.size))
                    .collect(),
            ));
        }
        let g = d.gap_reflow.as_ref()?;
        Some((
            g.block,
            g.gap
                .iter()
                .map(|b| Bounds::new(b.origin + g.origin, b.size))
                .collect(),
        ))
    }

    pub(crate) fn text_drag_moving_debug(&self) -> bool {
        if motion::level() == motion::Level::Off {
            return false;
        }
        let Some(d) = self.text_drag.as_ref() else {
            return false;
        };
        let source = d.reflow.as_ref().is_some_and(|r| !r.settled);
        let gap = d.gap_reflow.as_ref().is_some_and(|g| !g.settled);
        let closing = d.closing_gap.as_ref().is_some_and(|g| !g.settled);
        source || gap || closing
    }

    pub(crate) fn can_arm_debug(&self, at: gpui::Point<gpui::Pixels>) -> (bool, bool) {
        let Some((p, _)) = self.pos_at(at) else {
            return (false, false);
        };
        (self.core.selection_holds(p), self.can_arm_text_drag(p))
    }

    pub(crate) fn text_drag_debug(
        &self,
        at: gpui::Point<gpui::Pixels>,
    ) -> (Option<(BlockId, usize)>, Option<(BlockId, usize)>) {
        (
            self.pos_at(at).map(|(p, _)| (p.block, p.offset)),
            self.text_drag
                .as_ref()
                .and_then(|d| d.target)
                .map(|p| (p.block, p.offset)),
        )
    }
}
