//! Page Up and Page Down in a note, as each platform's own editors do them.
//!
//! macOS scrolls and leaves the caret; with ⌥ the caret moves a page and ⇧ selects one (AppKit's
//! `StandardKeyBinding.dict`: Page Down is `scrollPageDown:`, ⌥ `pageDown:`, ⇧
//! `pageDownAndModifySelection:`; Apple, "Mac keyboard shortcuts": Fn↓ "Scroll down one page").
//! Windows, Linux and Android move the caret, ⇧ selecting (Microsoft, "Keyboard shortcuts in
//! Windows", text editing; GTK's `GtkTextView`, `GTK_MOVEMENT_PAGES`; Android's
//! `ArrowKeyMovementMethod`). With no caret to move (reading mode, blocks selected) the page
//! alone scrolls.

use super::core::{Pos, Selection, TITLE};
use super::view::{Editor, ListKey};
use gpui::*;

/// The frames a page move waits for a caret scrolled out of sight to come back.
const WAIT: u8 = 30;

/// A page key that moves the caret, between its scroll and the frame that lays it out: the line a
/// page away has no text layout until the page is there.
#[derive(Clone, Copy)]
pub(super) struct PageMove {
    /// Pages still to go, down positive: presses before the next frame add up.
    pages: i32,
    extend: bool,
    /// The selection and text the key was pressed on: anything else since drops the move.
    on: (Selection, u64),
    /// Set once the caret is on screen.
    aim: Option<Aim>,
    waited: u8,
}

#[derive(Clone, Copy)]
struct Aim {
    /// The column ↑ ↓ keep, and the caret's line on screen.
    at: Point<Pixels>,
    step: Pixels,
    /// The page's top in the frame `at` was read from.
    from: ListOffset,
}

impl Editor {
    /// A page key. `caret` is None for the Mac's scroll-only keys, else whether it selects.
    pub(super) fn page_key(
        &mut self,
        pages: i32,
        caret: Option<bool>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let note = self.focus.is_focused(window);
        // Under the find box the keys still page the note.
        let find = self.find.is_some()
            && (self.find_field.focus_handle(cx).is_focused(window)
                || self.replace_field.focus_handle(cx).is_focused(window));
        if !note && !find {
            cx.propagate();
            return;
        }
        match caret {
            Some(extend) if note && !self.core.in_block_mode() && (extend || !self.read_only) => {
                self.caret_key(
                    ListKey::CloseAndPass,
                    false,
                    |e| e.move_pages(pages, extend),
                    window,
                    cx,
                );
            }
            _ => {
                if note && self.list_menu_key(ListKey::CloseAndPass, window, cx) {
                    return;
                }
                crate::app::press_took(cx, window, crate::app::PressTook::Repeatable);
                self.scroll_pages(pages, cx);
            }
        }
    }

    /// Scrolls `pages` pages and leaves the caret; typing brings it back, as after the wheel.
    pub(crate) fn scroll_pages(&mut self, pages: i32, cx: &mut Context<Self>) {
        self.page_move = None;
        self.hold_the_page();
        self.page.step(self.page_height() * pages as f32);
        cx.notify();
    }

    /// The page stays where the keys put it: no reveal or glide pulls it back.
    fn hold_the_page(&mut self) {
        self.reveal = None;
        self.autoscroll = false;
        self.glide = None;
        self.tw_centred = false;
    }

    /// The visible text less one line, so the last line read is still there.
    fn page_height(&self) -> Pixels {
        let (top, bottom) = self.visible;
        let page = bottom - top - px(crate::editor_theme::body_line());
        if page > px(0.) {
            page
        } else {
            ((bottom - top) / 2.).max(px(0.))
        }
    }

    pub(super) fn move_pages(&mut self, pages: i32, extend: bool) {
        let on = (self.core.sel, self.core.generation);
        let extend = extend || (self.vim_enabled() && self.vim.is_visual());
        match &mut self.page_move {
            Some(m) if m.on == on => {
                m.pages += pages;
                m.extend = extend;
                if let Some(a) = m.aim {
                    self.page.step(a.step * pages as f32);
                }
            }
            _ => {
                self.page_move = Some(PageMove {
                    pages,
                    extend,
                    on,
                    aim: None,
                    waited: 0,
                });
                self.aim_pages();
            }
        }
    }

    /// Whether the page is already on its way, so the caret is not to be revealed first.
    pub(super) fn paging(&self) -> bool {
        self.page_move
            .is_some_and(|m| m.aim.is_some() && m.on == (self.core.sel, self.core.generation))
    }

    /// Notes where the caret is on screen and scrolls; false while it is out of sight.
    fn aim_pages(&mut self) -> bool {
        let Some(mut m) = self.page_move else {
            return false;
        };
        let (top, bottom) = self.visible;
        let Some(caret) = self
            .caret_rect(self.core.sel.head)
            .filter(|b| b.bottom() > top && b.top() < bottom)
        else {
            return false;
        };
        // Clear of the margin a reveal keeps, so landing does not nudge the page.
        let margin = px(40.).min((bottom - top) / 4.);
        let y = caret.center().y.min(bottom - margin).max(top + margin);
        let step = self.page_height();
        m.aim = Some(Aim {
            at: point(self.goal_x.unwrap_or(caret.left()), y),
            step,
            from: self.page.drawn_top(),
        });
        self.page_move = Some(m);
        self.hold_the_page();
        self.page.step(step * m.pages as f32);
        true
    }

    /// Places the caret once the scrolled page is laid out (deferred from its paint).
    pub(super) fn land_pages(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mut m) = self.page_move.take() else {
            return;
        };
        if m.on != (self.core.sel, self.core.generation) {
            return;
        }
        let Some(aim) = m.aim else {
            // The caret was scrolled away: the reveal is bringing it back.
            if m.waited < WAIT {
                m.waited += 1;
                self.page_move = Some(m);
                self.aim_pages();
                cx.notify();
            }
            return;
        };
        if self.page.stepping() {
            // Pressed again after this frame was laid out: land once that page is too.
            self.page_move = Some(m);
            cx.notify();
            return;
        }
        if m.pages == 0 {
            return;
        }
        let down = m.pages > 0;
        let moved = self.page.distance(aim.from, self.page.drawn_top());
        let at = point(aim.at.x, aim.at.y + aim.step * m.pages as f32 - moved);
        let Some((to, at_row_end)) = self.page_target(at, down, moved.abs() < px(1.)) else {
            return;
        };
        self.set_caret_at(to, at_row_end, m.extend);
        if m.extend {
            self.cell_drag_to(at, cx);
        }
        if self.vim_enabled() {
            self.vim.post_vertical_move(&mut self.core);
        }
        self.goal_x = Some(aim.at.x);
        // A picture can be taller than the page: revealing all of it would scroll back.
        if self
            .core
            .kind_of(self.core.sel.head.block)
            .is_none_or(|k| k.has_text())
        {
            self.changed(window, cx);
        } else {
            self.changed_preserving_viewport(window, cx);
        }
    }

    /// Where a page move lands: the text at `p`, or the note's very start or end when there is no
    /// page that way.
    fn page_target(&self, p: Point<Pixels>, down: bool, stuck: bool) -> Option<(Pos, bool)> {
        let bounds = |id| {
            let text = self.cache.borrow().get(&id).map(|l| l.bounds);
            text.or_else(|| self.block_bounds.borrow().get(&id).copied())
        };
        let units = self.core.units();
        let last = units.last()?.id;
        if down && (stuck || bounds(last).is_some_and(|b| p.y > b.bottom())) {
            return Some((Pos::new(last, self.core.len_of(last)), false));
        }
        if !down && (stuck || bounds(TITLE).is_some_and(|b| p.y < b.top())) {
            return Some((Pos::new(TITLE, 0), false));
        }
        let level = |b: Bounds<Pixels>| b.top() <= p.y && p.y < b.bottom();
        let hit = self.pos_at(p)?;
        if bounds(hit.0.block).is_some_and(level) {
            return Some(hit);
        }
        // A picture narrower than the column still fills the lines beside it.
        let beside = units
            .iter()
            .find(|u| !u.text && bounds(u.id).is_some_and(level));
        Some(beside.map_or(hit, |u| (Pos::new(u.id, 0), false)))
    }
}
