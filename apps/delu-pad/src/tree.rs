//! 我的文档 as a page tree: parent links kept in the
//! index, the sidebar's expand state, 新建子页面, 移动到 and its dialog, and
//! the ancestor chain used by the header breadcrumbs.

use crate::app::Workspace;
use crate::design::{Button, Dialog, Field, FieldSize, Separator, scrim};
use crate::editor::view::SubPage;
use crate::input::{TextField, TextFieldEvent};
use crate::settings::display_title;
use crate::store::Entry;
use crate::store::EntryKey;
use crate::theme::{self, Theme};
use crate::ui::{ROW_RADIUS, icon, ui_text};
use gpui::{prelude::FluentBuilder, *};
use std::collections::{HashMap, HashSet};

/// Children of every page, keyed by parent (`None`: the top level, in list
/// order); siblings oldest first. A page whose parent is gone, or that sits
/// in a parent cycle, is shown at the top level.
pub(crate) struct Tree<'a> {
    roots: Vec<&'a Entry>,
    /// Children by (top-level folder, id): two folders can each hold a subfolder "Daily".
    kids: HashMap<(&'a str, &'a str), Vec<&'a Entry>>,
    /// Folder → its 正文 (#357), shown as the folder's own row, not among its children.
    notes: HashMap<(&'a str, &'a str), &'a str>,
}

impl<'a> Tree<'a> {
    pub fn new(entries: &'a [Entry]) -> Self {
        Self::with_order(entries, None)
    }

    /// 我的文档 ordered by the page list's setting (`order`), or — when it is
    /// not given — by the arrangement the user dragged into place.
    pub fn with_order(entries: &'a [Entry], order: Option<crate::folder_page::Order>) -> Self {
        // Only folders take children. Every step over all entries is one lookup in
        // this small table, not a set of every id: the tree is rebuilt each frame
        // the sidebar draws, and a vault of 15,000 notes made that 5 ms a frame.
        let mut fids: Vec<(&str, &str)> = vec![];
        let mut folder: rustc_hash::FxHashMap<(&str, &str), usize> = Default::default();
        for e in entries.iter().filter(|e| e.meta.folder.is_some()) {
            let at = (e.top.as_str(), e.id.as_str());
            folder.entry(at).or_insert_with(|| {
                fids.push(at);
                fids.len() - 1
            });
        }
        let parent = |e: &'a Entry| {
            e.meta
                .parent
                .as_deref()
                .filter(|p| *p != e.id)
                .and_then(|p| folder.get(&(e.top.as_str(), p)).copied())
        };
        let notes: HashMap<(&str, &str), &str> = entries
            .iter()
            .filter_map(|e| Some(((e.top.as_str(), e.id.as_str()), e.note.as_deref()?)))
            .collect();
        let is_note: HashSet<(&str, &str)> = notes.iter().map(|((top, _), n)| (*top, *n)).collect();
        // 本机文件 are not in 我的文档: the sidebar lists them on their own.
        let shown = |e: &&'a Entry| {
            !e.meta.local()
                && (is_note.is_empty() || !is_note.contains(&(e.top.as_str(), e.id.as_str())))
        };
        let mut roots: Vec<&Entry> = vec![];
        let mut kids: Vec<Vec<&Entry>> = vec![vec![]; fids.len()];
        let mut lifted: Vec<(&Entry, usize)> = vec![];
        for e in entries.iter().filter(shown) {
            match parent(e) {
                Some(p) => {
                    kids[p].push(e);
                    lifted.push((e, p));
                }
                None => roots.push(e),
            }
        }
        // Lift pages unreachable from the top level (cycles), in list order.
        let mut seen = vec![false; fids.len()];
        let mut stack: Vec<usize> = roots
            .iter()
            .filter_map(|e| folder.get(&(e.top.as_str(), e.id.as_str())).copied())
            .collect();
        while let Some(f) = stack.pop() {
            if !std::mem::replace(&mut seen[f], true) {
                stack.extend(
                    kids[f]
                        .iter()
                        .filter_map(|e| folder.get(&(e.top.as_str(), e.id.as_str())).copied()),
                );
            }
        }
        roots.extend(
            lifted
                .into_iter()
                .filter(|(_, p)| !seen[*p])
                .map(|(e, _)| e),
        );
        // `Meta::place`, then the id: the list is re-read often (each time the
        // window comes back) and must come out the same every time.
        let place = |a: &Entry, b: &Entry| (a.meta.place(), &a.id).cmp(&(b.meta.place(), &b.id));
        // `sort_by` hands out `&&Entry`; the comparisons take `&Entry`.
        let cmp = |a: &&Entry, b: &&Entry| match order {
            Some(o) => o.cmp(a, b),
            None => place(a, b),
        };
        roots.sort_by(cmp);
        let kids = kids
            .into_iter()
            .enumerate()
            .filter(|(f, v)| seen[*f] && !v.is_empty())
            .map(|(f, mut v)| {
                v.sort_by(cmp);
                (fids[f], v)
            })
            .collect();
        Tree { roots, kids, notes }
    }

    /// The children of folder `id`, for entries of one top-level folder (`None`: the top level).
    /// With several folders' entries use [`Self::children_of`].
    pub fn children(&self, id: Option<&str>) -> &[&'a Entry] {
        match id {
            None => &self.roots,
            Some(id) => self
                .kids
                .iter()
                .find(|((_, k), _)| *k == id)
                .map_or(&[], |(_, v)| v.as_slice()),
        }
    }

    /// The children of exactly this folder.
    pub fn children_of<'s>(&'s self, e: &'s Entry) -> &'s [&'a Entry] {
        self.kids
            .get(&(e.top.as_str(), e.id.as_str()))
            .map_or(&[], |v| v.as_slice())
    }

    /// Pre-order rows with their depth, descending into pages `open` says yes to.
    pub fn rows(&self, open: impl Fn(&Entry) -> bool) -> Vec<(&'a Entry, usize)> {
        let mut out = vec![];
        let mut stack: Vec<(&Entry, usize)> =
            self.children(None).iter().rev().map(|e| (*e, 0)).collect();
        while let Some((e, d)) = stack.pop() {
            out.push((e, d));
            if open(e) {
                stack.extend(self.children_of(e).iter().rev().map(|c| (*c, d + 1)));
            }
        }
        out
    }

    /// Of `ids`, those none of the others holds, in their order (上层优先): a folder
    /// picked with something in it is moved, copied or deleted once, as a whole.
    pub fn outermost(&self, ids: &[String]) -> Vec<String> {
        let inner: HashSet<String> = ids
            .iter()
            .flat_map(|id| self.subtree(id).into_iter().skip(1))
            .collect();
        let mut out: Vec<String> = vec![];
        for id in ids {
            if !inner.contains(id) && !out.contains(id) {
                out.push(id.clone());
            }
        }
        out
    }

    /// How many documents the rows `ids` hold under them (删除's 「包括其中的 M 篇文档」):
    /// each page inside, a folder with a 正文 counting as its document; not the rows themselves.
    pub fn docs_inside(&self, ids: &[String]) -> usize {
        let mut stack: Vec<&Entry> = self
            .outermost(ids)
            .iter()
            .flat_map(|id| self.children(Some(id)).iter().copied())
            .collect();
        let mut n = 0;
        while let Some(e) = stack.pop() {
            if e.meta.folder.is_none() || self.notes.contains_key(&(e.top.as_str(), e.id.as_str()))
            {
                n += 1;
            }
            stack.extend(self.children_of(e).iter().copied());
        }
        n
    }

    /// `id` and every page under it, folders' 正文 included.
    pub fn subtree(&self, id: &str) -> Vec<String> {
        let mut out = vec![id.to_string()];
        let mut i = 0;
        while i < out.len() {
            let mut kids: Vec<String> = self
                .notes
                .iter()
                .find(|((_, k), _)| *k == out[i].as_str())
                .map(|(_, n)| n.to_string())
                .into_iter()
                .collect();
            kids.extend(self.children(Some(&out[i])).iter().map(|e| e.id.clone()));
            out.extend(kids);
            i += 1;
        }
        out
    }
}

/// What a sidebar row or a folder page's card shows of `e`: its links, reminders and body stay behind.
pub(crate) fn face(e: &Entry) -> Entry {
    Entry {
        id: e.id.clone(),
        meta: e.meta.clone(),
        title: e.title.clone(),
        icon: e.icon.clone(),
        body: Default::default(),
        reminders: vec![],
        links: vec![],
        note: e.note.clone(),
        top: e.top.clone(),
    }
}

/// The one top-level folder of all `keys` (`None` for one not known, or none at all).
fn one_top(mut keys: impl Iterator<Item = Option<String>>) -> Option<String> {
    let first = keys.next()??;
    keys.all(|k| k.as_deref() == Some(first.as_str()))
        .then_some(first)
}

/// The 移动到 dialog's per-generation cache (A13-05): the tree, hidden set
/// and lowered folder titles rebuilt only when the entries or the expanded
/// set change, not every frame the dialog renders.
struct MoveCache {
    generation: u64,
    expanded: HashSet<EntryKey>,
    hidden: HashSet<EntryKey>,
    /// Parents with at least one child the dialog does not hide (a chevron).
    has_kids: HashSet<EntryKey>,
    /// [`Workspace::move_rows`] as (entry index, depth).
    rows: Vec<(usize, usize)>,
    /// Folder entries as (entry index, lowercase display title), for the
    /// query branch.
    lowered: Vec<(usize, String)>,
}

/// The 移动到 dialog.
pub struct MoveDialog {
    /// Pages being moved (each with its subtree).
    pub rows: Vec<EntryKey>,
    /// Chosen destination: a folder, or a top-level folder's row (`top_row`, its top level).
    /// Never `Some(None)`: there is no 我的文档 above the top-level folders to move to.
    pub target: Option<Option<EntryKey>>,
    pub expanded: HashSet<EntryKey>,
    pub search: Entity<TextField>,
    pub scroll: ScrollHandle,
    _subs: Vec<Subscription>,
    cache: std::cell::RefCell<Option<MoveCache>>,
}

impl Workspace {
    /// Ancestors of `id`, top level first.
    pub(crate) fn ancestors(&self, id: &str) -> Vec<&Entry> {
        // of two folders' notes or subfolders under one id, the ones in the opened note's folder
        self.ancestors_of(self.row_at(id).and_then(|i| self.entries.get(i)))
    }

    /// The folders above exactly `key`'s row, outermost first.
    pub(crate) fn ancestors_at(&self, key: &EntryKey) -> Vec<&Entry> {
        self.ancestors_of(self.entry_at(key))
    }

    fn ancestors_of<'a>(&'a self, start: Option<&'a Entry>) -> Vec<&'a Entry> {
        let id = start.map_or("", |e| e.id.as_str());
        let mut out: Vec<&Entry> = vec![];
        let mut cur = start;
        while let Some(p) = cur.and_then(|c| {
            let p = c.meta.parent.as_deref()?;
            let mut named = self.entries.iter().filter(|e| e.id == p);
            let first = named.next()?;
            std::iter::once(first)
                .chain(named)
                .find(|e| e.top == c.top)
                .or(Some(first))
        }) {
            if p.id == id || out.iter().any(|e| e.id == p.id) {
                break;
            }
            out.push(p);
            cur = Some(p);
        }
        // A folder's 正文 is the folder's row: the folder is not above it.
        if out.first().is_some_and(|f| f.note.as_deref() == Some(id)) {
            out.remove(0);
        }
        out.reverse();
        out
    }

    /// The row document `id` is shown as: its folder when it is the folder's
    /// 正文 (#357), so 删除, 移动 and 重命名 take the whole folder.
    pub(crate) fn row_of(&self, id: &str) -> String {
        self.entries
            .iter()
            .find(|e| e.note.as_deref() == Some(id))
            .map_or_else(|| id.to_string(), |f| f.id.clone())
    }

    /// Whether 新建子文档 is offered on `id`'s row: a document of the library, or one with children.
    pub(crate) fn takes_children(&self, id: &str) -> bool {
        self.takes_children_at(&self.store.key(id))
    }

    /// `takes_children` of exactly this row.
    pub(crate) fn takes_children_at(&self, row: &EntryKey) -> bool {
        self.entry_at(row).is_some_and(|e| match e.meta.folder {
            // a folder with a 正文 page takes pages under it; one a 数据库 lives in (with its 笔记) doesn't
            Some(_) => e.note.as_ref().is_some_and(|n| {
                self.entry_at(&EntryKey::new(row.folder(), n))
                    .is_none_or(|x| x.meta.kind.is_doc())
            }),
            None => {
                !e.meta.local()
                    && e.meta.kind.is_doc()
                    && !e.meta.markdown
                    && self.store.can_have_children(row)
            }
        })
    }

    /// The folder rows show their 正文's title and icon, also while it is typed.
    pub(crate) fn sync_note_rows(&mut self) {
        let generation = self.entries.generation();
        if generation == self.synced_note_generation {
            return;
        }
        self.synced_note_generation = generation;
        let notes: HashMap<String, usize> = self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, e)| e.note.is_some())
            .map(|(i, e)| (e.note.clone().unwrap(), i))
            .collect();
        if notes.is_empty() {
            return;
        }
        let picks: Vec<(usize, String, Option<String>)> = self
            .entries
            .iter()
            .filter_map(|e| {
                notes
                    .get(&e.id)
                    .map(|&f| (f, e.title.clone(), e.icon.clone()))
            })
            .collect();
        // Only when one differs: this runs on every list, and a change rebuilds the rows.
        if picks.iter().all(|(f, title, icon)| {
            self.entries[*f].title == *title && self.entries[*f].icon == *icon
        }) {
            return;
        }
        let entries = self.entries.edit();
        for (f, title, icon) in picks {
            let e = &mut entries[f];
            e.title = title;
            e.icon = icon;
        }
    }

    /// Expand the sidebar down to `id`. Only where the row was just made or changed (renamed,
    /// imported, created) and for 在侧栏中显示: opening a page leaves the folders as they are (#556).
    pub(crate) fn reveal_in_tree(&mut self, id: &str) {
        let keys: Vec<EntryKey> = self.ancestors(id).iter().map(|e| e.key()).collect();
        self.expanded.extend(keys);
    }

    /// 在侧栏中显示: the open page's row, its folders unfolded, the sidebar shown and
    /// scrolled to it (after the next layout, which places the rows that just appeared).
    pub(crate) fn reveal_current(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let id = match self.view {
            crate::app::View::Doc => self.current.as_deref().map(|c| self.row_of(c)),
            crate::app::View::Folder => self.folder_current.clone(),
            _ => None,
        };
        let Some(id) = id else { return };
        if self.focus_mode.on() {
            self.leave_focus(window, cx);
        }
        self.set_sidebar(true, cx);
        self.reveal_in_tree(&id);
        // Two frames: the first lays out the unfolded rows, the second has measured them.
        let this = cx.entity().downgrade();
        window.on_next_frame(move |window, _| {
            window.on_next_frame(move |_, cx| {
                let _ = this.update(cx, |w, cx| {
                    if let Some(i) = w.tree_rows().iter().position(|(r, _)| *r == id) {
                        w.tree_reveal(i);
                        cx.notify();
                    }
                });
            })
        });
        cx.notify();
    }

    /// Hand the open document its child pages (for 子页面列表 blocks).
    pub(crate) fn sync_sub_pages(&mut self, cx: &mut Context<Self>) {
        let (Some(id), Some(ed)) = (self.current.clone(), self.editor.clone()) else {
            return;
        };
        let tree = Tree::new(&self.entries);
        let parent = self.current_entry().and_then(|e| {
            let parent = e.meta.parent.as_deref()?;
            self.entry_at(&EntryKey::new(&e.top, parent))
        });
        let pages = parent
            .map_or_else(|| tree.children(None), |p| tree.children_of(p))
            .iter()
            .filter(|e| e.id != id)
            .map(|e| SubPage {
                id: e.id.clone(),
                title: e.title.clone(),
                icon: e.icon.clone(),
            })
            .collect();
        ed.update(cx, |e, cx| e.set_sub_pages(pages, cx));
        self.sync_links(cx);
    }

    /// A new page under `parent`, opened: in a folder (the folder's "+" →
    /// 文档), or 新建子文档 under a document or a document with children (#357),
    /// which puts a document without children in a folder of its name first.
    pub fn new_child(&mut self, parent: &str, window: &mut Window, cx: &mut Context<Self>) {
        let parent = self.store.key(parent);
        self.new_child_at(&parent, window, cx)
    }

    /// `new_child` under exactly this row.
    pub(crate) fn new_child_at(
        &mut self,
        parent: &EntryKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.tab_refuses(cx) {
            return;
        }
        let Some(e) = self.entry_at(parent) else {
            return;
        };
        let plain_folder = e.meta.folder.is_some() && e.note.is_none();
        if !plain_folder && !self.takes_children_at(parent) {
            return;
        }
        // In a folder it is a new note like any other.
        if plain_folder {
            self.store.choose(parent);
            return self.create_doc(Some(parent.id().to_string()), window, cx);
        }
        let p = parent.clone();
        if !self.save_before(cx, move |w, window, cx| w.new_child_at(&p, window, cx)) {
            return;
        }
        let file_before = self.store.track_file_changes();
        let made = self
            .store
            .create_child(parent, &crate::model::Document::default());
        match made {
            Ok(id) => {
                let made = EntryKey::new(parent.folder(), &id);
                self.entries.set(self.store.list());
                self.sort();
                if let Some(folder) = self.entry_at(&made).and_then(|e| e.meta.parent.clone()) {
                    self.expanded
                        .insert(EntryKey::new(parent.folder(), &folder));
                    self.reveal_in_tree(&folder);
                }
                self.open_entry(&made, window, cx);
                if let Some(ed) = &self.editor {
                    let f = ed.read(cx).focus.clone();
                    window.focus(&f, cx);
                }
            }
            Err(e) => self.create_failed(&e, cx),
        }
        self.remember_files(
            file_before,
            crate::settings::tr("新建子文档", "New child note"),
        );
        cx.notify();
    }

    pub(crate) fn open_move(
        &mut self,
        ids: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let rows = ids.iter().map(|id| self.store.key(id)).collect();
        self.open_move_rows(rows, window, cx)
    }

    pub(crate) fn open_move_rows(
        &mut self,
        rows: Vec<EntryKey>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.row_menu = None;
        let rows: Vec<EntryKey> = rows.iter().map(|k| self.row_of_key(k)).collect();
        let search = cx.new(|cx| {
            let mut f = TextField::new(
                crate::settings::tr("搜索目标位置", "Search destinations"),
                cx,
            );
            f.placeholder_color = Theme::text_placeholder();
            f
        });
        let subs =
            vec![
                cx.subscribe_in(&search, window, |w, _, ev: &TextFieldEvent, window, cx| {
                    if let TextFieldEvent::Cancel = ev {
                        w.close_move(window, cx);
                    }
                    cx.notify();
                }),
            ];
        window.focus(&search.focus_handle(cx), cx);
        // the top-level folder the pages are from starts open, as its tree was under 我的文档
        let expanded = self
            .move_source(&rows)
            .map(|k| EntryKey::new(&k, &crate::shared_store::top_row(&k)))
            .into_iter()
            .collect();
        self.move_dlg = Some(MoveDialog {
            rows,
            target: None,
            expanded,
            search,
            scroll: ScrollHandle::new(),
            _subs: subs,
            cache: Default::default(),
        });
        cx.notify();
    }

    /// Item 37: the Move dialog's New folder: make a folder (in the chosen
    /// destination, else at the top level), keep the dialog open, and choose
    /// the new folder as the destination.
    pub(crate) fn move_new_folder(&mut self, cx: &mut Context<Self>) {
        if self.tab_refuses(cx) {
            return;
        }
        let Some(parent) = self.move_dlg.as_ref().map(|d| d.target.clone().flatten()) else {
            return;
        };
        let file_before = self.store.track_file_changes();
        let mut store = match &parent {
            Some(key) => self.store.at(key),
            None => self.store.clone(),
        };
        match store.create_folder(
            crate::settings::tr("未命名文件夹", "Untitled folder"),
            parent
                .as_ref()
                .map(EntryKey::id)
                .map(|p| store.key(p))
                .as_ref(),
        ) {
            Ok(id) => {
                let folder = parent.as_ref().map_or_else(
                    || self.store.top_of(&id).unwrap_or_default(),
                    |p| p.folder().to_string(),
                );
                self.entries.set(self.store.list());
                self.sort();
                if let Some(p) = &parent {
                    self.expanded.insert(p.clone());
                }
                if let Some(d) = self.move_dlg.as_mut() {
                    if let Some(p) = &parent {
                        d.expanded.insert(p.clone());
                    }
                    d.target = Some(Some(EntryKey::new(&folder, &id)));
                }
            }
            Err(e) => self.show_toast_kind(crate::ui::ToastKind::Error, &e.to_string(), cx),
        }
        self.remember_files(file_before, crate::settings::tr("新建文件夹", "New folder"));
        cx.notify();
    }

    fn close_move(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.move_dlg = None;
        // The keys back to the window, not the page: ⌘Z right away undoes the move (`capture_file_history`).
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// `move_keys` by id, of the notes this window means by them.
    #[cfg(test)]
    pub(crate) fn move_docs(
        &mut self,
        ids: &[String],
        target: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let rows: Vec<EntryKey> = ids.iter().map(|id| self.store.key(id)).collect();
        let target = target.map(|t| self.store.key(&t));
        self.move_keys(&rows, target, cx)
    }

    /// 移动到: hang each page under `target` (`None`: top level), skipping
    /// moves into its own subtree.
    /// Shown at once and written off the window's thread, as a drop in the
    /// sidebar is (`tree_writes.rs`): moving a folder rewrites the links across
    /// its edge. One that fails goes back where it was, with a toast saying why.
    pub(crate) fn move_keys(
        &mut self,
        rows: &[EntryKey],
        target: Option<EntryKey>,
        cx: &mut Context<Self>,
    ) {
        if self.tab_refuses(cx) {
            return;
        }
        use crate::tree_writes::{PendingMove, TreeWrite};
        let rows: Vec<EntryKey> = rows.iter().map(|k| self.row_of_key(k)).collect();
        // 上层优先: what a moved folder holds goes with it, not out of it.
        let all = self.subtrees(&rows);
        let picked: Vec<&EntryKey> = all
            .iter()
            .filter(|(_, root)| root.is_none())
            .map(|(k, _)| k)
            .collect();
        let inside = |row: &EntryKey, t: &EntryKey| {
            t == row
                || all.iter().any(|(k, root)| {
                    k == t && k.folder() == row.folder() && root.as_deref() == Some(row.id())
                })
        };
        let moved: Vec<EntryKey> = picked
            .iter()
            .filter(|row| !target.as_ref().is_some_and(|t| inside(row, t)))
            .map(|row| (*row).clone())
            .collect();
        if moved.is_empty() {
            // The dialog hides the picked folders; this is its safety net.
            if !picked.is_empty() {
                self.show_toast_kind(
                    crate::ui::ToastKind::Error,
                    crate::settings::tr(
                        "请选所选文件夹以外的位置",
                        "Pick a place outside the selected folders",
                    ),
                    cx,
                );
            }
            return;
        }
        let file_before = self.entries.to_vec();
        let mut moves: Vec<PendingMove> = moved
            .iter()
            .map(|row| PendingMove {
                id: row.id().to_string(),
                top: Some(row.folder().to_string()),
                parent: target.as_ref().map(|t| t.id().to_string()),
                into: target.as_ref().map(|t| t.folder().to_string()),
                before: None,
                history: 0,
                joined: moved.len() > 1,
            })
            .collect();
        let beside = moves.iter().any(|m| self.takes_new_id(m));
        for m in &moves {
            self.apply_tree_move(m);
        }
        // One step of the file history for all of them.
        let history =
            self.remember_tree_move(file_before, crate::settings::tr("移动", "Move"), beside);
        for mut m in moves.drain(..) {
            m.history = history;
            self.queue_tree_write(TreeWrite::Move(m), cx);
        }
        if let Some(t) = &target {
            self.expanded.insert(t.clone());
            self.reveal_in_tree(t.id());
        }
        self.sync_sub_pages(cx);
        self.sort();
        // No success toast here: the writes land off this thread, and a
        // failure gets the one message (`move_refused`). An optimistic Moved
        // underneath it said the opposite of what then happened.
        cx.notify();
    }

    /// The Move dialog's rows: the sidebar's order and folders (the library's folder order, with its hidden
    /// folders left out), so the two lists agree.
    pub(crate) fn move_rows<'a>(
        &self,
        tree: &Tree<'a>,
        expanded: &HashSet<EntryKey>,
    ) -> Vec<(&'a Entry, usize)> {
        let rows = tree.rows(|e| expanded.contains(&e.key()));
        match self.shell.order() {
            Some(order) if !order.is_empty() => {
                crate::delu_shell::reorder(rows, order, self.shell.listed(), &self.show_all_folders)
            }
            _ => rows,
        }
    }

    /// The top-level folder the pages `rows` are all in; `None` when they are in several.
    pub(crate) fn move_source(&self, rows: &[EntryKey]) -> Option<String> {
        one_top(rows.iter().map(|k| Some(k.folder().to_string())))
    }

    /// The 移动到 dialog: where the pages are from on the left, the top-level folders' trees
    /// on the right (no 我的文档 above them: each top-level folder is a place of its own).
    /// Delupad selection fills, a 30pt search field, the modal buttons.
    /// Builds the dialog's cache for the current entries generation and
    /// expanded set (A13-05): one tree build per change, not per frame.
    fn build_move_cache(&self, dlg: &MoveDialog, generation: u64) -> MoveCache {
        let tree = Tree::new(&self.entries);
        let hidden: HashSet<EntryKey> = self
            .subtrees(&dlg.rows)
            .into_iter()
            .map(|(k, _)| k)
            .collect();
        let by_name: HashMap<(&str, &str), usize> = self
            .entries
            .iter()
            .enumerate()
            .map(|(i, e)| ((e.top.as_str(), e.id.as_str()), i))
            .collect();
        let rows = self
            .move_rows(&tree, &dlg.expanded)
            .into_iter()
            .filter_map(|(e, depth)| {
                let ix = by_name.get(&(e.top.as_str(), e.id.as_str()));
                ix.map(|&ix| (ix, depth))
            })
            .collect();
        let has_kids: HashSet<EntryKey> = self
            .entries
            .iter()
            .filter(|e| {
                tree.children_of(e)
                    .iter()
                    .any(|c| !hidden.contains(&c.key()))
            })
            .map(Entry::key)
            .collect();
        let lowered = self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, e)| e.meta.folder.is_some())
            .map(|(i, e)| (i, display_title(&e.title).to_lowercase()))
            .collect();
        MoveCache {
            generation,
            expanded: dlg.expanded.clone(),
            hidden,
            has_kids,
            rows,
            lowered,
        }
    }

    pub(crate) fn render_move_dialog(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let generation = self.entries.generation();
        {
            let dlg = self.move_dlg.as_ref()?;
            let mut cache = dlg.cache.borrow_mut();
            if cache
                .as_ref()
                .is_none_or(|c| c.generation != generation || c.expanded != dlg.expanded)
            {
                *cache = Some(self.build_move_cache(dlg, generation));
            }
        }
        let dlg = self.move_dlg.as_ref()?;
        let cache = dlg.cache.borrow();
        let cache = cache.as_ref()?;
        let from = self.move_source(&dlg.rows).map(|k| self.folder_name(&k));
        let hidden = &cache.hidden;
        let q = dlg.search.read(cx).text.trim().to_lowercase();
        let border = crate::design::color::border();
        // On a phone the dialog is one column (search and source on top, the tree
        // below) with 48 px targets; the two-column desktop anatomy cannot fit
        // 360 px (sanity P10). The card itself is clamped by `Dialog` (F16).
        let compact = crate::delu_mobile::metrics::current() == crate::delu_mobile::Layout::Compact;
        let touch = crate::delu_mobile::touch_targets();
        let row_h = match (touch, compact) {
            (_, true) => 48.,
            (true, false) => 44.,
            (false, false) => 30.,
        };
        let (vw, vh) = crate::delu_mobile::env(cx).size;
        let body_h = (vh - 280.).clamp(260., 512.);

        let search = Field::new("move-search")
            .sized(FieldSize::Sm)
            .when(compact, |d| d.h(px(48.)))
            .mt(px(12.))
            .mx(px(8.))
            .mb(px(10.))
            .child(crate::design::icon(
                "search",
                16.,
                crate::design::color::muted_foreground(),
            ))
            .child(div().flex_1().min_w_0().flex().child(dlg.search.clone()));
        // The location column reads like a sidebar: a grey surface and
        // a calm pill for the selected location.
        let left = div()
            .w(px(240.))
            .when(compact, |d| d.w_full())
            .flex_none()
            .flex()
            .flex_col()
            .bg(Theme::bg_overlay())
            .rounded_l(px(9.))
            // Item 37: no source pill here: the dialog title already says
            // "Move from X to", and the pill listed the source folder a second
            // time beside its own row in the tree.
            .child(search);

        let row = |key: String, selected: bool| {
            div()
                .id(SharedString::from(key.clone()))
                .debug_selector(move || key.clone())
                .h(px(row_h))
                .mb(px(2.))
                .pr(px(5.))
                .flex()
                .items_center()
                .rounded(px(ROW_RADIUS))
                .cursor_default()
                .when(selected, |d| d.bg(Theme::fill_hover_strong()))
                .when(!selected, |d| d.hover(|s| s.bg(Theme::fill_hover())))
        };
        let title = |t: String| {
            div()
                .ml(px(9.))
                .flex_1()
                .min_w_0()
                .text_size(px(theme::ui_font()))
                .line_height(px(theme::ui_font() + 7.))
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .child(ui_text(t))
        };
        let page_icon = |e: &Entry| match &e.icon {
            _ if e.meta.folder.is_some() && e.note.is_none() => {
                icon("folder", 16., Theme::icon()).into_any_element()
            }
            Some(em) => div()
                .size(px(16.))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(14.))
                .child(em.clone())
                .into_any_element(),
            None => icon(crate::search::file_glyph(&e.meta), 16., Theme::icon()).into_any_element(),
        };
        // rows 8 from the side: while the tree scrolls it makes room for the shared scrollbar's lane
        let mut list = crate::design::scroll::make_room(
            div()
                .id("move-tree")
                .flex_1()
                .min_w_0()
                .px(px(8.))
                .py(px(12.))
                .overflow_y_scroll()
                .track_scroll(&dlg.scroll),
            "move-tree",
            8.,
        );
        if q.is_empty() {
            // The top-level folders' rows (`top_row`) are the tree's first level.
            for &(ix, depth) in &cache.rows {
                let Some(e) = self.entries.get(ix) else {
                    continue;
                };
                if hidden.contains(&e.key()) || e.meta.folder.is_none() {
                    continue;
                }
                let kids = cache.has_kids.contains(&e.key());
                let open = dlg.expanded.contains(&e.key());
                let (pick, toggle) = (e.key(), e.key());
                let tag = self.row_tag(&e.top, &e.id);
                list = list.child(
                    row(format!("move-{tag}"), dlg.target == Some(Some(e.key())))
                        .pl(px(16. + 20. * depth as f32))
                        .child(
                            div()
                                .id(SharedString::from(format!("move-arrow-{tag}")))
                                .size(px(match (touch, compact) {
                                    (_, true) => 48.,
                                    (true, false) => 44.,
                                    (false, false) => 20.,
                                }))
                                .when(touch || compact, |d| {
                                    d.flex().items_center().justify_center()
                                })
                                .when(!touch && !compact, |d| d.p(px(5.)))
                                .mr(px(8.))
                                .flex_none()
                                .rounded(px(5.))
                                .when(kids, |d| {
                                    d.aria_label(format!(
                                        "{} {}",
                                        if open { "Fold" } else { "Unfold" },
                                        display_title(&e.title)
                                    ))
                                    .hover(|s| s.bg(Theme::fill_hover_strong()))
                                    .child(icon("tree-triangle", 10., Theme::icon_muted()).when(
                                        open,
                                        |s| {
                                            s.with_transformation(Transformation::rotate(radians(
                                                std::f32::consts::FRAC_PI_2,
                                            )))
                                        },
                                    ))
                                    .on_click(cx.listener(
                                        move |w, _, _, cx| {
                                            cx.stop_propagation();
                                            if let Some(d) = w.move_dlg.as_mut()
                                                && !d.expanded.remove(&toggle)
                                            {
                                                d.expanded.insert(toggle.clone());
                                            }
                                            cx.notify();
                                        },
                                    ))
                                }),
                        )
                        .child(page_icon(e))
                        .child(title(display_title(&e.title)))
                        .relative()
                        .children(crate::devtools::anchor_probe(format!(
                            "move:{}",
                            display_title(&e.title)
                        )))
                        .on_click(cx.listener(move |w, _, _, cx| {
                            if let Some(d) = w.move_dlg.as_mut() {
                                d.target = Some(Some(pick.clone()));
                            }
                            cx.notify();
                        })),
                );
            }
        } else {
            let hits: Vec<&Entry> = cache
                .lowered
                .iter()
                .filter(|(_, lower)| lower.contains(&q))
                .filter_map(|&(ix, _)| self.entries.get(ix))
                .filter(|e| !hidden.contains(&e.key()))
                .collect();
            if hits.is_empty() {
                list = list.child(
                    div()
                        .pt(px(80.))
                        .flex()
                        .justify_center()
                        .text_size(px(theme::ui_font()))
                        .text_color(Theme::text_caption())
                        .child(crate::settings::text("无搜索结果")),
                );
            }
            for e in hits {
                let pick = e.key();
                list = list.child(
                    row(
                        format!("move-hit-{}", self.row_tag(&e.top, &e.id)),
                        dlg.target == Some(Some(e.key())),
                    )
                    .pl(px(16.))
                    .child(page_icon(e))
                    .child(title(display_title(&e.title)))
                    .relative()
                    .children(crate::devtools::anchor_probe(format!(
                        "move:{}",
                        display_title(&e.title)
                    )))
                    .on_click(cx.listener(move |w, _, _, cx| {
                        if let Some(d) = w.move_dlg.as_mut() {
                            d.target = Some(Some(pick.clone()));
                        }
                        cx.notify();
                    })),
                );
            }
        }

        let ready = dlg.target.is_some();
        // 确定 waits for a target.
        let ok = Button::primary("move-ok")
            .label(crate::settings::text("确定"))
            .when(compact, |d| d.h(px(48.)))
            .disabled(!ready)
            .debug_name("move-ok")
            .relative()
            .children(crate::devtools::anchor_probe("move-ok"));
        let body = if compact {
            div()
                .h(px(body_h))
                .flex()
                .flex_col()
                .border_1()
                .border_color(border)
                .rounded(px(crate::design::geo().button_r))
                .overflow_hidden()
                .child(left)
                .child(Separator::new())
                .child(list.child(crate::design::scroll::bar(
                    "move-tree",
                    &dlg.scroll,
                    crate::design::geo().button_r,
                )))
        } else {
            div()
                .h(px(512.))
                .flex()
                .border_1()
                .border_color(border)
                .rounded(px(crate::design::geo().button_r))
                .overflow_hidden()
                .child(left)
                .child(Separator::new().vertical())
                .child(list.child(crate::design::scroll::bar(
                    "move-tree",
                    &dlg.scroll,
                    crate::design::geo().button_r,
                )))
        };
        let dialog = Dialog::new("move-dialog")
            .relative()
            .w(px(if compact { (vw - 24.).max(240.) } else { 828. }))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .title(match &from {
                Some(name) => crate::localized_format!("从「{}」移动到", "Move from {} to", name),
                None => crate::settings::text("移动到…").to_string(),
            })
            .closable(cx.listener(|w, _, window, cx| w.close_move(window, cx)))
            .child(body)
            .footer(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        // Item 37: a folder can be made here, then chosen as the
                        // destination without leaving the dialog.
                        Button::ghost("move-new-folder")
                            .label(crate::settings::tr("新建文件夹", "New folder"))
                            .when(compact, |d| d.h(px(48.)))
                            .debug_name("move-new-folder")
                            .on_click(cx.listener(|w, _, _, cx| w.move_new_folder(cx))),
                    )
                    .child(
                        Button::outline("move-cancel")
                            .label(crate::settings::text("取消"))
                            .when(compact, |d| d.h(px(48.)))
                            .debug_name("move-cancel")
                            .on_click(cx.listener(|w, _, window, cx| w.close_move(window, cx))),
                    )
                    .child(ok.on_click(cx.listener(|w, _, window, cx| {
                        let Some(d) = w.move_dlg.as_ref() else { return };
                        let Some(target) = d.target.clone() else {
                            return;
                        };
                        let rows = d.rows.clone();
                        w.batch = None;
                        w.move_keys(&rows, target, cx);
                        w.close_move(window, cx);
                    }))),
            );
        Some(
            deferred(
                scrim()
                    .id("move-mask")
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|w, _, window, cx| w.close_move(window, cx)),
                    )
                    .child(dialog),
            )
            .with_priority(3)
            .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::Tree;

    #[test]
    fn move_source_is_one_top_folder() {
        let k = |v: &[Option<&str>]| super::one_top(v.iter().map(|k| k.map(str::to_string)));
        assert_eq!(k(&[Some("a"), Some("a")]).as_deref(), Some("a"));
        // from several top-level folders, or one not known: the title names none
        assert_eq!(k(&[Some("a"), Some("b")]), None);
        assert_eq!(k(&[Some("a"), None]), None);
        assert_eq!(k(&[None]), None);
        assert_eq!(k(&[]), None);
    }

    #[test]
    fn move_title_names_the_folder() {
        let t = crate::localized_format!("从「{}」移动到", "Move from {} to", "Obsidian Vault");
        assert_eq!(t, "Move from Obsidian Vault to");
        assert_eq!(crate::settings::text("移动到…"), "Move to…");
    }
    use crate::folder_page::{Order, PageSort, SortDir};
    use crate::store::Entry;
    use crate::store::Meta;
    use std::collections::{HashMap, HashSet};

    // The tree as it was built before #big-library-perf, to hold the faster one to.
    impl<'a> Tree<'a> {
        fn old(entries: &'a [Entry], order: Option<crate::folder_page::Order>) -> Self {
            let ids: HashSet<&str> = entries
                .iter()
                .filter(|e| e.meta.folder.is_some())
                .map(|e| e.id.as_str())
                .collect();
            let parent = |e: &'a Entry| {
                e.meta
                    .parent
                    .as_deref()
                    .filter(|p| ids.contains(p) && *p != e.id)
            };
            let notes: HashMap<&str, &str> = entries
                .iter()
                .filter_map(|e| Some((e.id.as_str(), e.note.as_deref()?)))
                .collect();
            let is_note: HashSet<&str> = notes.values().copied().collect();
            let mut roots: Vec<&Entry> = vec![];
            let mut kids: HashMap<&str, Vec<&Entry>> = HashMap::new();
            // 本机文件 are not in 我的文档: the sidebar lists them on their own.
            for e in entries
                .iter()
                .filter(|e| !e.meta.local() && !is_note.contains(e.id.as_str()))
            {
                match parent(e) {
                    Some(p) => kids.entry(p).or_default().push(e),
                    None => roots.push(e),
                }
            }
            // Lift pages unreachable from the top level (cycles).
            let mut seen: HashSet<&str> = HashSet::new();
            let mut stack: Vec<&str> = roots.iter().map(|e| e.id.as_str()).collect();
            while let Some(id) = stack.pop() {
                if seen.insert(id) {
                    stack.extend(
                        kids.get(id)
                            .map_or(vec![], |v| v.iter().map(|e| e.id.as_str()).collect()),
                    );
                }
            }
            for e in entries
                .iter()
                .filter(|e| !e.meta.local() && !is_note.contains(e.id.as_str()))
            {
                if !seen.contains(e.id.as_str()) {
                    seen.insert(&e.id);
                    if let Some(v) = parent(e).and_then(|p| kids.get_mut(p)) {
                        v.retain(|x| x.id != e.id);
                    }
                    roots.push(e);
                }
            }
            // `Meta::place`, then the id: the list is re-read often (each time the
            // window comes back) and must come out the same every time.
            let place =
                |a: &Entry, b: &Entry| (a.meta.place(), &a.id).cmp(&(b.meta.place(), &b.id));
            // `sort_by` hands out `&&Entry`; the comparisons take `&Entry`.
            let cmp = |a: &&Entry, b: &&Entry| match order {
                Some(o) => o.cmp(a, b),
                None => place(a, b),
            };
            roots.sort_by(cmp);
            for v in kids.values_mut() {
                v.sort_by(cmp);
            }
            let kids = kids.into_iter().map(|(k, v)| (("", k), v)).collect();
            let notes = notes.into_iter().map(|(k, n)| (("", k), n)).collect();
            Tree { roots, kids, notes }
        }
    }

    fn entry(id: String, folder: bool, parent: Option<String>, place: u64) -> Entry {
        let meta = Meta {
            folder: folder.then(|| id.clone()),
            parent,
            top_order: Some(place % 7),
            modified: place,
            created: place / 3,
            ..Meta::default()
        };
        Entry {
            id,
            meta,
            title: format!("t{}", place % 5),
            icon: None,
            body: "".into(),
            reminders: vec![],
            links: vec![],
            note: None,
            top: String::new(),
        }
    }

    fn shape<'a>(
        t: &Tree<'a>,
        entries: &[Entry],
    ) -> (Vec<(String, usize)>, Vec<(String, Vec<String>)>) {
        let rows = t
            .rows(|_| true)
            .into_iter()
            .map(|(e, d)| (e.id.clone(), d))
            .collect();
        let kids = entries
            .iter()
            .map(|e| {
                (
                    e.id.clone(),
                    t.children(Some(&e.id))
                        .iter()
                        .map(|c| c.id.clone())
                        .collect(),
                )
            })
            .collect();
        (rows, kids)
    }

    /// 批量管理 with folders: a page inside a picked folder is not acted on
    /// twice (上层优先); 删除 counts the documents the picked folders hold; a
    /// folder's subtree is where 移动到 must not put it.
    #[test]
    fn picked_folders_take_what_they_hold() {
        let e = |id: &str, folder: bool, parent: Option<&str>| {
            entry(id.into(), folder, parent.map(str::to_string), 0)
        };
        // a/{x, b/{y, n(正文 of b), c/{}}}, z
        let mut entries = vec![
            e("a", true, None),
            e("x", false, Some("a")),
            e("b", true, Some("a")),
            e("y", false, Some("b")),
            e("n", false, Some("b")),
            e("c", true, Some("b")),
            e("z", false, None),
        ];
        entries[2].note = Some("n".into());
        let t = Tree::new(&entries);
        let ids = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            t.outermost(&ids(&["y", "a", "z", "b", "a"])),
            ids(&["a", "z"])
        );
        assert_eq!(
            t.outermost(&ids(&["n", "b"])),
            ids(&["b"]),
            "a 正文 is its folder's"
        );
        // x, b (a document with children), y; not the empty folder c, nor the rows themselves.
        assert_eq!(t.docs_inside(&ids(&["a", "y"])), 3);
        assert_eq!(t.docs_inside(&ids(&["b"])), 1);
        assert_eq!(t.docs_inside(&ids(&["c", "z"])), 0);
        assert!(
            t.subtree("a").contains(&"c".to_string()) && !t.subtree("b").contains(&"a".to_string())
        );
    }

    /// #479: in every sort (each field, both directions, folders first or not, a visit held),
    /// a folder's page lists its level in the order the sidebar shows it.
    #[test]
    fn folder_page_and_sidebar_agree() {
        let mut seed = 11u64;
        let mut next = |n: u64| {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (seed >> 33) % n
        };
        let fields = [
            PageSort::Manual,
            PageSort::Visited,
            PageSort::Modified,
            PageSort::Created,
            PageSort::Title,
        ];
        for round in 0..200 {
            let n = 1 + next(40) as usize;
            let mut entries: Vec<Entry> = (0..n)
                .map(|i| {
                    let parent = if i > 0 && next(2) == 0 {
                        Some(format!("e{}", next(i as u64)))
                    } else {
                        None
                    };
                    let mut e = entry(format!("e{i}"), next(3) == 0, parent, next(9));
                    e.meta.opened = next(4) * next(30);
                    e
                })
                .collect();
            // Only folders take children: a page under a page sits at the top level in both.
            let folders: HashSet<String> = entries
                .iter()
                .filter(|e| e.meta.folder.is_some())
                .map(|e| e.id.clone())
                .collect();
            for e in &mut entries {
                if e.meta.parent.as_ref().is_some_and(|p| !folders.contains(p)) {
                    e.meta.parent = None;
                }
            }
            if n > 2 {
                crate::folder_page::hold(&entries[next(n as u64) as usize]);
            }
            for field in fields {
                for dir in [SortDir::Asc, SortDir::Desc] {
                    for folders_first in [false, true] {
                        let order = Order {
                            field,
                            dir,
                            folders_first,
                        };
                        let tree = Tree::with_order(&entries, Some(order));
                        for level in
                            std::iter::once(None).chain(folders.iter().map(|f| Some(f.as_str())))
                        {
                            let side: Vec<&str> =
                                tree.children(level).iter().map(|e| e.id.as_str()).collect();
                            let page: Vec<String> =
                                crate::folder_page::level_of(&entries, level, order)
                                    .into_iter()
                                    .map(|e| e.id)
                                    .collect();
                            assert_eq!(side, page, "round {round}, {order:?}, level {level:?}");
                        }
                    }
                }
            }
            crate::folder_page::release_visits(None);
        }
    }

    /// Same rows, depths and children as the old build, on random libraries
    /// with cycles, pages that are their own parent, 本机文件 and folders' 正文.
    #[test]
    fn same_tree_as_before() {
        let mut seed = 7u64;
        let mut next = |n: u64| {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (seed >> 33) % n
        };
        let orders = [
            None,
            Some(Order {
                field: PageSort::Title,
                dir: SortDir::Asc,
                folders_first: true,
            }),
            Some(Order {
                field: PageSort::Kind,
                dir: SortDir::Desc,
                folders_first: false,
            }),
            Some(Order {
                field: PageSort::Modified,
                dir: SortDir::Desc,
                folders_first: false,
            }),
        ];
        for round in 0..300 {
            let n = 1 + next(60) as usize;
            let mut entries: Vec<Entry> = (0..n)
                .map(|i| {
                    let parent = match next(5) {
                        0 | 1 => None,
                        2 => Some(format!("e{}", next(n as u64 + 3))),
                        _ => Some(format!("e{}", next(n as u64))),
                    };
                    entry(format!("e{i}"), next(3) == 0, parent, next(40))
                })
                .collect();
            for _ in 0..next(3) {
                let i = next(n as u64) as usize;
                entries[i].meta.path = Some("/x".into());
            }
            for _ in 0..next(3) {
                let (f, d) = (next(n as u64) as usize, next(n as u64) as usize);
                if entries[f].meta.folder.is_some() && f != d {
                    entries[f].note = Some(entries[d].id.clone());
                }
            }
            for order in orders {
                let (a, b) = (
                    Tree::with_order(&entries, order),
                    Tree::old(&entries, order),
                );
                assert_eq!(shape(&a, &entries), shape(&b, &entries), "round {round}");
            }
        }
    }
}
