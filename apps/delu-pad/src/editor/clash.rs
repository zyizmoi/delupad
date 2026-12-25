//! A sync clash on the page (docs/spec/sync-clash-and-caret.md §2, §4.1): one block, drawn as the
//! note reads here with each other version under its label. The versions are read from the block's
//! own bytes and drawn as a still copy: nothing in them takes a caret or a press.

use super::core::{Pos, Selection};
use super::render::{Env, R, Reveal};
use super::text::LayoutCache;
use super::view::{Deleted, Editor, Menu};
use crate::feishu_theme::Theme;
use crate::model::*;
use delu_doc::clash::Clash;
use delu_doc::editor::arrive::Arrival;
use gpui::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;
use std::rc::Rc;

/// How far outside the clash its ring stands (the mockup's `outline-offset: 8px`), with the
/// ring's own 2 px.
pub(super) const RING_OUT: f32 = 10.;

/// The note's clash blocks and what each draws.
#[derive(Default)]
pub(crate) struct Clashes {
    /// `core.generation` the places were counted at; `None` to count again.
    at: Option<u64>,
    /// Each clash block's first pair among the note's: what the labels and the choices count by.
    places: HashMap<BlockId, usize>,
    drawn: RefCell<HashMap<BlockId, Rc<Drawn>>>,
}

/// One clash's versions, read once for as long as the note and its labels stay as they are.
struct Drawn {
    /// The note's own reading.
    words: Vec<Block>,
    /// Each other version, with its pair's place among the note's.
    others: Vec<(usize, Vec<Block>)>,
}

#[cfg(test)]
impl Editor {
    /// Gives the keys to the label of pair `ordinal`, as a screen reader does.
    pub(crate) fn test_focus_clash_label(
        &self,
        ordinal: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let handle = self.clash_focus.borrow().get(&ordinal).cloned();
        handle.expect("the label is drawn").focus(window, cx);
    }
}

/// The clash block holding pair `ordinal`, and which of its own pairs that is.
fn holding(places: &HashMap<BlockId, usize>, ordinal: usize) -> Option<(BlockId, usize)> {
    places
        .iter()
        .filter(|&(_, &first)| first <= ordinal)
        .max_by_key(|&(_, &first)| first)
        .map(|(&id, &first)| (id, ordinal - first))
}

/// `other` as it hangs under `words`.
fn hung(mut other: Vec<Block>, words: &[Block]) -> Vec<Block> {
    match other.as_mut_slice() {
        // A lone list item is words under words: the marker above says what it is.
        [b] if b.children.is_empty()
            && matches!(
                b.kind,
                BlockKind::Bullet | BlockKind::Ordered { .. } | BlockKind::Todo { .. }
            ) =>
        {
            b.kind = BlockKind::Text;
        }
        // Of a table, the header and the rows that differ; merged cells keep it whole.
        [b] => {
            if let ([mine], BlockKind::Table(theirs)) = (words, &mut b.kind)
                && let BlockKind::Table(mine) = &mine.kind
            {
                let merged = theirs.rows.iter().flatten().any(|c| c.rowspan > 1);
                let same = |i: usize| {
                    let said = |row: &[TableCell]| {
                        row.iter()
                            .flat_map(|c| c.blocks.iter().map(|b| b.text.clone()))
                            .collect::<Vec<_>>()
                    };
                    mine.rows.get(i).map(|r| said(r)) == theirs.rows.get(i).map(|r| said(r))
                };
                let head = theirs.header_rows;
                let differ: Vec<bool> = (0..theirs.rows.len()).map(|i| !same(i)).collect();
                if !merged && differ.iter().skip(head).any(|d| *d) {
                    let mut i = 0;
                    theirs.rows.retain(|_| {
                        let keep = i < head || differ.get(i) == Some(&true);
                        i += 1;
                        keep
                    });
                }
            }
        }
        _ => {}
    }
    other
}

impl Editor {
    /// Counts the note's clashes again after an edit, and drops what was read from them.
    pub(crate) fn refresh_clashes(&mut self) {
        if self.clashes.at == Some(self.core.generation) {
            return;
        }
        self.clashes.at = Some(self.core.generation);
        self.clashes.drawn.get_mut().clear();
        let places = &mut self.clashes.places;
        places.clear();
        let mut next = 0;
        self.core.doc.for_each_block(|b| {
            if let BlockKind::Clash(clash) = &b.kind {
                places.insert(b.id, next);
                next += clash.pair_count();
            }
        });
    }

    /// Another note, or new labels: nothing counted or read holds.
    pub(crate) fn invalidate_clashes(&mut self) {
        self.clashes = Clashes::default();
    }

    /// The first pair of the clash block `id` among the note's pairs.
    pub(crate) fn clash_place(&self, id: BlockId) -> Option<usize> {
        self.clashes.places.get(&id).copied()
    }

    /// The clash block pair `ordinal` is in, where it is on the page: a property's is not.
    pub(super) fn clash_block_of(&self, ordinal: usize) -> Option<BlockId> {
        let (id, _) = holding(&self.clashes.places, ordinal)?;
        let property = matches!(self.core.block(id).map(|b| &b.kind), Some(BlockKind::Clash(c)) if c.is_property());
        (!property).then_some(id)
    }

    /// Counts the clashes of a change the note now holds; [`Self::refresh_clashes`] was called
    /// before it. The change may bring or take another clash above a pair, so what is kept by a
    /// pair's number (the open choices, the phone's sheet, a label's keys and where it was
    /// painted) moves to the number the pair has now. The choices of a pair the change reached
    /// close: they were read from it.
    pub(super) fn follow_clashes(&mut self, arrival: &Arrival) {
        let was = std::mem::take(&mut self.clashes).places;
        self.refresh_clashes();
        let places = &self.clashes.places;
        let now = |ordinal: usize| {
            let (id, pair) = holding(&was, ordinal)?;
            Some((id, places.get(&id)? + pair))
        };
        let kept = |ordinal: usize| {
            now(ordinal)
                .filter(|&(id, _)| !arrival.touches(id))
                .map(|(_, ordinal)| ordinal)
        };
        self.menu = match self.menu.take() {
            Some(Menu::Clash { ordinal, selected }) => {
                kept(ordinal).map(|ordinal| Menu::Clash { ordinal, selected })
            }
            menu => menu,
        };
        self.clash_sheet.set(
            self.clash_sheet
                .get()
                .and_then(|(of, top)| Some((kept(of)?, top))),
        );
        // The page makes way again: what arrived may have pushed the pair under the sheet.
        self.clash_sheet_seen = None;
        let handles = self.clash_focus.get_mut();
        *handles = std::mem::take(handles)
            .into_iter()
            .filter_map(|(of, handle)| Some((now(of)?.1, handle)))
            .collect();
        let mut bounds = self.clash_bounds.borrow_mut();
        *bounds = std::mem::take(&mut *bounds)
            .into_iter()
            .filter_map(|(of, at)| Some((now(of)?.1, at)))
            .collect();
    }

    /// Once the phone's sheet is painted, scrolls its pair into view above it: nobody chooses
    /// between versions they cannot see.
    pub(super) fn make_way_for_clash_sheet(&mut self) {
        let sheet = match self.menu {
            Some(Menu::Clash { ordinal, .. }) if self.phone => {
                self.clash_sheet.get().filter(|(of, _)| *of == ordinal)
            }
            _ => None,
        };
        if sheet == self.clash_sheet_seen {
            return;
        }
        self.clash_sheet_seen = sheet;
        if let Some(id) = sheet.and_then(|(ordinal, _)| self.clash_block_of(ordinal)) {
            self.reveal = Some((Reveal::Above(id), 0));
        }
    }

    /// Whether the property clash `id` wears the ring.
    pub(crate) fn clash_ringed(&self, id: BlockId) -> bool {
        self.clash_ringed_while(id, self.frame.focused)
    }

    /// The ring's one rule, for the page and the properties: the caret on the clash while the
    /// note has the keys (`focused`), or find standing on it.
    fn clash_ringed_while(&self, id: BlockId, focused: bool) -> bool {
        (focused && self.core.clash_at_caret() == Some(id))
            || self.find_hits(id).iter().any(|(_, current)| *current)
    }

    /// The first clash that is a front matter property's: its block and its first pair's place.
    pub(crate) fn property_clash(&self) -> Option<(BlockId, usize)> {
        self.core
            .doc
            .blocks
            .iter()
            .filter(|b| matches!(&b.kind, BlockKind::Clash(c) if c.is_property()))
            .find_map(|b| Some((b.id, self.clash_place(b.id)?)))
    }

    /// Opens the choices of the clash the caret stands on; false where it stands on none.
    pub(super) fn open_clash_choices(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(id) = self.core.clash_at_caret() else {
            return false;
        };
        self.refresh_clashes();
        let Some(ordinal) = self.clash_place(id) else {
            return false;
        };
        self.menu = Some(Menu::Clash {
            ordinal,
            selected: 0,
        });
        cx.notify();
        true
    }

    /// Backspace and forward Delete where a clash is concerned: in its open choices they do
    /// nothing, and on the clash a new press opens them (a held key stops there). Neither ever
    /// removes a version.
    pub(super) fn clash_takes_delete(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if matches!(self.menu, Some(Menu::Clash { .. })) {
            return true;
        }
        if self.core.clash_at_caret().is_none() {
            return false;
        }
        if !crate::app::press_repeating(cx, window) {
            self.open_clash_choices(cx);
        }
        true
    }

    /// Puts `doc`, the note with pair `ordinal` settled, in place as one undo step, and the
    /// caret at the end of what was kept: the line that as many lines follow as followed the clash.
    pub(crate) fn settle_clash(&mut self, ordinal: usize, doc: Document, cx: &mut Context<Self>) {
        self.refresh_clashes();
        let clash = self.clash_block_of(ordinal);
        let units = self.core.units();
        // None for a property's clash, which is no line of the page.
        let after = units
            .iter()
            .position(|u| Some(u.id) == clash)
            .map(|at| units.len() - at - 1);
        self.replace_document_undoable(doc, cx);
        let Some(after) = after else {
            return;
        };
        let units = self.core.units();
        let kept = units.len().checked_sub(after + 1).map(|at| units[at].id);
        let caret = match (kept, units.first()) {
            (Some(id), _) => Pos::new(id, self.core.len_of(id)),
            // Nothing stands before what followed: the start of the note.
            (None, Some(first)) => Pos::new(first.id, 0),
            (None, None) => return,
        };
        self.core.sel = Selection::caret(caret);
        cx.notify();
    }

    /// Says so when an edit took a clash out of the note: it goes on the other devices too. An
    /// Undo or a Redo is no new act, and a choice replaces the note, which counts it afresh.
    pub(super) fn say_clash_deleted(&mut self, cx: &mut Context<Self>) {
        let held = self.clashes.places.len();
        if held == 0 || self.core.clash_count() >= held {
            return;
        }
        self.refresh_clashes();
        if !self.core.from_history() {
            self.undo_toast(
                crate::settings::tr("两个版本都已删除", "Both versions deleted"),
                cx,
            );
        }
    }

    fn drawn_clash(&self, id: BlockId, clash: &Clash) -> Rc<Drawn> {
        if let Some(drawn) = self.clashes.drawn.borrow().get(&id) {
            return drawn.clone();
        }
        let place = self.clash_place(id).unwrap_or_default();
        let info = &self.clash_info;
        // Yours is read first; where that is not known, the file's order.
        let reading = clash.reading(&|pair| info.pair(place + pair).mine_first == Some(false));
        // A version's pictures are beside the note, as the note's own are.
        let beside = |mut blocks: Vec<Block>, dir: Option<&Path>| {
            if let Some(dir) = dir {
                delu_doc::markdown::resolve_present(&mut blocks, dir);
            }
            blocks
        };
        let dir = info.dir.as_deref();
        let words = beside(reading.words, dir);
        let others = reading
            .others
            .into_iter()
            .map(|(pair, other)| (place + pair, hung(beside(other, dir), &words)))
            .collect();
        let drawn = Rc::new(Drawn { words, others });
        self.clashes.drawn.borrow_mut().insert(id, drawn.clone());
        drawn
    }
}

#[cfg(test)]
impl Editor {
    /// Every line the clash block `id` draws, its other versions' as well.
    pub(crate) fn clash_words(&mut self, id: BlockId) -> Vec<String> {
        self.refresh_clashes();
        let Some(BlockKind::Clash(clash)) = self.core.block(id).map(|b| &b.kind) else {
            return Vec::new();
        };
        let drawn = self.drawn_clash(id, clash);
        let others = drawn.others.iter().flat_map(|(_, blocks)| blocks);
        let mut words = Vec::new();
        for block in drawn.words.iter().chain(others) {
            words.push(block.text.text.clone());
        }
        words
    }
}

impl R<'_> {
    /// A clash block: the note's own reading, under it each pair's other version behind a margin
    /// line, and the focus ring round all of it while the caret stands on it.
    pub(super) fn clash_el(
        &self,
        id: BlockId,
        clash: &Clash,
        env: Env,
        cx: &mut Context<Editor>,
    ) -> AnyElement {
        // A property's is drawn among the properties.
        if clash.is_property() {
            return div().w_full().into_any_element();
        }
        let ed = self.ed;
        let info = &ed.clash_info;
        let drawn = ed.drawn_clash(id, clash);
        let ringed = ed.clash_ringed_while(id, self.focused);
        let still = R {
            ed,
            units: Rc::default(),
            eqnos: self.eqnos.clone(),
            focused: false,
            selected: Rc::default(),
            targets: RefCell::default(),
            flat: None,
            cache: Rc::new(RefCell::new(LayoutCache::default())),
            bounds: Rc::default(),
            ghost: true,
        };
        let color = crate::delu_theme::color;
        use crate::delu_theme::Token;
        let gone = |words: SharedString| {
            div()
                .font_family(crate::editor_theme::DOC_UI_FONT)
                .text_size(px(14.))
                .line_height(px(20.))
                .text_color(color(Token::Ink3))
                .child(words)
        };
        let mine = Env { root: false, ..env };
        let theirs = Env {
            color: Some(color(Token::Ink2)),
            width: (env.width - 18.).max(0.),
            ..mine
        };
        let mut col = div()
            .debug_selector(|| "clash".into())
            .relative()
            .flex()
            .flex_col()
            .w_full();
        // Whose words come first is not known: one label at the top names both.
        let first = drawn.others.first().map(|(place, _)| info.pair(*place));
        let top = drawn
            .others
            .first()
            .map(|(place, _)| *place)
            .filter(|place| !info.pair(*place).known());
        if let Some(place) = top {
            col = col.child(ed.clash_label_el(place, ringed, cx));
        }
        col = if !drawn.words.is_empty() {
            col.child(still.blocks(&drawn.words, mine, cx))
        } else if first.is_some_and(|p| p.known() && p.deleted() == Some(Deleted::Here)) {
            col.child(gone("You deleted this paragraph.".into()))
        } else {
            col.child(gone("Deleted in this version".into()))
        };
        for (place, other) in &drawn.others {
            let pair = info.pair(*place);
            let mut under = div()
                .mt(px(12.))
                .pl(px(16.))
                .border_l_2()
                .border_color(color(if ringed { Token::Ink3 } else { Token::Rule2 }))
                .flex()
                .flex_col()
                .w_full()
                .hover(|s| s.bg(Theme::fill_hover()));
            under = if top == Some(*place) {
                under.pt(px(2.))
            } else {
                under.child(ed.clash_label_el(*place, ringed, cx))
            };
            col = col.child(if !other.is_empty() {
                under.child(still.blocks(other, theirs, cx))
            } else if pair.deleted() == Some(Deleted::There) {
                under.child(gone(format!("Deleted on {}", pair.device()).into()))
            } else {
                under.child(gone("Deleted in this version".into()))
            });
        }
        if ringed {
            col = col.child(clash_ring("clash-ring", RING_OUT, 14.));
        }
        col.into_any_element()
    }
}

/// The focus ring round a clash, `out` outside it, drawn over it so nothing moves.
pub(crate) fn clash_ring(name: &'static str, out: f32, radius: f32) -> Div {
    div()
        .debug_selector(move || name.into())
        .absolute()
        .top(px(-out))
        .left(px(-out))
        .right(px(-out))
        .bottom(px(-out))
        .rounded(px(radius))
        .border(px(crate::design::focus::RING_W))
        .border_color(crate::design::color::focus_ring())
}
