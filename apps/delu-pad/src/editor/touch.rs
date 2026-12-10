//! Touch hooks for the editor (src/delu_mobile/): word selection by long press, dragging a
//! selection edge, the selection's geometry for the handles and bar, and text insertion for the
//! keyboard toolbar. The canvas has no native selection, so the app draws all of it.

use std::ops::Range;

use gpui::{Context, EntityInputHandler, Pixels, Point, Window};

use super::view::Editor;
use crate::editor::core::{self, Pos};
use crate::model::BlockId;

/// Where the selection's two ends are on screen (window coordinates, last frame).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct TouchGeometry {
    /// Caret top-left of the first selected position and its line height.
    pub(crate) start: (Point<Pixels>, Pixels),
    /// Caret top-left of the last selected position and its line height.
    pub(crate) end: (Point<Pixels>, Pixels),
}

impl Editor {
    /// The selected text under `p`, by its painted selection rects. The caret
    /// hit test snaps to the nearest word edge, so a finger on the last glyph
    /// of a short word can read as the word after it; the fill is what the
    /// finger sees, and a press on it is the run's until the finger moves.
    pub(crate) fn touch_selection_pos(&self, p: Point<Pixels>) -> Option<Pos> {
        if self.core.sel.is_collapsed()
            || self.core.block_sel.is_some()
            || self.core.cell_sel.is_some()
        {
            return None;
        }
        let us = self.core.units();
        let cache = self.cache.borrow();
        for u in us.iter().filter(|u| u.text) {
            let Some(r) = self.core.range_in(u.id, &us) else {
                continue;
            };
            if r.is_empty() {
                continue;
            }
            let Some(l) = cache.get(&u.id) else {
                continue;
            };
            if l.rects_for(r.clone()).iter().any(|b| b.contains(&p)) {
                return Some(Pos::new(u.id, r.start));
            }
        }
        None
    }

    /// Whether `p` is on the selected text itself: the run a finger held there
    /// would lift. A press on a handle square but off its glyphs is the
    /// handle's, not the text's.
    pub(crate) fn touch_on_selection(&self, p: Point<Pixels>) -> bool {
        self.touch_selection_pos(p).is_some()
    }

    /// A touch long press on already selected text lifts it for a move.
    /// Returns false when the press is not on a selection (the layer selects
    /// the word instead).
    pub(crate) fn touch_lift_at(
        &mut self,
        p: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(pos) = self.touch_selection_pos(p) else {
            return false;
        };
        if !self.can_arm_text_drag(pos) {
            return false;
        }
        window.focus(&self.focus, cx);
        self.arm_text_drag(pos, p, window, cx);
        self.lift_text_drag(p, window, cx);
        self.touch_lift = true;
        true
    }

    /// Long press: selects the word under `p`. Returns false when there is no text there.
    pub(crate) fn touch_select_word_at(
        &mut self,
        p: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some((pos, at_row_end)) = self.pos_at(p) else {
            return false;
        };
        let Some(text) = self.core.text_of(pos.block).map(|t| t.text.clone()) else {
            return false;
        };
        if text.is_empty() {
            return false;
        }
        let offset = pos.offset.min(text.len());
        let r = if at_row_end {
            super::text::word_ending_row_at(&text, offset)
        } else {
            core::word_at(&text, offset)
        };
        if r.is_empty() {
            return false;
        }
        window.focus(&self.focus, cx);
        self.core.clear_block_sel();
        self.set_caret(Pos::new(pos.block, r.start), false);
        self.core.sel.head = Pos::new(pos.block, r.end);
        // the app draws its own bar on touch; the desktop's floating toolbar stays out of the way
        self.toolbar_hidden = true;
        self.restart_blink(window, cx);
        cx.notify();
        true
    }

    /// Drags one end of the selection to `p`. `start` is the earlier end's handle. The other end stays.
    pub(crate) fn touch_drag_edge(
        &mut self,
        start: bool,
        p: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let Some((pos, _)) = self.pos_at(p) else {
            return;
        };
        let (a, b) = self.core.ordered();
        let fixed = if start { b } else { a };
        self.core.sel.anchor = fixed;
        self.core.sel.head = pos;
        self.toolbar_hidden = true;
        cx.notify();
    }

    /// Long press then drag extends the word selection to `p`. The head lands on a word edge,
    /// a whole word at a time, as Android does; a cross-block move keeps the exact position.
    pub(crate) fn touch_extend_to(&mut self, p: Point<Pixels>, cx: &mut Context<Self>) {
        let Some((pos, _)) = self.pos_at(p) else {
            return;
        };
        let anchor = self.core.sel.anchor;
        let head = if pos.block == anchor.block {
            if let Some(text) = self.core.text_of(pos.block).map(|t| &t.text) {
                let r = core::word_at(text, pos.offset.min(text.len()));
                let edge = if anchor.offset <= pos.offset {
                    r.end
                } else {
                    r.start
                };
                Pos::new(pos.block, edge)
            } else {
                pos
            }
        } else {
            pos
        };
        self.core.sel.head = head;
        cx.notify();
    }

    /// Collapses the selection to a caret at its end.
    pub(crate) fn touch_collapse(&mut self, cx: &mut Context<Self>) {
        let (_, e) = self.core.ordered();
        self.core.sel = core::Selection::caret(e);
        cx.notify();
    }

    /// The selection's ends on screen, when text is selected.
    pub(crate) fn touch_geometry(&self) -> Option<TouchGeometry> {
        if self.core.sel.is_collapsed()
            || self.core.cell_sel.is_some()
            || self.core.sel.head.block == core::TITLE
        {
            return None;
        }
        let (a, b) = self.core.ordered();
        // not `point_of`: that records a probe the editor would re-check on every layer render
        let cache = self.cache.borrow();
        let at = |p: Pos, end: bool| -> Option<(Point<Pixels>, Pixels)> {
            let l = cache.get(&p.block)?;
            // A selection end that starts a wrapped row is the end of the row above: the
            // editor draws that caret at the row's end, and the knob must sit there too.
            let origin = if end && l.starts_row(p.offset) {
                l.position_at_row_end(p.offset)
            } else {
                l.position_for(p.offset)
            };
            Some((origin, l.line_height))
        };
        Some(TouchGeometry {
            start: at(a, false)?,
            end: at(b, true)?,
        })
    }

    /// The text column's left and right edges in window coordinates (the layout's own
    /// margins from the content origin): the touch selection bar clamps inside it.
    pub(crate) fn text_column(&self) -> (f32, f32) {
        let ox = f32::from(self.content_origin.get().x);
        (
            ox + self.layout.ml,
            ox + self.layout.ml + self.layout.content,
        )
    }

    /// Whether the caret is in text the keyboard types into (the toolbar shows then).
    pub(crate) fn touch_caret_in_text(&self) -> bool {
        !self.read_only
            && self
                .core
                .kind_of(self.core.sel.head.block)
                .is_some_and(|k| k.has_text())
    }

    /// The selected ranges per block, in document order (a selection across paragraphs gives one each).
    pub(crate) fn touch_block_ranges(&self) -> Vec<(BlockId, Range<usize>)> {
        let us = self.core.units();
        us.iter()
            .filter(|u| u.text && u.id != core::TITLE)
            .filter_map(|u| {
                self.core
                    .range_in(u.id, &us)
                    .filter(|r| !r.is_empty())
                    .map(|r| (u.id, r))
            })
            .collect()
    }

    /// Types `s` at the caret as the on-screen keyboard would (the toolbar's "add block" and `[[`).
    pub(crate) fn touch_insert(&mut self, s: &str, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        self.replace_text_in_range(None, s, window, cx);
    }

    /// "Turn into": the block menu of the block holding the caret.
    pub(crate) fn touch_turn_into(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let b = self.core.sel.head.block;
        self.open_block_menu(b, false, window, cx);
    }
}
