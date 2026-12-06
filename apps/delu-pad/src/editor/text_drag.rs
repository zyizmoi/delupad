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
use super::view::Editor;
use crate::model::*;
use gpui::*;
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
        }
    }
}

impl Editor {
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

    pub(super) fn text_drag_active(&self) -> bool {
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

    pub(super) fn text_drag_move(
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
            let text = self.core.selected_text().replace('\n', " ");
            let covered = self.selected_text_blocks();
            if let Some(d) = self.text_drag.as_mut() {
                d.phase = Phase::Moving;
                d.card_text = text;
                d.covered = covered;
            }
            self.menu = None;
            self.slash = None;
            self.toolbar_hidden = true;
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
    pub(super) fn drop_text_drag(
        &mut self,
        at: Option<Point<Pixels>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(d) = self.text_drag.take() else {
            return;
        };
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
    pub(super) fn cancel_text_drag(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if self.text_drag.take().is_none() {
            return;
        }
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
