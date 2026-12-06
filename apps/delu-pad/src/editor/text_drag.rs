//! Moving a run of text by pointer: press inside a selection, pass the
//! threshold, and a card carrying the run follows the pointer over an
//! insertion caret. Release moves the text through
//! [`delu_doc::editor::core::Core::move_range`]; Esc, a lost window or an
//! invalid target puts everything back. The document is not edited until the
//! drop.
//!
//! Phase 3 adds the live reflow: the speculative paragraph layouts, the
//! phantom gap and the per-word FLIP. This module keeps the gesture and the
//! overlay; the reflow state will hang off [`TextDrag`].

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
/// The lifted card's offset from the pointer: up and left so the target and
/// the insertion caret stay visible.
const LIFT_DX: f32 = -12.;
const LIFT_DY: f32 = -44.;
/// The card never grows past this width; longer runs wrap.
const CARD_W: f32 = 340.;
/// The edge zone and speed of the page's autoscroll while dragging.
const EDGE: f32 = 20.;
const SPEED: f32 = 600.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Phase {
    /// Pressed inside the selection; the threshold has not been passed.
    Armed,
    /// The run is lifted and following the pointer.
    Moving,
}

pub(super) struct TextDrag {
    pub source: Selection,
    pub press: Point<Pixels>,
    pub at: Point<Pixels>,
    pub phase: Phase,
    /// The last valid insertion point under the pointer, for the caret.
    pub target: Option<Pos>,
    /// Where the insertion caret is drawn (window coords) and its line height;
    /// taken when the target changes, because the layout cache is cleared for
    /// each frame before the overlay is built.
    pub caret: Option<(Point<Pixels>, Pixels)>,
    /// The blocks the lifted run covers; their selection fill is hidden.
    pub covered: Vec<BlockId>,
    /// The card's plain text, taken once at the lift.
    pub card_text: String,
    /// The live reflow of the run's paragraph while it is Moving.
    reflow: Option<Reflow>,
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
    hidden: Range<usize>,
    from: Vec<Point<Pixels>>,
    to: Vec<Point<Pixels>>,
    paint: Rc<ReflowPaint>,
    clock: Instant,
    duration: f32,
    ease: f32,
    moving: bool,
    origin: Point<Pixels>,
    line_height: Pixels,
    width: Pixels,
    old_rows: u16,
    base_rows: u16,
    target_rows: u16,
    /// Blocks after the paragraph, drawn moved by the rows it opens or closes.
    after: Vec<BlockId>,
    /// The gap's slots per row, window coordinates.
    gap: Vec<Bounds<Pixels>>,
}

impl TextDrag {
    fn new(source: Selection, press: Point<Pixels>) -> Self {
        TextDrag {
            source,
            press,
            at: press,
            phase: Phase::Armed,
            target: None,
            caret: None,
            covered: vec![],
            card_text: String::new(),
            reflow: None,
        }
    }
}

impl Reflow {
    /// Build the speculative layout from the block's last shaped line. None
    /// for a paragraph with a hard break, an inline object, another block's
    /// run, or a unit set that cannot be laid out (the plain lift remains).
    fn start(ed: &Editor, block: BlockId, source: Selection) -> Option<Self> {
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
        let hidden = text_reflow::hidden(&units, run.clone());
        let mut base = units.clone();
        base.drain(run.clone());
        let base_rows = text_reflow::place(&mut base, width, lh) as u16;
        let from = vec![Point::default(); units.len()];
        let mut to = vec![Point::default(); units.len()];
        for (i, u) in units.iter().enumerate() {
            if run.contains(&i) {
                continue;
            }
            if let Some(t) = base.iter().find(|t| t.range == u.range) {
                to[i] = t.at - u.at;
            }
        }
        let paint = Rc::new(ReflowPaint {
            block,
            units: Rc::new(RefCell::new(
                units
                    .iter()
                    .map(|u| UnitShift {
                        range: u.range.clone(),
                        by: Point::default(),
                    })
                    .collect(),
            )),
        });
        let us = ed.core.units();
        let at = us.iter().position(|u| u.id == block)?;
        let after = us[at + 1..].iter().map(|u| u.id).collect();
        Some(Reflow {
            block,
            units,
            base,
            run,
            hidden,
            from,
            to,
            paint,
            clock: Instant::now(),
            duration: motion::MEDIUM.as_secs_f32(),
            ease: 0.,
            moving: true,
            origin: bounds.origin,
            line_height: lh,
            width,
            old_rows,
            base_rows,
            target_rows: base_rows,
            after,
            gap: vec![],
        })
    }

    /// The ease at the current frame (Gentle eases out, Playful moves in place,
    /// Off is the end state).
    fn at(&self, t: f32) -> f32 {
        match motion::level() {
            motion::Level::Off => 1.,
            motion::Level::Gentle => motion::ease_out(t),
            motion::Level::Playful => motion::ease_move(t),
        }
    }

    /// Redirect every unit from where it is now to its place in `pos`'s
    /// speculative layout, or to the source-closed base when there is no
    /// valid target. One clock; nothing queues.
    fn retarget(&mut self, pos: Option<Pos>) {
        let e = self.ease;
        for i in 0..self.from.len() {
            self.from[i] = self.from[i] + (self.to[i] - self.from[i]) * e;
        }
        let (target, gap) = if let Some(p) = pos {
            let insert = text_reflow::insertion(&self.base, p.offset);
            let mut t = text_reflow::target(&self.units, self.run.clone(), insert);
            self.target_rows = text_reflow::place(&mut t, self.width, self.line_height) as u16;
            let gap = self.gap_rects(&t);
            (t, gap)
        } else {
            self.target_rows = self.base_rows;
            (self.base.clone(), vec![])
        };
        for (i, u) in self.units.iter().enumerate() {
            if self.run.contains(&i) {
                self.to[i] = Point::default();
            } else {
                self.to[i] = target
                    .iter()
                    .find(|t| t.range == u.range)
                    .map_or(Point::default(), |t| t.at - u.at);
            }
        }
        self.gap = gap;
        self.clock = Instant::now();
        self.ease = 0.;
        self.moving = true;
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
                    point(
                        self.origin.x + px(lo),
                        self.origin.y + px(row as f32 * f32::from(self.line_height) + 2.),
                    ),
                    size(px(hi - lo), self.line_height - px(4.)),
                )
            })
            .collect()
    }

    /// Step the shared clock and put the eased offsets into the paint table.
    fn frame(&mut self) -> bool {
        let t = ((Instant::now() - self.clock).as_secs_f32() / self.duration).clamp(0., 1.);
        self.ease = self.at(t);
        for (i, u) in self.units.iter().enumerate() {
            let by = self.from[i] + (self.to[i] - self.from[i]) * self.ease;
            if let Some(s) = self.paint.units.borrow_mut().get_mut(i) {
                s.by = by;
            }
            let _ = u;
        }
        self.moving = t < 1. && motion::level() != motion::Level::Off;
        self.moving
    }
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

    /// The block range the lifted run hides while it is on the card.
    pub(super) fn text_reflow_hidden(&self, id: BlockId) -> Option<Range<usize>> {
        self.reflow_of(id)
            .filter(|r| !r.hidden.is_empty())
            .map(|r| r.hidden.clone())
    }

    /// How far a block after the paragraph is drawn moved by the rows the
    /// reflow opens or closes, on the same eased clock as the words.
    pub(super) fn text_reflow_shift(&self, id: BlockId) -> Option<((f32, f32), f32)> {
        let r = self
            .text_drag
            .as_ref()?
            .reflow
            .as_ref()
            .filter(|r| r.after.contains(&id))?;
        let delta =
            (f32::from(r.target_rows) - f32::from(r.old_rows)) * f32::from(r.line_height) * r.ease;
        (delta.abs() > 0.5).then_some(((0., delta), 0.))
    }

    /// Step the reflow once a frame. True while another frame is due.
    pub(super) fn tick_text_reflow(&mut self) -> bool {
        let Some(r) = self.text_drag.as_mut().and_then(|d| d.reflow.as_mut()) else {
            return false;
        };
        if !r.moving {
            return false;
        }
        r.frame()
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

    /// Whether the block is covered by the lifted run (its selection fill and
    /// caret are hidden while it is on the card).
    pub(super) fn text_drag_covers(&self, id: BlockId) -> bool {
        let Some(d) = &self.text_drag else {
            return false;
        };
        d.phase == Phase::Moving && d.covered.contains(&id)
    }

    /// Lift an armed run now: the pointer threshold (or a touch long press)
    /// has been passed. Sets the card, hides the source run and starts the
    /// speculative reflow; safe to call once.
    pub(crate) fn lift_text_drag(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        if self
            .text_drag
            .as_ref()
            .is_none_or(|d| d.phase != Phase::Armed)
        {
            return;
        }
        let text = self.core.selected_text().replace('\n', " ");
        let covered = self.selected_text_blocks();
        let source = self.text_drag.as_ref().map(|d| d.source);
        let reflow = (motion::level() != motion::Level::Off)
            .then(|| source)
            .flatten()
            .and_then(|s| {
                (s.anchor.block == s.head.block)
                    .then(|| Reflow::start(self, s.anchor.block, s))
                    .flatten()
            });
        if let Some(d) = self.text_drag.as_mut() {
            d.at = at;
            d.phase = Phase::Moving;
            d.card_text = text;
            d.covered = covered;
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

    /// The insertion point under `at`, if the move is allowed there. It is
    /// read from the last frame's text layout, which is enough for a pointer
    /// over visible text.
    pub(super) fn update_text_drag_target(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(d) = &self.text_drag else {
            return;
        };
        let target = self.pos_at(at).map(|(p, _)| p).filter(|p| {
            self.core
                .can_move_range((d.source.anchor, d.source.head), *p)
        });
        let caret = target.and_then(|p| {
            let cache = self.cache.borrow();
            let l = cache.get(&p.block)?;
            Some((l.position_for(p.offset), l.line_height))
        });
        if let Some(d) = &mut self.text_drag {
            d.target = target;
            d.caret = caret;
            if let Some(r) = d.reflow.as_mut() {
                r.retarget(target);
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
    /// armed press that never moved collapses to a caret.
    pub(crate) fn drop_text_drag(
        &mut self,
        at: Option<Point<Pixels>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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
            } else {
                let target = self.pos_at(at).map(|(p, _)| p).filter(|p| {
                    self.core
                        .can_move_range((d.source.anchor, d.source.head), *p)
                });
                if let Some(target) = target {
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
        }
        self.toolbar_hidden = false;
        cx.notify();
    }

    /// Esc, a lost window or a pointer cancel: no edit, the selection is the
    /// one from before the lift.
    pub(crate) fn cancel_text_drag(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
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
            return self.cancel_text_drag(window, cx);
        }
        let v = self.list.viewport_bounds();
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
        self.list.scroll_by(px(dir * SPEED * dt));
        self.update_text_drag_target(at, cx);
        window.request_animation_frame();
    }

    /// The card and the insertion caret, drawn above the page.
    pub(super) fn text_drag_overlay(&self, _cx: &mut Context<Self>) -> Option<AnyElement> {
        let d = self.text_drag.as_ref()?;
        if d.phase != Phase::Moving {
            return None;
        }
        let origin = self.content_origin.get();
        let mut layer = div()
            .id("text-drag-overlay")
            .absolute()
            .inset_0()
            .occlude()
            .cursor(CursorStyle::ClosedHand);
        // The gap the run will fill: one slot per target row.
        if let Some(r) = d.reflow.as_ref() {
            for b in &r.gap {
                layer = layer.child(
                    div()
                        .debug_selector(|| "text-drag-gap".into())
                        .absolute()
                        .left(b.left() - origin.x)
                        .top(b.top() - origin.y)
                        .w(b.size.width)
                        .h(b.size.height)
                        .rounded(px(4.))
                        .bg(crate::feishu_theme::Theme::text().opacity(0.07 * r.ease)),
                );
            }
        }
        // The insertion caret at the target, above the page and below the card.
        if let Some((p, h)) = d.caret {
            let x = p.x - origin.x - px(1.);
            let y = p.y - origin.y;
            layer = layer.child(
                div()
                    .id("text-drag-caret")
                    .debug_selector(|| "text-drag-caret".into())
                    .absolute()
                    .left(x)
                    .top(y)
                    .w(px(2.))
                    .h(h)
                    .rounded(px(1.))
                    .bg(crate::feishu_theme::Theme::caret()),
            );
        }
        let card = self.lift_card(&d.card_text)?;
        let at = d.at - origin;
        let card = div()
            .id("text-drag-card")
            .debug_selector(|| "text-drag-card".into())
            .absolute()
            .left(at.x + px(LIFT_DX))
            .top(at.y + px(LIFT_DY))
            .child(card);
        Some(
            deferred(layer.child(card))
                .with_priority(4)
                .into_any_element(),
        )
    }

    /// The run as text on the one popover surface, above the pointer. The
    /// text is taken once at the lift; phase 3 replaces this with the shaped
    /// run and the per-word motion.
    fn lift_card(&self, text: &str) -> Option<Div> {
        if text.is_empty() {
            return None;
        }
        Some(
            div()
                .w(px(CARD_W))
                .max_h(px(260.))
                .overflow_hidden()
                .p(px(10.))
                .rounded(px(8.))
                .border_1()
                .border_color(crate::feishu_theme::Theme::line_border())
                .bg(crate::delu_palette::ink(crate::delu_theme::Token::Raised))
                .shadow(crate::delu_palette::pop_shadow())
                .text_size(px(crate::editor_theme::body_size()))
                .line_height(px(crate::editor_theme::body_line()))
                .text_color(crate::feishu_theme::Theme::text())
                .child(SharedString::from(text.to_owned())),
        )
    }

    /// The text blocks the selection spans, in document order, for hiding
    /// their selection fill while the run is on the card.
    fn selected_text_blocks(&self) -> Vec<BlockId> {
        let us = self.core.units();
        let (a, b) = self.core.ordered_in(&us);
        let (mut ia, mut ib) = (None, None);
        for (i, u) in us.iter().enumerate() {
            if u.id == a.block {
                ia = Some(i);
            }
            if u.id == b.block {
                ib = Some(i);
            }
        }
        let (Some(ia), Some(ib)) = (ia, ib) else {
            return vec![];
        };
        us[ia.min(ib)..=ia.max(ib)]
            .iter()
            .filter(|u| u.text)
            .map(|u| u.id)
            .collect()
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
