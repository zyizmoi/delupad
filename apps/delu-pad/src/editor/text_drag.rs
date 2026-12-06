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

pub(super) struct TextDrag {
    pub source: Selection,
    pub press: Point<Pixels>,
    pub at: Point<Pixels>,
    pub phase: Phase,
    /// The last valid insertion point under the pointer.
    pub target: Option<Pos>,
    /// The live reflow of the run's paragraph while it is Moving or returning.
    reflow: Option<Reflow>,
}

impl TextDrag {
    fn new(source: Selection, press: Point<Pixels>) -> Self {
        TextDrag {
            source,
            press,
            at: press,
            phase: Phase::Armed,
            target: None,
            reflow: None,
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
        local.x >= px(-40.)
            && local.x <= self.width + px(40.)
            && local.y >= px(-8.)
            && local.y <= px(self.old_rows as f32 * f32::from(self.line_height) + 8.)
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
        self.reflow_of(id).map(|r| r.paint.clone())
    }

    /// The carried run is painted by its own glyphs; nothing is hidden.
    pub(super) fn text_reflow_hidden(&self, _id: BlockId) -> Option<Range<usize>> {
        None
    }

    /// How far a block after the paragraph is drawn moved by the rows the
    /// reflow opens or closes, on the same spring as the words.
    pub(super) fn text_reflow_shift(&self, id: BlockId) -> Option<((f32, f32), f32)> {
        let r = self
            .text_drag
            .as_ref()?
            .reflow
            .as_ref()
            .filter(|r| r.after.contains(&id))?;
        (r.shift.abs() > 0.5).then_some(((0., r.shift), 0.))
    }

    /// Step the reflow once a frame. True while another frame is due.
    pub(super) fn tick_text_reflow(&mut self) -> bool {
        let Some(d) = self.text_drag.as_mut() else {
            return false;
        };
        let Some(r) = d.reflow.as_mut() else {
            return false;
        };
        let moving = r.frame();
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
    pub(super) fn text_drag_covers(&self, _id: BlockId) -> bool {
        false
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
        let source = self.text_drag.as_ref().map(|d| d.source);
        let reflow = source.and_then(|s| {
            (s.anchor.block == s.head.block)
                .then(|| Reflow::start(self, s.anchor.block, s, at))
                .flatten()
        });
        if let Some(d) = self.text_drag.as_mut() {
            d.at = at;
            d.phase = Phase::Moving;
            d.reflow = reflow;
        }
        self.menu = None;
        self.slash = None;
        self.toolbar_hidden = true;
        self.update_text_drag_target(at, cx);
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
        cx.notify();
    }

    /// The insertion point under `at` from the stable source-closed layout,
    /// or from the ordinary text hit test when this paragraph has no reflow.
    fn text_drag_target_at(&self, at: Point<Pixels>) -> Option<Pos> {
        let d = self.text_drag.as_ref()?;
        if d.phase != Phase::Moving {
            return None;
        }
        if let Some(r) = d.reflow.as_ref() {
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
        // layout is relative to the block, so only its window origin changes.
        let origin = self
            .text_drag
            .as_ref()
            .and_then(|d| d.reflow.as_ref())
            .map(|r| r.block)
            .and_then(|block| self.cache.borrow().get(&block).map(|l| l.bounds.origin));
        if let Some(origin) = origin
            && let Some(r) = self.text_drag.as_mut().and_then(|d| d.reflow.as_mut())
        {
            r.origin = origin;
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
                    if slot == r.source_insert {
                        r.retarget(None, Some(at));
                    } else if r.insert != slot || r.gap.is_empty() {
                        r.retarget(Some(slot), Some(at));
                    }
                } else {
                    r.retarget(None, Some(at));
                }
            } else {
                r.retarget(None, Some(at));
            }
        }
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
        let target = match (phase, at) {
            (Some(Phase::Moving), Some(at)) => self.text_drag_target_at(at),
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
                if self.core.move_range(source, target).is_some() {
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
    /// one from before the lift. Esc animates the run home; an inactive
    /// window has no frames to animate in and clears at once.
    pub(crate) fn cancel_text_drag(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
            self.touch_lift = false;
            self.drag_at = None;
            self.drag_scrolled = None;
            self.drag_active = None;
            window.request_animation_frame();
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
        window.request_animation_frame();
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
