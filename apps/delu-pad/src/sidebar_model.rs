//! The sidebar's flattened model: what its rows show, rebuilt when its inputs change.
//!
//! Zed's project panel flattens its tree when the worktree changes and draws only the rows in view
//! from a `uniform_list` (`zed:crates/project_panel/src/project_panel.rs:7784`, `:4628`). The
//! sidebar does the same: [`SidebarModel`] holds the counts, the Today / Inbox / Pinned lists and
//! the Notes tree's rows (depth, folded or not, count), each under its own key, so a hover, a scroll
//! or a frame at rest builds no list over the library. See docs/architecture/perf-shell-plan.md.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::rc::Rc;

use gpui::{SharedString, UniformListScrollHandle};

use crate::app::Workspace;

/// A list row's height: the row's 28 px and the 1 px gap under it.
pub(crate) const ROW_H: f32 = 29.;

/// One row of the Notes tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TreeRow {
    pub id: String,
    pub title: SharedString,
    pub depth: usize,
    pub folder: bool,
    pub open: bool,
    /// Documents under a folder.
    pub count: Option<usize>,
    /// A synthetic "Show all n" row under a folder whose `Folder/*` hides `n` notes (B2-23).
    pub hidden: Option<usize>,
    /// The file's modified time, which the phone library's rows show as "2 min ago". The desktop
    /// sidebar does not show it; the phone list formats it for the rows in view, without looking
    /// the entry up.
    pub modified: u64,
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
    order: Option<usize>,
    single: bool,
    /// The folders whose "Show all n" was pressed (B2-23).
    show_all: (usize, u64),
}

/// The sidebar's lists, built from the Workspace's entries when their key moves.
pub(crate) struct SidebarModel {
    stats: Option<StatsKey>,
    rows_key: Option<RowsKey>,
    /// Notes in the library (the footer's count).
    pub files: usize,
    /// Documents under each folder, by folder id.
    pub counts: Rc<HashMap<String, usize>>,
    /// Today, Inbox and Pinned: their notes as indexes into the workspace's entries, in the page's
    /// order (B2-25). Rebuilt with the counts, so a frame only reads what it draws.
    pub quick: [Vec<usize>; 3],
    pub rows: Rc<Vec<TreeRow>>,
    /// The rows the phone library shows: `rows` without the desktop sidebar's "Show all n"
    /// rows, which the phone list never had. Built with `rows`, so a frame indexes it.
    pub phone_rows: Rc<Vec<usize>>,
    /// The list's scroll position, kept across rebuilds.
    pub scroll: UniformListScrollHandle,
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
            files: 0,
            counts: Rc::default(),
            quick: Default::default(),
            rows: Rc::new(vec![]),
            phone_rows: Rc::new(vec![]),
            scroll: UniformListScrollHandle::new(),
            rebuilds: 0,
            built: Default::default(),
        }
    }
}

/// The list's items: the tree's rows, then the refused files' label and rows (when there
/// are any), then "Linked here" with its label (when there are links) and the "Show all
/// connections" row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Layout {
    tree: usize,
    refused: usize,
    linked: usize,
    show_all: bool,
}

/// What item `i` of a [`Layout`] shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Item {
    Tree(usize),
    /// "Not UTF-8 — left untouched", with the count at the end of the list.
    RefusedLabel,
    Refused(usize),
    Label,
    Linked(usize),
    ShowAll,
    /// Blank room under the last row, where the shifted Linked rows spill (see [`LINKED_SHIFT`]).
    Pad,
}

/// The mockup's `.sb-label` is 18 / 16 / 6 px (about 39 px above the first row); a list row is
/// only 29 px, so the label and the rows under it are painted this much lower than their slot
/// (the list clips only at its own bounds) and one blank item at the end makes room.
pub(crate) const LINKED_SHIFT: f32 = 10.;

impl Layout {
    pub(crate) fn new(tree: usize, linked: usize, show_all: bool, refused: usize) -> Self {
        Layout {
            tree,
            refused,
            linked,
            show_all,
        }
    }

    pub(crate) fn len(&self) -> usize {
        self.tree
            + self.refused_shown()
            + self.refused
            + self.label()
            + self.linked
            + usize::from(self.show_all)
            + self.pad()
    }

    /// The index of the first row under the "Linked here" label.
    pub(crate) fn first_linked(&self) -> usize {
        self.tree + self.refused_shown() + self.refused + self.label()
    }

    /// The index of the refused group's label: what `Show` scrolls to the top.
    pub(crate) fn refused_label(&self) -> usize {
        self.tree
    }

    /// The first item drawn `LINKED_SHIFT` lower than its slot: under the refused group's
    /// label, else under "Linked here".
    pub(crate) fn shifted_from(&self) -> Option<usize> {
        if self.refused > 0 {
            Some(self.tree)
        } else if self.linked > 0 {
            Some(self.first_linked())
        } else {
            None
        }
    }

    fn label(&self) -> usize {
        usize::from(self.linked > 0)
    }

    fn refused_shown(&self) -> usize {
        usize::from(self.refused > 0)
    }

    fn pad(&self) -> usize {
        usize::from(self.refused > 0 || self.linked > 0)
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
        j -= self.refused;
        if self.label() == 1 {
            if j == 0 {
                return Item::Label;
            }
            j -= 1;
        }
        if j < self.linked {
            Item::Linked(j)
        } else if self.show_all && j == self.linked {
            Item::ShowAll
        } else {
            Item::Pad
        }
    }
}

pub(crate) fn open_key(open: &std::collections::HashSet<String>) -> (usize, u64) {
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
        self.sidebar_model.files = self
            .entries
            .iter()
            .filter(|e| self.shell_is_note(e))
            .count();
        // one pass over the entries: an id to its place, for the three lists' ids
        let at: std::collections::HashMap<&str, usize> = self
            .entries
            .iter()
            .enumerate()
            .map(|(i, e)| (e.id.as_str(), i))
            .collect();
        let quick = [
            self.shell_today()
                .iter()
                .filter_map(|e| at.get(e.id.as_str()).copied())
                .collect(),
            self.shell_inbox()
                .iter()
                .filter_map(|e| at.get(e.id.as_str()).copied())
                .collect(),
            self.shell_pinned()
                .iter()
                .filter_map(|e| at.get(e.id.as_str()).copied())
                .collect(),
        ];
        self.sidebar_model.quick = quick;
        self.sidebar_model.counts = Rc::new(self.shell_counts());
        self.sidebar_model.stats = Some(stats);
        true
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
            order: self
                .shell
                .order()
                .map(|o| o.len() + self.shell.listed().len()),
            single,
            show_all: open_key(&self.show_all_folders),
        };
        if self.sidebar_model.rows_key == Some(key) && !rebuilt {
            return;
        }
        let counts = self.sidebar_model.counts.clone();
        let rows = self.build_tree_rows(single, &counts);
        let phone_rows = rows
            .iter()
            .enumerate()
            .filter(|(_, r)| r.hidden.is_none())
            .map(|(i, _)| i)
            .collect();
        self.sidebar_model.rows = Rc::new(rows);
        self.sidebar_model.phone_rows = Rc::new(phone_rows);
        self.sidebar_model.rows_key = Some(key);
        self.sidebar_model.rebuilds += 1;
    }

    fn build_tree_rows(&self, single: bool, counts: &HashMap<String, usize>) -> Vec<TreeRow> {
        let is_open =
            |id: &str| self.expanded.contains(id) || crate::shared_store::top_of_row(id).is_some();
        let rows: Vec<(&crate::store::Entry, usize)> = crate::tree::Tree::new(&self.entries)
            .rows(is_open)
            .into_iter()
            // With one top-level folder the library itself stands for the tree: its own row goes
            // and its contents take its place (the depths below move up one). Dropping the notes at
            // depth 1 as well emptied the whole Notes list of a one-library window.
            .filter(|(e, _)| !(single && crate::shared_store::top_of_row(&e.id).is_some()))
            .map(|(e, d)| (e, if single { d.saturating_sub(1) } else { d }))
            .collect();
        let rows = match self.shell.order() {
            Some(order) if !order.is_empty() => {
                crate::delu_shell::reorder(rows, order, self.shell.listed(), &self.show_all_folders)
            }
            _ => rows,
        };
        let row = |e: &crate::store::Entry, depth: usize| {
            let folder = e.meta.folder.is_some() && e.note.is_none();
            TreeRow {
                id: e.id.clone(),
                title: crate::settings::display_title(&e.title).into(),
                depth,
                folder,
                open: is_open(&e.id),
                count: if folder {
                    counts.get(&e.id).copied()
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
            let hidden = if folder && is_open(&e.id) {
                self.hidden_children(e)
            } else {
                0
            };
            out.push(row(e, depth));
            i += 1;
            // the folder's own rows first, then "Show all n" at its foot (B2-23)
            while i < rows.len() && rows[i].1 > depth {
                let (c, d) = rows[i];
                out.push(row(c, d));
                i += 1;
            }
            if hidden > 0 {
                out.push(TreeRow {
                    id: format!("more:{}", e.id),
                    title: format!("Show all {hidden}").into(),
                    depth: depth + 1,
                    folder: false,
                    open: false,
                    count: None,
                    hidden: Some(hidden),
                    modified: 0,
                });
            }
        }
        out
    }

    /// The notes directly under `folder` that its `Folder/*` line hides (B2-23): what "Show all n"
    /// counts. 0 when no wildcard covers the folder, or the folder is already shown in full.
    fn hidden_children(&self, folder: &crate::store::Entry) -> usize {
        let Some(order) = self.shell.order() else {
            return 0;
        };
        // already showing every note: nothing left to reveal
        if self.show_all_folders.contains(&folder.id) {
            return 0;
        }
        if !crate::delu_shell::wildcard_covers(order, &folder.meta.rel) {
            return 0;
        }
        let listed = self.shell.listed();
        self.entries
            .iter()
            .filter(|e| e.meta.parent.as_deref() == Some(folder.id.as_str()))
            .filter(|e| e.note.is_none() && !e.meta.attachment())
            .filter(|e| !crate::delu_shell::named_by_order(order, listed, e))
            .count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_places_the_tree_then_linked_then_show_all() {
        let l = Layout::new(3, 2, true, 0);
        assert_eq!(l.len(), 3 + 1 + 2 + 1 + 1);
        let items: Vec<Item> = (0..l.len()).map(|i| l.at(i)).collect();
        assert_eq!(
            items,
            [
                Item::Tree(0),
                Item::Tree(1),
                Item::Tree(2),
                Item::Label,
                Item::Linked(0),
                Item::Linked(1),
                Item::ShowAll,
                Item::Pad
            ]
        );
    }

    #[test]
    fn layout_has_no_label_without_links() {
        let l = Layout::new(2, 0, true, 0);
        assert_eq!(l.len(), 3);
        assert_eq!(l.at(2), Item::ShowAll);
        assert_eq!(Layout::new(0, 0, false, 0).len(), 0);
    }

    /// The refused files are a group after the tree and before "Linked here" (`Layout`'s
    /// order), never interleaved with notes: `tree, refused_label, refused, linked_label,
    /// linked, show_all, pad`.
    #[test]
    fn layout_places_the_refused_group_before_linked() {
        let l = Layout::new(3, 2, true, 2);
        assert_eq!(l.len(), 3 + 1 + 2 + 1 + 2 + 1 + 1);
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
                Item::Label,
                Item::Linked(0),
                Item::Linked(1),
                Item::ShowAll,
                Item::Pad
            ]
        );
        assert_eq!(l.refused_label(), 3);
        assert_eq!(l.shifted_from(), Some(3));
        // No links: the group is the last thing before the pad, and nothing is shown without it.
        let l = Layout::new(2, 0, false, 1);
        assert_eq!(
            (0..l.len()).map(|i| l.at(i)).collect::<Vec<_>>(),
            [
                Item::Tree(0),
                Item::Tree(1),
                Item::RefusedLabel,
                Item::Refused(0),
                Item::Pad
            ]
        );
        assert_eq!(Layout::new(2, 3, false, 0).shifted_from(), Some(3));
        assert_eq!(Layout::new(2, 0, false, 0).shifted_from(), None);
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
