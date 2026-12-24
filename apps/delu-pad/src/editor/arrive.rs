//! A change from outside lands in an open note (docs/spec/sync-clash-and-caret.md 2.5): what the
//! writer sees stays. `delu_doc::editor::arrive` moves the caret and the selections with their
//! words; this moves what the view itself holds by position: the composition, the open list or
//! panel, a focused caption and the page's place. Nothing glides.

use std::time::Duration;

use delu_doc::editor::arrive::Arrival;
use gpui::*;

use super::core::TITLE;
use super::emoji_picker::EmojiTarget;
use super::render::Reveal;
use super::view::{Editor, EditorEvent, Menu};
use crate::model::*;

/// A change to the paragraph being written waits until the last key is this old.
const PAUSE: Duration = Duration::from_secs(1);
/// And no longer than this, but for a composition, which is never cut.
const LONGEST_WAIT: Duration = Duration::from_secs(10);

/// The rows on screen before a change, each by its block and how far the page's top is below the
/// row's: the first that is still there afterwards holds the page.
pub(super) type Rows = Vec<(BlockId, Pixels)>;

impl Editor {
    /// How long to leave a change to `new` waiting, `None` when it may land now (§2.5): it
    /// waits while a word is being composed, or just after a key, and only where it changes what
    /// the writer is in. `waited`: since it first met the writer.
    pub(crate) fn wait_for(&self, new: &Document, waited: Duration, cx: &App) -> Option<Duration> {
        let composing = self.marked.is_some()
            || self
                .caption_editing
                .and_then(|id| self.caption_field(id))
                .is_some_and(|f| f.read(cx).composing());
        let rest = self
            .typed_at
            .map(|at| PAUSE.saturating_sub(crate::clock::now().saturating_duration_since(at)))
            .filter(|rest| !rest.is_zero());
        let wait = match (composing, rest) {
            (true, rest) => rest.unwrap_or(PAUSE),
            (false, Some(rest)) => rest.min(LONGEST_WAIT.saturating_sub(waited)),
            (false, None) => return None,
        };
        if wait.is_zero() {
            return None;
        }
        let arrival = Arrival::between(&self.core.doc, new.clone());
        let carets = std::iter::once(self.core.sel)
            .chain(self.core.extras().iter().copied())
            .flat_map(|s| [s.anchor.block, s.head.block]);
        carets
            .chain(self.caption_editing)
            .any(|block| arrival.touches(block))
            .then_some(wait)
    }

    /// Takes in `arrival`: the note becomes what arrived, and the writer stays where they were.
    pub fn arrive(&mut self, arrival: &Arrival, cx: &mut Context<Self>) {
        // Nothing of a jump or a glide carries over.
        self.fx.reset();
        self.glide = None;
        let head = self.core.sel.head;
        let selected = [head.block, self.core.sel.anchor.block];
        let selection_touched = selected.iter().any(|&b| arrival.touches(b));
        let rows = self.rows_on_screen();
        // The caret's line, where it is on screen, is held to the pixel.
        let view = self.page.viewport_bounds();
        let line = (!self.core.in_block_mode())
            .then(|| self.caret_rect(head))
            .flatten()
            .filter(|c| c.top() >= view.top() && c.bottom() <= view.bottom())
            .map(|c| c.top() - view.top());
        // The clash whose choices are open, by block: its number among the pairs may change.
        self.refresh_clashes();
        let choosing = match self.menu {
            Some(Menu::Clash { ordinal, .. }) => self.clash_holding(ordinal),
            _ => None,
        };

        self.core.arrive(arrival);

        self.invalidate_clashes();
        self.refresh_clashes();
        self.marked = self
            .marked
            .take()
            .and_then(|(block, range)| arrival.map_range(block, range));
        self.menu = self.menu.take().and_then(|menu| match menu {
            Menu::Clash {
                ordinal: _,
                selected,
                first,
            } => {
                let (id, pair) = choosing.filter(|&(id, _)| !arrival.touches(id))?;
                Some(Menu::Clash {
                    ordinal: self.clash_place(id)? + pair,
                    selected,
                    first,
                })
            }
            Menu::Link {
                block,
                range,
                only_link,
            } => {
                let (block, range) = if arrival.touches(block) {
                    arrival.map_range(block, range)?
                } else {
                    (block, range)
                };
                Some(Menu::Link {
                    block,
                    range,
                    only_link,
                })
            }
            Menu::Add { block, .. }
            | Menu::Block { block, .. }
            | Menu::OrderedNumber { block, .. }
            | Menu::Lang { block, .. }
            | Menu::CalloutColor { block, .. }
            | Menu::Equation { block, .. }
            | Menu::Button { block, .. }
            | Menu::Reminder { block, .. }
            | Menu::Emoji {
                target: EmojiTarget::Callout(block),
                ..
            } => (!arrival.touches(block)).then_some(menu),
            Menu::Emoji {
                target: EmojiTarget::DocIcon,
                ..
            } => Some(menu),
            Menu::CellBg => self.core.cell_sel.is_some().then_some(menu),
            // They act on the selection.
            Menu::Ctx { .. } | Menu::TurnInto | Menu::Align | Menu::Color | Menu::TbMore => {
                (!selection_touched).then_some(menu)
            }
        });
        // A query typed for a list is counted from where it began.
        if self
            .slash
            .as_ref()
            .is_some_and(|s| arrival.touches(s.block))
        {
            self.slash = None;
        }
        if self
            .mention
            .as_ref()
            .is_some_and(|m| arrival.touches(m.block))
        {
            self.mention = None;
        }
        // A held button's selection was counted in the words as they were.
        self.selecting = None;
        if selection_touched {
            self.sel_drag = None;
            self.caret_row_end = None;
        }
        self.goal_x = None;
        self.hide_link_card(cx);
        // A caption being typed in does not take the document's text by itself.
        if let Some(id) = self.caption_editing
            && arrival.touches(id)
            && let Some(field) = self.caption_field(id)
            && let Some((_, text)) = self.core.block(id).and_then(super::caption::caption_text)
        {
            field.update(cx, |f, cx| f.follow_text(&text, cx));
        }
        self.cat_generation = None;
        self.struct_key = None;
        self.cat_width.0 = None;
        self.ro_doc = self.read_only.then(|| self.core.doc.clone());
        self.ro_gen = self.core.generation;
        // Vim stays in the mode it is in: in Insert, the next letter is still a letter.
        self.vim.flash = Default::default();
        self.refresh_find(false, cx);

        self.keep_rows = rows;
        self.reveal = line.map(|y| (Reveal::Stay(f32::from(y)), 0));
        self.autoscroll = false;
        // Not `Changed`: every window showing the note takes the arrival itself, so none is copied
        // over another.
        if arrival.owes_save() {
            cx.emit(EditorEvent::Owed);
        }
        cx.notify();
    }

    /// The blocks of the rows from the page's top down, with where each stands.
    fn rows_on_screen(&self) -> Rows {
        let top = self.page.logical_scroll_top();
        let height = self.page.viewport_bounds().size.height;
        let first = self.page.row_top(top.item_ix);
        let mut rows = Rows::new();
        for ix in top.item_ix..self.items.len() {
            let below = self.page.row_top(ix) - first;
            if below > height {
                break;
            }
            let id = match &self.items[ix] {
                super::render::Item::Header => Some(TITLE),
                super::render::Item::Block { path, .. } => {
                    super::render::block_at_path(&self.core.doc, path)
                }
                super::render::Item::Below => None,
            };
            if let Some(id) = id {
                rows.push((id, top.offset_in_item - below));
            }
        }
        rows
    }

    /// Puts the page back by the first of `keep_rows` still there, once its rows are known.
    pub(super) fn hold_kept_rows(&mut self) {
        let rows = std::mem::take(&mut self.keep_rows);
        let kept = rows
            .iter()
            .find_map(|&(id, down)| Some((self.item_of(id)?, down)));
        if let Some((ix, down)) = kept {
            self.page.hold(ix, down, None);
        }
    }

    /// A caption whose block a change took away keeps no keys: what is typed next goes to the
    /// note.
    pub(super) fn leave_gone_caption(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.caption_editing
            && self.core.block(id).is_none()
        {
            self.caption_editing = None;
            window.focus(&self.focus, cx);
        }
    }
}
