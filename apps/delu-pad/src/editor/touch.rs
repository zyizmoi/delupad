//! Touch hooks for the editor (src/delu_mobile/): word selection by long press, dragging a
//! selection edge, the selection's geometry for the handles and bar, and text insertion for the
//! keyboard toolbar. The canvas has no native selection, so the app draws all of it.

use std::ops::Range;

use gpui::{Context, EntityInputHandler, Pixels, Point, Window};

use super::keymap as k;
use super::view::Editor;
use crate::editor::core::{self, Pos, Selection};
use crate::model::BlockId;

/// What a selection drag driven by the touch layer is doing: dragging one handle (`true` =
/// the earlier end's handle) or extending by words after a long press. Held so
/// `text_autoscroll` can keep scrolling (and keep extending) while the finger rests still
/// near an edge. Mouse handle drags from the layer arm the same state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SelDragKind {
    /// A handle drag; the bool is the dragged handle's end at the gesture's start.
    Handle(bool),
    /// A long-press drag extending the selection by words.
    Extend,
}

/// A touch layer selection drag in flight: its kind and the finger's last aim point
/// (window coordinates; for a handle, the aim already offset onto its line by the layer).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct SelDrag {
    /// Handle or word-extend.
    pub(crate) kind: SelDragKind,
    /// The finger's last position.
    pub(crate) at: Point<Pixels>,
}

/// Where the selection's two ends are on screen (window coordinates, last frame). Either
/// end may be missing: the layout cache holds only the rows last painted, so a selection
/// taller than the viewport has its off-screen end uncached. The in-view end still gets
/// its handle and the bar (see the touch layer), so lifting a finger after an edge drag
/// does not strand the selection handle-less.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct TouchGeometry {
    /// Caret top-left of the first selected position and its line height, if on screen.
    pub(crate) start: Option<(Point<Pixels>, Pixels)>,
    /// Caret top-left of the last selected position and its line height, if on screen.
    pub(crate) end: Option<(Point<Pixels>, Pixels)>,
}

impl TouchGeometry {
    /// Whether either end is on screen.
    pub(crate) fn any(&self) -> bool {
        self.start.is_some() || self.end.is_some()
    }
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
        // Only a selection that predates this press may lift: one made by
        // the editor's own long-press handler from this same press is a
        // word selection in progress, not a lift (round-3 phone bug).
        if self.press_had_selection == Some(false) {
            return false;
        }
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
            self.word_under_pointer(&text, pos, p)
        };
        if r.is_empty() {
            return false;
        }
        window.focus(&self.focus, cx);
        // A fresh word selection: no earlier drag is still running.
        self.sel_drag = None;
        self.core.clear_block_sel();
        self.set_caret(Pos::new(pos.block, r.start), false);
        self.core.sel.head = Pos::new(pos.block, r.end);
        // the app draws its own bar on touch; the desktop's floating toolbar stays out of the way
        self.toolbar_hidden = true;
        self.restart_blink(window, cx);
        cx.notify();
        true
    }

    /// Long press where there is no word to select (an empty note, an empty line, past the end of
    /// one): the caret goes to the finger and the touch layer offers Paste there. None when the
    /// press is not on text.
    pub(crate) fn touch_caret_at(
        &mut self,
        p: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Pos> {
        let (pos, _) = self.pos_at(p)?;
        self.core.text_of(pos.block)?;
        window.focus(&self.focus, cx);
        self.sel_drag = None;
        self.core.clear_block_sel();
        self.set_caret(pos, false);
        self.toolbar_hidden = true;
        self.restart_blink(window, cx);
        cx.notify();
        Some(pos)
    }

    /// The caret on screen (its top and its line's height), once its block has been laid out.
    pub(crate) fn touch_caret_point(&self) -> Option<(Point<Pixels>, Pixels)> {
        let head = self.core.sel.head;
        let cache = self.cache.borrow();
        let l = cache.get(&head.block)?;
        Some((l.position_for(head.offset), l.line_height))
    }

    /// `pos` clamped to its block's end when `p` is below the block (or its start when
    /// above): a finger dragged past the text — over the top bar, the keyboard, or the
    /// note's last line at any x — means the document's end there, as Android's selection
    /// does, not the nearest line's start. Only the touch drags clamp; the mouse drag's
    /// hit test is unchanged.
    fn touch_clamped_end(&self, p: Point<Pixels>, pos: Pos) -> Pos {
        let cache = self.cache.borrow();
        if let Some(l) = cache.get(&pos.block) {
            if p.y > l.bounds.bottom() {
                // The room under the title (the date line) is the body's side of it: a
                // selection dragged up stops at the body's start, not at the title's end.
                if pos.block == core::TITLE
                    && let Some(first) = self
                        .core
                        .units()
                        .into_iter()
                        .find(|u| u.text && u.id != core::TITLE)
                {
                    return Pos::new(first.id, 0);
                }
                let end = self.core.len_of(pos.block);
                return Pos::new(pos.block, end);
            }
            if p.y < l.bounds.top() {
                return Pos::new(pos.block, 0);
            }
        }
        pos
    }

    /// Drags one end of the selection to `p`. `start` is the earlier end's handle. The other end stays.
    /// Arms the autoscroll drag (`text_autoscroll`): while the finger rests near an edge the
    /// page keeps scrolling and this keeps being re-applied under it, even if `pos_at` has
    /// nothing for this point yet (a finger over the top bar still scrolls the page up).
    pub(crate) fn touch_drag_edge(
        &mut self,
        start: bool,
        p: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.sel_drag = Some(SelDrag {
            kind: SelDragKind::Handle(start),
            at: p,
        });
        let Some((pos, _)) = self.pos_at(p) else {
            return;
        };
        let pos = self.touch_clamped_end(p, pos);
        let (a, b) = self.core.ordered();
        let fixed = if start { b } else { a };
        self.core.sel.anchor = fixed;
        self.core.sel.head = pos;
        self.toolbar_hidden = true;
        cx.notify();
    }

    /// Long press then drag extends the word selection to `p`. The head lands on a word edge,
    /// a whole word at a time, as Android does; a cross-block move keeps the exact position.
    /// Arms the autoscroll drag like [`Self::touch_drag_edge`].
    pub(crate) fn touch_extend_to(&mut self, p: Point<Pixels>, cx: &mut Context<Self>) {
        self.sel_drag = Some(SelDrag {
            kind: SelDragKind::Extend,
            at: p,
        });
        let Some((pos, _)) = self.pos_at(p) else {
            return;
        };
        // Past the block's top or bottom the extension runs to the document's end there
        // (a whole word edge by construction), not to the nearest line's start.
        let past = self.touch_clamped_end(p, pos);
        if past != pos {
            self.core.sel.head = past;
            cx.notify();
            return;
        }
        let anchor = self.core.sel.anchor;
        let head = if pos.block == anchor.block {
            if let Some(text) = self.core.text_of(pos.block).map(|t| &t.text) {
                let r = self.word_under_pointer(text, pos, p);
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

    /// The touch layer's selection drag ended (finger lifted or cancelled, mouse up over a
    /// handle, the drawer opened over it): disarm the autoscroll so no further frame is
    /// asked for. Touch-only state: the editor mouse drag ends through `end_drag`, whose
    /// link-click handling reads `selecting`/`drag_at` — clearing those here (e.g. from
    /// the layer's window mouse-up listener) would break chip taps. A no-op when nothing
    /// was armed, so window-level release listeners can call it unconditionally.
    pub(crate) fn touch_sel_drag_end(&mut self, cx: &mut Context<Self>) {
        let was = self.sel_drag.take();
        self.drag_scrolled = None;
        self.drag_active = None;
        if was.is_some() {
            cx.notify();
        }
    }

    /// Collapses the selection to a caret at its end.
    pub(crate) fn touch_collapse(&mut self, cx: &mut Context<Self>) {
        let (_, e) = self.core.ordered();
        self.core.sel = core::Selection::caret(e);
        cx.notify();
    }

    /// Whether the selection lies wholly inside the title: Highlight and Note act on body
    /// blocks only (`touch_block_ranges` filters the title out), so the touch layer does
    /// not offer them there (Copy, Copy all, Cut/Paste and the formats still work).
    pub(crate) fn touch_selection_is_title_only(&self) -> bool {
        let (a, b) = self.core.ordered();
        a.block == core::TITLE && b.block == core::TITLE
    }

    /// The selection's ends on screen, when text is selected and at least one end is in the
    /// last painted layout (a taller-than-viewport selection reports the in-view end only).
    /// A head in the title counts: dragging the start handle to the top of the note lands
    /// there, and the handle and bar must come back when the finger lifts, title or not.
    pub(crate) fn touch_geometry(&self) -> Option<TouchGeometry> {
        if self.core.sel.is_collapsed() || self.core.cell_sel.is_some() {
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
        let geo = TouchGeometry {
            start: at(a, false),
            end: at(b, true),
        };
        geo.any().then_some(geo)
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

    /// Whether the keyboard is typing into this note: the caret in its text, its focus.
    pub(crate) fn touch_typing(&self, window: &Window) -> bool {
        self.touch_caret_in_text() && self.focus.is_focused(window)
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

    /// Types `s` at the caret as the on-screen keyboard would (the toolbar's "add block", `@`
    /// and `[[`). The word still being composed is committed first: an insert with no range
    /// would replace it, and the person's word would be gone.
    pub(crate) fn touch_insert(&mut self, s: &str, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        self.unmark_text(window, cx);
        self.replace_text_in_range(None, s, window, cx);
    }

    /// The toolbar's "add block": always opens the "/" menu (design-notes 11.8), also right after
    /// a word, where a typed "/" is only a slash. The title and a code block take no "/" menu, so
    /// it opens on a line of their own; a selection is kept, the menu opening at its end.
    pub(crate) fn touch_add_block(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        self.unmark_text(window, cx);
        self.core.sel = Selection::caret(self.core.sel.head);
        let block = self.core.sel.head.block;
        if block == core::TITLE {
            self.on_enter(&k::Enter, window, cx);
        } else if self.core.is_code(block) {
            let line = self.core.insert_paragraph_after(block);
            self.core.sel = Selection::caret(Pos::new(line, 0));
        }
        self.touch_insert("/", window, cx);
        if self.slash.is_none() {
            self.open_slash("/".len());
        }
        cx.notify();
    }

    /// "Turn into": the block menu of the block holding the caret.
    pub(crate) fn touch_turn_into(&mut self, cx: &mut Context<Self>) {
        let b = self.core.sel.head.block;
        // A Markdown table cell keeps only inline text: nothing to turn into there.
        if !self.can_turn(b) {
            return;
        }
        self.open_block_menu(b, false, cx);
    }
}
