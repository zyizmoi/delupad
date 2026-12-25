//! The sidebar tree's shared pieces: row clicks and keyboard rows
//! (`tree_rows`), where a carried card or row would drop in it, 手动排序
//! reorders from the folder page, and the `Spring`/`Fade` animation
//! primitives the folder cards use. The drag itself is one state for cards
//! and rows (`folder_card::CardDrag`); a drop into a folder is 移动到
//! (`move_keys`).

use crate::app::Workspace;
use crate::sidebar_model::ROW_H;
use crate::store::{Entry, EntryKey};
use crate::theme::Theme;
use crate::tree_writes::{PendingMove, TreeWrite};
use crate::ui::{icon, ui_text};
use gpui::{prelude::FluentBuilder, *};
use std::collections::HashSet;
use std::ops::Range;

/// Where a drag would drop.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Over {
    /// A folder's card or list row on the page.
    Card(String),
    /// A folder of the sidebar's tree: its row is lit with all it holds, or the whole list when it
    /// is the one library's top level, which has no row.
    Tree(EntryKey),
}

/// The part of the tree lit for a drop.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum TreeLit {
    /// A folder's row and the rows of all in it.
    Rows(Range<usize>),
    /// The whole list: the top level of the one library.
    All,
}

/// A damped spring per axis; the layout uses (x, y, width), the drop wash (x, y, width, height).
#[derive(Clone, Copy)]
pub(crate) struct Spring<const N: usize = 3> {
    pub p: [f32; N],
    pub v: [f32; N],
    pub target: [f32; N],
    remainder: [f32; N],
}
impl<const N: usize> Spring<N> {
    pub(crate) fn new(p: [f32; N]) -> Self {
        Self::from_to(p, p)
    }
    pub(crate) fn from_to(p: [f32; N], target: [f32; N]) -> Self {
        Self {
            p,
            v: [0.; N],
            target,
            remainder: [0.; N],
        }
    }
    pub(crate) fn step(&mut self, dt: f32) -> bool {
        if self.p == self.target && self.v == [0.; N] {
            self.remainder = [0.; N];
            return false;
        }
        let mut moving = false;
        for i in 0..N {
            if self.p[i] == self.target[i] && self.v[i] == 0. {
                self.remainder[i] = 0.;
                continue;
            }
            // Integrate relative to the target. At a deep row's absolute y a substep can be
            // smaller than one float increment, leaving the spring requesting frames forever.
            let mut distance = (self.p[i] - self.target[i]) + self.remainder[i];
            for _ in 0..4 {
                self.v[i] += (-420. * distance - 31. * self.v[i]) * dt / 4.;
                distance += self.v[i] * dt / 4.;
            }
            self.p[i] = self.target[i] + distance;
            self.remainder[i] = distance - (self.p[i] - self.target[i]);
            if distance.abs() < 0.05 && self.v[i].abs() < 0.1 {
                self.p[i] = self.target[i];
                self.v[i] = 0.;
                self.remainder[i] = 0.;
            } else {
                moving = true;
            }
        }
        moving
    }
}

/// A scalar spring for opacities and scales: `k` stiffness, `c` damping
/// (critical at 2√k; below that it overshoots, which is what the pops want).
#[derive(Clone, Copy)]
pub(crate) struct Fade {
    pub p: f32,
    pub v: f32,
    pub to: f32,
    k: f32,
    c: f32,
}
impl Fade {
    pub(crate) const fn new(p: f32, k: f32, c: f32) -> Self {
        Self {
            p,
            v: 0.,
            to: p,
            k,
            c,
        }
    }
    pub(crate) fn from(mut self, p: f32, to: f32) -> Self {
        self.p = p;
        self.to = to;
        self.v = 0.;
        self
    }
    pub(crate) fn step(&mut self, dt: f32) -> bool {
        if self.p == self.to && self.v == 0. {
            return false;
        }
        for _ in 0..4 {
            self.v += (self.k * (self.to - self.p) - self.c * self.v) * dt / 4.;
            self.p += self.v * dt / 4.;
        }
        if (self.p - self.to).abs() < 0.002 && self.v.abs() < 0.02 {
            self.p = self.to;
            self.v = 0.;
            false
        } else {
            true
        }
    }
    pub(crate) fn unit(&self) -> f32 {
        self.p.clamp(0., 1.)
    }
}

pub(crate) const QUICK: Fade = Fade::new(0., 520., 46.);

/// A row's face without its controls: folder cards' dragged paper. Folders keep one glyph, open or not.
pub(crate) fn row_face(e: &Entry) -> Div {
    div()
        .h(px(crate::sidebar::ROW_H))
        .w_full()
        .pl(px(6.))
        .flex()
        .items_center()
        .child(
            div()
                .size(px(20.))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .map(|d| match &e.icon {
                    _ if e.meta.folder.is_some() && e.note.is_none() => {
                        d.child(icon("folder", crate::sidebar::ROW_ICON, Theme::icon()))
                    }
                    _ if e.meta.named_by_file() => d.child(icon(
                        crate::search::file_glyph(&e.meta),
                        crate::sidebar::ROW_ICON,
                        Theme::icon(),
                    )),
                    Some(em) => d.text_size(px(13.)).line_height(px(20.)).child(em.clone()),
                    None => d.child(icon("doc", crate::sidebar::ROW_ICON, Theme::icon())),
                }),
        )
        .child(
            div()
                .pl(px(9.))
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .text_size(px(13.))
                .child(ui_text(crate::settings::display_title(&e.title))),
        )
}

impl Workspace {
    /// The tree's rows as shown (folded folders' insides left out), each with its depth, for the
    /// keys (`tree_keys`): the refused files' group follows the tree, as it does on screen.
    pub(crate) fn tree_rows(&self) -> Vec<(String, usize)> {
        let mut rows: Vec<(String, usize)> = self
            .sidebar_model
            .rows
            .iter()
            .map(|r| (r.id.clone(), r.depth))
            .collect();
        rows.extend(
            self.refused
                .iter()
                .map(|f| (crate::tree_keys::refused_key(f), 0)),
        );
        rows
    }
    /// Whether row `id` opens (a folder, a page with child pages).
    pub(crate) fn tree_opens(&self, id: &str) -> bool {
        self.sidebar_model
            .rows
            .iter()
            .any(|r| r.id == id && r.folder)
            || self.entries.iter().any(|e| {
                e.meta.parent.as_deref() == Some(id) || (e.id == id && e.meta.folder.is_some())
            })
    }
    /// Where row `id`'s "..." button sat when it was last drawn: the keyboard's menu hangs from it. The
    /// button is laid out at every row, hidden or not.
    pub(crate) fn tree_row_box(&self, i: usize) -> Option<Bounds<Pixels>> {
        let row = self.sidebar_model.rows.get(i)?;
        let tag = self.row_tag(&row.top, &row.id);
        self.more_bounds
            .borrow()
            .get(&format!("doc-{tag}"))
            .copied()
    }
    /// Scrolls the list so row `i` shows (Zed's project panel does the same with
    /// `scroll_to_item`, zed:crates/project_panel/src/project_panel.rs). The refused
    /// group's label takes one slot before its first row.
    pub(crate) fn tree_reveal(&mut self, i: usize) {
        let label = usize::from(i >= self.sidebar_model.rows.len());
        self.sidebar_model
            .scroll
            .scroll_to_item(i + label, gpui::ScrollStrategy::Nearest);
    }

    /// Which folder's `id` the folder page shows.
    pub(crate) fn shown_key(&self, id: &str) -> EntryKey {
        let shown = self.level_entries(self.folder_current.as_deref());
        shown
            .iter()
            .find(|e| e.id == id)
            .map_or_else(|| self.store.key(id), Entry::key)
    }

    /// The tree's list as last drawn, while it can take a drop.
    pub(crate) fn tree_list(&self) -> Option<ScrollHandle> {
        self.sidebar_model
            .takes_drops
            .then(|| self.sidebar_model.scroll.0.borrow().base_handle.clone())
    }

    /// Whether `at` is in the sidebar's column, where the page's own targets are out of reach.
    pub(crate) fn beside_tree(&self, at: Point<Pixels>) -> bool {
        self.tree_list().is_some_and(|l| at.x < l.bounds().right())
    }

    /// The row of the tree's list under `at`, counted past its end too (`None`: not over the
    /// list). Every row is `ROW_H` high, so the place is read from the scroll position.
    pub(crate) fn tree_row_under(&self, at: Point<Pixels>) -> Option<usize> {
        let list = self.tree_list()?;
        let b = list.bounds();
        b.contains(&at)
            .then(|| (f32::from(at.y - b.top() - list.offset().y) / ROW_H).max(0.) as usize)
    }

    /// Where row `i` of the tree's list is drawn.
    pub(crate) fn tree_row_at(&self, i: usize) -> Option<Bounds<Pixels>> {
        let list = self.tree_list()?;
        let b = list.bounds();
        Some(Bounds::new(
            point(
                b.left() + px(8.),
                b.top() + list.offset().y + px(i as f32 * ROW_H),
            ),
            size(b.size.width - px(16.), px(crate::sidebar::ROW_H)),
        ))
    }

    /// The top level of the one library shown, which has no row of its own in the tree.
    fn lone_top(&self) -> Option<EntryKey> {
        match self.store.shown_tops().as_slice() {
            [(key, ..)] => Some(EntryKey::new(key, &crate::shared_store::top_row(key))),
            _ => None,
        }
    }

    /// The folder a drop on row `i` of the list goes into, and the closed folder whose row it is.
    /// A note counts as the folder holding it (as in Finder and VS Code); a note with sub-notes and
    /// what is in it take nothing.
    pub(crate) fn tree_aim(&self, i: usize) -> (Option<EntryKey>, Option<EntryKey>) {
        let Some(r) = self.sidebar_model.rows.get(i) else {
            // under the last row: the one library's top level (the refused files' rows are none)
            let rows = crate::sidebar_model::Layout::new(
                self.sidebar_model.rows.len(),
                self.refused.len(),
            );
            return ((i >= rows.len()).then(|| self.lone_top()).flatten(), None);
        };
        if r.hidden.is_some() {
            // "Show all n": part of its folder
            let folder = r.id.trim_start_matches("more:");
            return (Some(EntryKey::new(&r.top, folder)), None);
        }
        let key = EntryKey::new(&r.top, &r.id);
        if r.folder {
            return (Some(key.clone()), (!r.open).then_some(key));
        }
        let parent = self
            .entry_at(&key)
            .filter(|e| e.meta.folder.is_none())
            .and_then(|e| e.meta.parent.as_deref());
        (parent.map(|p| EntryKey::new(&r.top, p)), None)
    }

    /// Of the carried rows, those a drop on `into` moves. None when it is no plain folder, or is one
    /// of them or in one (`within`); never one that is in it already.
    pub(crate) fn drop_moves(
        &self,
        carried: &[EntryKey],
        within: &HashSet<EntryKey>,
        into: &EntryKey,
    ) -> Vec<EntryKey> {
        let folder = self
            .entry_at(into)
            .is_some_and(|e| e.meta.folder.is_some() && e.note.is_none());
        if !folder || within.contains(into) {
            return vec![];
        }
        carried
            .iter()
            .filter(|k| {
                self.entry_at(k).is_some_and(|e| {
                    e.top != into.folder() || e.meta.parent.as_deref() != Some(into.id())
                })
            })
            .cloned()
            .collect()
    }

    /// What of the tree is lit for the drop being aimed.
    pub(crate) fn tree_lit(&self) -> Option<TreeLit> {
        let Some(Over::Tree(into)) = self.live_drag().and_then(|d| d.over()) else {
            return None;
        };
        let rows = &self.sidebar_model.rows;
        let at = rows
            .iter()
            .position(|r| r.folder && r.id == into.id() && r.top == into.folder());
        match at {
            Some(i) => {
                let inside = rows[i + 1..]
                    .iter()
                    .take_while(|r| r.depth > rows[i].depth)
                    .count();
                Some(TreeLit::Rows(i..i + 1 + inside))
            }
            None => (self.lone_top().as_ref() == Some(into)).then_some(TreeLit::All),
        }
    }

    /// 手动排序 on a folder's page: `id` put before `before` among its siblings (`None`: last),
    /// saved and undone like a sidebar drop.
    pub(crate) fn reorder_page_item(
        &mut self,
        id: &str,
        before: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if self.tab_refuses(cx) {
            return;
        }
        let row = self.shown_key(id);
        let parent = self.entry_at(&row).and_then(|e| e.meta.parent.clone());
        let top = row.folder().to_string();
        let mut movement = PendingMove {
            id: id.to_string(),
            top: Some(top.clone()),
            into: parent.is_some().then_some(top),
            parent,
            before,
            history: 0,
            joined: false,
        };
        let file_before = self.entries.to_vec();
        let beside = self.takes_new_id(&movement);
        self.apply_tree_move(&movement);
        movement.history = self.remember_tree_move(
            file_before,
            crate::settings::tr("拖拽移动", "Drag move"),
            beside,
        );
        self.queue_tree_write(TreeWrite::Move(movement), cx);
        self.sync_sub_pages(cx);
        cx.notify();
    }

    /// A click on a row. A folder opens its page and unfolds, like a page does;
    /// clicking the folder already shown only folds and unfolds it. Exactly this row's: a namesake
    /// in another folder is not it.
    pub(crate) fn sidebar_click_row(
        &mut self,
        row: &EntryKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(note) = self.entry_at(row).and_then(|e| e.note.clone()) {
            self.seed_title(row.id(), &note, window);
            self.open_entry(&EntryKey::new(row.folder(), &note), window, cx);
        } else if self.entry_at(row).is_some_and(|e| e.meta.folder.is_some()) {
            let shown = self.view == crate::app::View::Folder
                && self.folder_page_key().as_ref() == Some(row);
            if shown {
                if self.expanded.remove(row) {
                    // folded: nothing to release
                } else {
                    // Unfolded again: what was opened in it moves to its latest visit (`HELD`).
                    crate::folder_page::release_visits(Some(row.id()));
                    self.expanded.insert(row.clone());
                }
            } else if !self.open_folder(row, window, cx) {
                return;
            }
            // Its own row clicked: opened and unfolded (opening a folder elsewhere leaves the tree, #556).
            else {
                self.expanded.insert(row.clone());
            }
            cx.notify();
        } else {
            self.seed_title(row.id(), row.id(), window);
            self.open_entry(row, window, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Spring;

    /// A row thousands of rows down settles as one at the top does, in the same frames: its last
    /// substeps used to be smaller than one float step at that y, and it asked for frames forever.
    #[test]
    fn a_deep_row_settles_like_a_shallow_one() {
        let frames = |y: f32| {
            let mut s = Spring::<1>::from_to([y - 6.], [y]);
            let mut path = vec![];
            while s.step(1. / 120.) {
                path.push(s.p[0] - y);
                assert!(path.len() < 400, "still moving at y {y}");
            }
            path
        };
        let top = frames(0.);
        for y in [100., 5_000., 50_000., 100_000., 450_000.] {
            let deep = frames(y);
            assert!(
                deep.len().abs_diff(top.len()) <= 1,
                "y {y}: {} frames, at the top {}",
                deep.len(),
                top.len()
            );
        }
        // The motion near the origin is the old absolute integration's.
        let (mut p, mut v, mut old) = (-6f32, 0f32, vec![]);
        loop {
            for _ in 0..4 {
                v += (420. * (0. - p) - 31. * v) / 120. / 4.;
                p += v / 120. / 4.;
            }
            if p.abs() < 0.05 && v.abs() < 0.1 {
                break;
            }
            old.push(p);
        }
        assert_eq!(old.len(), top.len());
        for (a, b) in old.iter().zip(&top) {
            assert!((a - b).abs() < 1e-4, "{a} vs {b}");
        }
    }
}
