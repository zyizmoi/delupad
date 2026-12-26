//! The sidebar's flattened model: what its rows show, rebuilt when its inputs change.
//!
//! Zed's project panel flattens its tree when the worktree changes and draws only the rows in view
//! from a `uniform_list` (`zed:crates/project_panel/src/project_panel.rs:7784`, `:4628`). The
//! sidebar does the same: [`SidebarModel`] holds the counts, the Today / Inbox / Pinned lists and
//! the Notes tree's rows (depth, folded or not, count), each under its own key, so a hover, a scroll
//! or a frame at rest builds no list over the library.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::rc::Rc;

use gpui::{SharedString, UniformListScrollHandle};

use crate::app::Workspace;
use crate::note_name::Named;
use crate::store::EntryKey;

/// A list row's height: the row's 28 px and the 1 px gap under it.
pub(crate) const ROW_H: f32 = 29.;

/// How much further in each level of the tree starts, on every layout.
pub(crate) const INDENT: f32 = 16.;

/// One row of the Notes tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TreeRow {
    pub id: String,
    /// The top-level folder it is in (`Entry::top`): two folders' rows can share an id.
    pub top: String,
    /// What the row shows: a note without a title goes by its first words (`note_name`).
    pub title: SharedString,
    pub named: Named,
    pub depth: usize,
    pub folder: bool,
    pub open: bool,
    /// A folder with nothing in it: there is nothing to fold, so its row has no chevron.
    pub empty: bool,
    /// Documents under a folder.
    pub count: Option<usize>,
    /// A synthetic "Show n more" row under a folder whose `Folder/*` hides `n` notes (B2-23).
    pub hidden: Option<usize>,
    /// The file's modified time, which the phone library's rows show as "2 min ago". The desktop
    /// sidebar does not show it; the phone list formats it for the rows in view, without looking
    /// the entry up.
    pub modified: u64,
}

impl TreeRow {
    /// What stands at the row's right end: a folder's number, or when a note with nothing to call
    /// it by last changed.
    pub(crate) fn tail(&self) -> Option<String> {
        match self.named {
            Named::Blank => Some(crate::ui::when(self.modified)).filter(|s| !s.is_empty()),
            _ => self.count.map(|n| n.to_string()),
        }
    }
}

/// What a library edit or the calendar changes: the counts and the three quick lists.
#[derive(PartialEq, Eq, Clone, Copy)]
struct StatsKey {
    generation: u64,
    day: (i64, u32, u32),
}

/// What reshapes the tree: the library, the unfolded folders, the folder order and whether one
/// top-level folder stands for the library.
#[derive(PartialEq, Eq, Clone, Copy)]
struct RowsKey {
    generation: u64,
    open: (usize, u64),
    /// The main folders folded shut.
    folded: (usize, u64),
    order: Option<usize>,
    single: bool,
    /// The folders whose "Show n more" was pressed (B2-23).
    show_all: (usize, u64),
    /// The open note, when only that keeps its row in the tree ([`Workspace::kept_open`]).
    kept_open: (usize, u64),
}

/// The sidebar's lists, built from the Workspace's entries when their key moves.
pub(crate) struct SidebarModel {
    stats: Option<StatsKey>,
    rows_key: Option<RowsKey>,
    /// Notes per library (`Entry::top`), for the footer's count.
    files: HashMap<String, usize>,
    /// Documents under each folder, by folder id.
    pub counts: Rc<HashMap<EntryKey, usize>>,
    /// Today, Inbox and Pinned: their notes as indexes into the workspace's entries, in the page's
    /// order (B2-25). Rebuilt with the counts, so a frame only reads what it draws.
    pub quick: [Vec<usize>; 3],
    pub rows: Rc<Vec<TreeRow>>,
    /// Ids two of `rows` have (notes of one name in two folders): their elements are named by
    /// folder too.
    pub twice: std::collections::HashSet<String>,
    /// The list's scroll position, kept across rebuilds.
    pub scroll: UniformListScrollHandle,
    /// The list is on screen, docked or in the drawer, so a carried card or row can drop in it.
    pub takes_drops: bool,
    /// Times the tree's rows were built (tests, devtools).
    pub rebuilds: u32,
    /// Rows the list built in its last frame (tests, devtools).
    pub built: std::cell::Cell<usize>,
}

impl Default for SidebarModel {
    fn default() -> Self {
        Self {
            stats: None,
            rows_key: None,
            files: HashMap::new(),
            counts: Rc::default(),
            quick: Default::default(),
            rows: Rc::new(vec![]),
            twice: Default::default(),
            scroll: UniformListScrollHandle::new(),
            takes_drops: false,
            rebuilds: 0,
            built: Default::default(),
        }
    }
}

/// The list's items: the tree's rows, then the refused files' label and rows (when there
/// are any).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Layout {
    tree: usize,
    refused: usize,
}

/// What item `i` of a [`Layout`] shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Item {
    Tree(usize),
    /// "Not UTF-8. Left untouched.", with the count at the end of the list.
    RefusedLabel,
    Refused(usize),
    /// Blank room under the last row, where the shifted refused rows spill (see [`LABEL_SHIFT`]).
    Pad,
}

/// The mockup's `.sb-label` is 18 / 16 / 6 px (about 39 px above the first row); a list row is
/// only 29 px, so the label and the rows under it are painted this much lower than their slot
/// (the list clips only at its own bounds) and one blank item at the end makes room.
pub(crate) const LABEL_SHIFT: f32 = 10.;

impl Layout {
    pub(crate) fn new(tree: usize, refused: usize) -> Self {
        Layout { tree, refused }
    }

    pub(crate) fn len(&self) -> usize {
        self.tree + self.refused_shown() + self.refused + self.pad()
    }

    /// The index of the refused group's label: what `Show` scrolls to the top.
    pub(crate) fn refused_label(&self) -> usize {
        self.tree
    }

    /// The first item drawn `LABEL_SHIFT` lower than its slot: the refused group's label.
    pub(crate) fn shifted_from(&self) -> Option<usize> {
        (self.refused > 0).then_some(self.tree)
    }

    fn refused_shown(&self) -> usize {
        usize::from(self.refused > 0)
    }

    fn pad(&self) -> usize {
        usize::from(self.refused > 0)
    }

    pub(crate) fn at(&self, i: usize) -> Item {
        let mut j = i;
        if j < self.tree {
            return Item::Tree(j);
        }
        j -= self.tree;
        if self.refused_shown() == 1 {
            if j == 0 {
                return Item::RefusedLabel;
            }
            j -= 1;
        }
        if j < self.refused {
            return Item::Refused(j);
        }
        Item::Pad
    }
}

pub(crate) fn open_key<K: Hash>(open: &std::collections::HashSet<K>) -> (usize, u64) {
    // Order-free: the sum of each id's hash.
    let mut sum = 0u64;
    for id in open {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        id.hash(&mut h);
        sum = sum.wrapping_add(h.finish());
    }
    (open.len(), sum)
}

impl Workspace {
    /// Brings the counts and the quick lists up to date (what the touch sidebar shows as well):
    /// rebuilt when the library changes or the day turns. True when they were rebuilt.
    pub(crate) fn sync_sidebar_stats(&mut self) -> bool {
        let (y, m, d, ..) = delu_doc::time::civil(delu_doc::time::now());
        let stats = StatsKey {
            generation: self.entries.generation(),
            day: (y, m, d),
        };
        if self.sidebar_model.stats == Some(stats) {
            return false;
        }
        let mut files: HashMap<String, usize> = HashMap::new();
        for e in self.entries.iter().filter(|e| self.shell_is_note(e)) {
            match files.get_mut(&e.top) {
                Some(n) => *n += 1,
                None => {
                    files.insert(e.top.clone(), 1);
                }
            }
        }
        self.sidebar_model.files = files;
        // one pass over the entries: an id to its place, for the three lists' ids
        let at: std::collections::HashMap<(&str, &str), usize> = self
            .entries
            .iter()
            .enumerate()
            .map(|(i, e)| ((e.top.as_str(), e.id.as_str()), i))
            .collect();
        let quick = [
            self.shell_today()
                .iter()
                .filter_map(|e| at.get(&(e.top.as_str(), e.id.as_str())).copied())
                .collect(),
            self.shell_inbox()
                .iter()
                .filter_map(|e| at.get(&(e.top.as_str(), e.id.as_str())).copied())
                .collect(),
            self.shell_pinned()
                .iter()
                .filter_map(|e| at.get(&(e.top.as_str(), e.id.as_str())).copied())
                .collect(),
        ];
        self.sidebar_model.quick = quick;
        self.sidebar_model.counts = Rc::new(self.shell_counts());
        self.sidebar_model.stats = Some(stats);
        true
    }

    /// The footer's count: the notes of the library in front, which the name above speaks of.
    pub(crate) fn front_files(&self) -> usize {
        let files = &self.sidebar_model.files;
        if self.store.shown_tops().len() > 1 {
            let front = self.store.active_top();
            front.and_then(|k| files.get(&k).copied()).unwrap_or(0)
        } else {
            files.values().sum()
        }
    }

    /// Brings the sidebar's lists up to date: each part is rebuilt only when its key moved.
    pub(crate) fn sync_sidebar_model(&mut self, single: bool) {
        let rebuilt = self.sync_sidebar_stats();
        // a library that changed may have brought the hidden notes in: the reveal is the session's,
        // and a new listing starts it afresh (B2-23)
        let generation = self.entries.generation();
        if std::mem::replace(&mut self.show_all_gen, generation) != generation {
            self.show_all_folders.clear();
        }
        let key = RowsKey {
            generation,
            open: open_key(&self.expanded),
            folded: open_key(&self.folded_tops),
            order: self
                .shell
                .order()
                .map(|o| o.len() + self.shell.listed().len()),
            single,
            show_all: open_key(&self.show_all_folders),
            kept_open: open_key(&self.kept_open().into_iter().collect()),
        };
        if self.sidebar_model.rows_key == Some(key) && !rebuilt {
            return;
        }
        let counts = self.sidebar_model.counts.clone();
        let rows = self.build_tree_rows(single, &counts);
        let mut seen = std::collections::HashSet::new();
        self.sidebar_model.twice = rows
            .iter()
            .filter(|r| !seen.insert(r.id.as_str()))
            .map(|r| r.id.clone())
            .collect();
        self.sidebar_model.rows = Rc::new(rows);
        self.sidebar_model.rows_key = Some(key);
        self.sidebar_model.rebuilds += 1;
    }

    /// Whether the folder at `row` shows what is in it. A main folder does until it is folded, any
    /// other once it is unfolded.
    pub(crate) fn unfolded(&self, row: &EntryKey) -> bool {
        match crate::shared_store::top_of_row(row.id()) {
            Some(top) => !self.folded_tops.contains(top),
            None => self.expanded.contains(row),
        }
    }

    /// Folds or unfolds the folder at `row`: every arrow, key and drag goes through here.
    pub(crate) fn set_unfolded(&mut self, row: &EntryKey, open: bool) {
        match crate::shared_store::top_of_row(row.id()) {
            Some(top) if open => {
                self.folded_tops.remove(top);
            }
            Some(top) => {
                self.folded_tops.insert(top.to_string());
            }
            None if open => {
                self.expanded.insert(row.clone());
            }
            None => {
                self.expanded.remove(row);
            }
        }
    }

    /// Unfolds every folder above the entry `id`, so its row shows.
    pub(crate) fn unfold_above(&mut self, id: &str) {
        let up: Vec<EntryKey> = self.ancestors(id).iter().map(|e| e.key()).collect();
        for row in up {
            self.set_unfolded(&row, true);
        }
    }

    /// The name of a row's elements: its id, and its folder too when another row has the id.
    pub(crate) fn row_tag(&self, folder: &str, id: &str) -> String {
        if self.sidebar_model.twice.contains(id) {
            format!("{folder}-{id}")
        } else {
            id.to_string()
        }
    }

    /// The open note, when its folder's `Folder/*` line would hide its row: what is on screen is
    /// always in the tree, marked.
    fn kept_open(&self) -> Option<EntryKey> {
        let order = self.shell.order()?;
        let e = self.current_entry()?;
        let (dir, _) = e.meta.rel.rsplit_once('/')?;
        (crate::delu_shell::wildcard_covers(order, dir)
            && !crate::delu_shell::named_by_order(order, self.shell.listed(), e))
        .then(|| e.key())
    }

    fn build_tree_rows(&self, single: bool, counts: &HashMap<EntryKey, usize>) -> Vec<TreeRow> {
        // one main folder has no row here, so nothing could unfold it again
        let is_open = |e: &crate::store::Entry| {
            self.unfolded(&e.key()) || (single && crate::shared_store::top_of_row(&e.id).is_some())
        };
        let tree = crate::tree::Tree::new(&self.entries);
        let rows: Vec<(&crate::store::Entry, usize)> = tree
            .rows(is_open)
            .into_iter()
            // With one top-level folder the library itself stands for the tree: its own row goes
            // and its contents take its place (the depths below move up one). Dropping the notes at
            // depth 1 as well emptied the whole Notes list of a one-library window.
            .filter(|(e, _)| !(single && crate::shared_store::top_of_row(&e.id).is_some()))
            .map(|(e, d)| (e, if single { d.saturating_sub(1) } else { d }))
            .collect();
        let kept_open = self.kept_open();
        let rows = match self.shell.order() {
            Some(order) if !order.is_empty() => crate::delu_shell::reorder(
                rows,
                order,
                self.shell.listed(),
                &self.show_all_folders,
                kept_open.as_ref(),
            ),
            _ => rows,
        };
        let row = |e: &crate::store::Entry, depth: usize| {
            let folder = e.meta.folder.is_some() && e.note.is_none();
            let empty = folder && tree.children_of(e).is_empty();
            // a main folder may be empty only because it is not listed yet, so it claims no number
            let none = (empty && crate::shared_store::top_of_row(&e.id).is_none()).then_some(0);
            let name = crate::note_name::of(e);
            TreeRow {
                id: e.id.clone(),
                top: e.top.clone(),
                title: name.text,
                named: name.by,
                depth,
                folder,
                open: is_open(e),
                empty,
                count: if folder {
                    counts.get(&e.key()).copied().or(none)
                } else {
                    None
                },
                hidden: None,
                modified: if folder { 0 } else { e.meta.modified },
            }
        };
        let mut out: Vec<TreeRow> = Vec::with_capacity(rows.len());
        let mut i = 0;
        while let Some((e, depth)) = rows.get(i).copied() {
            let folder = e.meta.folder.is_some() && e.note.is_none();
            let hidden = if folder && is_open(e) {
                self.hidden_children(e, kept_open.as_ref())
            } else {
                0
            };
            out.push(row(e, depth));
            i += 1;
            // the folder's own rows first, then "Show n more" at its foot (B2-23)
            while i < rows.len() && rows[i].1 > depth {
                let (c, d) = rows[i];
                out.push(row(c, d));
                i += 1;
            }
            if hidden > 0 {
                out.push(TreeRow {
                    id: format!("more:{}", e.id),
                    top: e.top.clone(),
                    title: format!("Show {hidden} more").into(),
                    named: Named::Title,
                    depth: depth + 1,
                    folder: false,
                    open: false,
                    empty: false,
                    count: None,
                    hidden: Some(hidden),
                    modified: 0,
                });
            }
        }
        out
    }

    /// The notes directly under `folder` that its `Folder/*` line hides (B2-23): what "Show n more"
    /// counts. 0 when no wildcard covers the folder, or the folder is already shown in full.
    fn hidden_children(&self, folder: &crate::store::Entry, open: Option<&EntryKey>) -> usize {
        let Some(order) = self.shell.order() else {
            return 0;
        };
        // already showing every note: nothing left to reveal
        if self.show_all_folders.contains(&folder.key()) {
            return 0;
        }
        if !crate::delu_shell::wildcard_covers(order, &folder.meta.rel) {
            return 0;
        }
        let listed = self.shell.listed();
        self.entries
            .iter()
            .filter(|e| e.top == folder.top && e.meta.parent.as_deref() == Some(folder.id.as_str()))
            .filter(|e| e.note.is_none() && !e.meta.attachment())
            .filter(|e| !crate::delu_shell::named_by_order(order, listed, e))
            .filter(|e| open.is_none_or(|k| *k != e.key()))
            .count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_places_the_tree_then_the_refused_group() {
        let l = Layout::new(3, 2);
        assert_eq!(l.len(), 3 + 1 + 2 + 1);
        let items: Vec<Item> = (0..l.len()).map(|i| l.at(i)).collect();
        assert_eq!(
            items,
            [
                Item::Tree(0),
                Item::Tree(1),
                Item::Tree(2),
                Item::RefusedLabel,
                Item::Refused(0),
                Item::Refused(1),
                Item::Pad
            ]
        );
        assert_eq!(l.refused_label(), 3);
        assert_eq!(l.shifted_from(), Some(3));
    }

    #[test]
    fn layout_has_no_label_without_refused_files() {
        let l = Layout::new(2, 0);
        assert_eq!(l.len(), 2);
        assert_eq!(l.at(2), Item::Pad);
        assert_eq!(Layout::new(0, 0).len(), 0);
        assert_eq!(l.shifted_from(), None);
    }

    #[test]
    fn the_open_key_ignores_order_and_sees_a_change() {
        let a: std::collections::HashSet<String> = ["a", "b"].map(String::from).into();
        let b: std::collections::HashSet<String> = ["b", "a"].map(String::from).into();
        let c: std::collections::HashSet<String> = ["a", "c"].map(String::from).into();
        assert_eq!(open_key(&a), open_key(&b));
        assert_ne!(open_key(&a), open_key(&c));
    }
}
