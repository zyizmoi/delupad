use crate::{
    app::{View, Workspace},
    model::{BlockKind, Document},
    store::{Entry, EntryKey, FileDelta, FileState, Moved},
};
use gpui::*;
use std::collections::{HashMap, HashSet, VecDeque};

#[derive(Clone)]
struct Record {
    token: u64,
    label: &'static str,
    changes: Vec<FileDelta>,
    entries: Vec<(Option<Entry>, Option<Entry>)>,
    /// Pages this step moved into another top-level folder: undone by moving them back (`Store::move_across`).
    across: Vec<Across>,
    /// Top-level folders this step took off the sidebar with their folder (deleted through the one
    /// holding them): back on it when undone, off again when redone.
    tops: Vec<delu_doc::top_folders::TopFolderEntry>,
    /// Places only, no file touched: 置顶's (id, `pin_order` before, after) and the top-level folders'
    /// order (keys before, after), dragged by hand.
    places: Places,
}

#[derive(Clone, Default)]
pub(crate) struct Places {
    pub pins: Vec<(String, Option<String>, Option<String>)>,
    pub tops: Option<(Vec<String>, Vec<String>)>,
}

/// A change as the window's rows have it, at a top-level folder's top level (under its row), not as its library does.
fn rows_only(c: &FileDelta) -> bool {
    [&c.before, &c.after].into_iter().flatten().any(|s| {
        s.parent
            .as_deref()
            .is_some_and(|p| crate::shared_store::top_of_row(p).is_some())
    })
}

/// Each write of a 移动到 of several counts a page's place without the pages that left before it.
/// `rows` has the place from before any did, which is where Undo puts it back.
fn first_place(wrote: &mut FileDelta, rows: &FileDelta) {
    let (Some(was), Some(shown)) = (&mut wrote.before, &rows.before) else {
        return;
    };
    // a top-level folder's row stands for its top level
    let folder = shown
        .parent
        .as_deref()
        .filter(|p| crate::shared_store::top_of_row(p).is_none());
    if was.parent.as_deref() != folder {
        return;
    }
    if folder.is_some() {
        was.order = shown.order;
    } else if was.top_order.is_some() {
        was.top_order = shown.top_order;
    }
}

/// A page (or folder) moved from top-level folder `from` to `to`, with its place in each as that library has it.
#[derive(Clone)]
struct Across {
    id: String,
    from: String,
    to: String,
    before: FileState,
    after: FileState,
    /// The ids and name the last move gave: what undoing it gives back.
    moved: Moved,
}
/// Whether `c` is a change of `e`: its id, in its top-level folder.
fn is_of(c: &FileDelta, e: &Entry) -> bool {
    e.id == c.id && e.top == c.top
}

/// The rows of a move by name: their id, with their folder too for an id two of them have.
fn by_name(rows: Vec<Entry>, twice: &HashSet<String>) -> HashMap<(Option<String>, String), Entry> {
    rows.into_iter()
        .map(|e| {
            let folder = twice.contains(&e.id).then(|| e.top.clone());
            ((folder, e.id.clone()), e)
        })
        .collect()
}

/// What the writers of a folder undo or redo hand back: how it went, each library listed, and
/// which moves between folders were made (by their place in the record).
type FileHistoryDone = (
    anyhow::Result<()>,
    Vec<(String, u64, crate::store::Store, Vec<Entry>)>,
    Vec<(usize, Moved)>,
);

#[derive(Default)]
pub(crate) struct FileHistory {
    undo: Vec<Record>,
    redo: Vec<Record>,
    next: u64,
    pub busy: bool,
    requests: VecDeque<bool>,
}
#[cfg(test)]
impl FileHistory {
    /// The name of the folders' next undo step.
    pub(crate) fn next_undo(&self) -> Option<&'static str> {
        self.undo.last().map(|r| r.label)
    }
}
impl Workspace {
    pub(crate) fn remember_files(
        &mut self,
        journal: crate::store::FileChanges,
        label: &'static str,
    ) -> u64 {
        self.remember_file_changes(journal.take(), label)
    }

    /// `remember_files` for changes written by a background store (导入文件夹).
    pub(crate) fn remember_file_changes(
        &mut self,
        changes: Vec<FileDelta>,
        label: &'static str,
    ) -> u64 {
        let entries = self.file_record_entries(&changes);
        self.push_file_record(changes, entries, label)
    }

    fn file_record_entries(&self, changes: &[FileDelta]) -> Vec<(Option<Entry>, Option<Entry>)> {
        changes
            .iter()
            .map(|c| {
                let entry = self.entries.iter().find(|e| is_of(c, e)).cloned();
                let make = |state: &FileState| {
                    let mut e = entry.clone().unwrap_or_else(|| Entry {
                        id: c.id.clone(),
                        meta: Default::default(),
                        title: String::new(),
                        icon: None,
                        body: Default::default(),
                        reminders: vec![],
                        links: vec![],
                        note: None,
                        top: c.top.clone(),
                    });
                    e.title = state.title.clone();
                    e.meta.folder = state.folder.then(|| state.title.clone());
                    e.meta.parent = state.parent.clone();
                    e.meta.order = state.order;
                    e.meta.top_order = state.top_order;
                    e
                };
                (c.before.as_ref().map(make), c.after.as_ref().map(make))
            })
            .collect()
    }

    pub(crate) fn confirm_tree_history(&mut self, token: u64, changes: Vec<FileDelta>) {
        if changes.is_empty() {
            self.forget_file_change(token);
            return;
        }
        let entries = self.file_record_entries(&changes);
        if let Some(record) = self
            .file_history
            .undo
            .iter_mut()
            .chain(self.file_history.redo.iter_mut())
            .find(|r| r.token == token)
        {
            record.changes = changes;
            record.entries = entries;
        }
    }

    /// A 移动到 of several is all written. Its record keeps what the writes put on disk
    /// (`written`, and the moves between top-level folders that went), so Undo takes back those
    /// and leaves every other page where it is. `None`: a move was refused and another did not
    /// say what it did, and there is no Undo, for a wrong one is worse than none.
    pub(crate) fn keep_written_history(&mut self, token: u64, written: Option<Vec<FileDelta>>) {
        let Some(mut changes) = written else {
            return self.forget_file_change(token);
        };
        if let Some(record) = self
            .file_history
            .undo
            .iter()
            .chain(&self.file_history.redo)
            .find(|r| r.token == token)
        {
            for c in &mut changes {
                if let Some(rows) = record
                    .changes
                    .iter()
                    .find(|r| r.id == c.id && r.top == c.top)
                {
                    first_place(c, rows);
                }
            }
        }
        changes.retain(|c| c.before != c.after);
        let entries = self.file_record_entries(&changes);
        let Some(record) = self
            .file_history
            .undo
            .iter_mut()
            .chain(self.file_history.redo.iter_mut())
            .find(|r| r.token == token)
        else {
            return;
        };
        record.changes = changes;
        record.entries = entries;
        if record.changes.is_empty() && record.across.is_empty() {
            self.forget_file_change(token);
        }
    }

    /// `confirm_tree_history` for one of several moves under one record (移动到): what
    /// this one wrote replaces what the rows recorded for the same pages; the rest stands.
    pub(crate) fn join_tree_history(&mut self, token: u64, changes: Vec<FileDelta>) {
        let Some(mut merged) = self
            .file_history
            .undo
            .iter()
            .chain(self.file_history.redo.iter())
            .find(|r| r.token == token)
            .map(|r| r.changes.clone())
        else {
            return;
        };
        for delta in changes {
            match merged
                .iter_mut()
                .find(|c| c.id == delta.id && c.top == delta.top)
            {
                Some(c) => c.after = delta.after,
                None => merged.push(delta),
            }
        }
        let entries = self.file_record_entries(&merged);
        if let Some(record) = self
            .file_history
            .undo
            .iter_mut()
            .chain(self.file_history.redo.iter_mut())
            .find(|r| r.token == token)
        {
            record.changes = merged;
            record.entries = entries;
        }
    }

    /// A move into another top-level folder landed: what the target wrote (`changes`) stands for
    /// what the rows recorded. `id`'s own change becomes a move between the two (undone by
    /// moving it back); the target's pages numbered anew stay changes of that one.
    pub(crate) fn cross_tree_history(
        &mut self,
        token: u64,
        from: &str,
        to: &str,
        id: &str,
        moved: &Moved,
        changes: Vec<FileDelta>,
    ) {
        let Some(mut merged) = self
            .file_history
            .undo
            .iter()
            .chain(self.file_history.redo.iter())
            .find(|r| r.token == token)
            .map(|r| r.changes.clone())
        else {
            return;
        };
        let mut across = None;
        merged.retain(|c| c.id != id || (c.top != from && c.top != to));
        for delta in changes {
            if delta.id == moved.id() {
                if let (Some(before), Some(after)) = (delta.before, delta.after) {
                    across = Some(Across {
                        id: id.to_string(),
                        from: from.to_string(),
                        to: to.to_string(),
                        before,
                        after,
                        moved: moved.clone(),
                    });
                }
                continue;
            }
            match merged
                .iter_mut()
                .find(|c| c.id == delta.id && c.top == delta.top)
            {
                Some(c) if rows_only(c) => *c = delta,
                Some(c) => c.after = delta.after,
                None => merged.push(delta),
            }
        }
        // What only the rows recorded (a place under a top-level folder's row): the libraries wrote it, in their own terms, above.
        merged.retain(|c| c.before != c.after && !rows_only(c));
        let entries = self.file_record_entries(&merged);
        if let Some(record) = self
            .file_history
            .undo
            .iter_mut()
            .chain(self.file_history.redo.iter_mut())
            .find(|r| r.token == token)
        {
            record.changes = merged;
            record.entries = entries;
            if let Some(a) = across {
                record
                    .across
                    .retain(|x| (&x.id, &x.from) != (&a.id, &a.from));
                record.across.push(a);
            }
        }
    }

    /// `beside`: a move that will name something anew, so the rows show none of it yet and the
    /// record waits for what is written.
    pub(crate) fn remember_tree_move(
        &mut self,
        before: Vec<Entry>,
        label: &'static str,
        beside: bool,
    ) -> u64 {
        // Two folders can hold one id: such rows are told apart by their folder.
        let mut twice = HashSet::new();
        for rows in [before.as_slice(), &self.entries] {
            let mut seen = HashSet::new();
            twice.extend(
                rows.iter()
                    .filter(|e| !seen.insert(e.id.as_str()))
                    .map(|e| e.id.clone()),
            );
        }
        let old = by_name(before, &twice);
        let new = by_name(self.entries.to_vec(), &twice);
        let mut names: Vec<_> = old.keys().chain(new.keys()).cloned().collect();
        names.sort();
        names.dedup();
        let mut changes = vec![];
        let mut entries = vec![];
        for name in names {
            let (was, is) = (old.get(&name), new.get(&name));
            let a = was.map(FileState::of);
            let b = is.map(FileState::of);
            if a == b {
                continue;
            }
            let top = was.or(is).map(|e| e.top.clone()).unwrap_or_default();
            entries.push((was.cloned(), is.cloned()));
            changes.push(FileDelta {
                top,
                id: name.1,
                before: a,
                after: b,
            });
        }
        if beside && changes.is_empty() {
            return self.open_file_record(changes, entries, label);
        }
        self.push_file_record(changes, entries, label)
    }

    /// 重命名 shown before it is written (`rename_ahead`): the record as the rows have it,
    /// replaced by what was written once it lands (`confirm_tree_history`).
    pub(crate) fn remember_title(
        &mut self,
        old: Entry,
        new: Option<Entry>,
        label: &'static str,
    ) -> u64 {
        let change = FileDelta {
            top: old.top.clone(),
            id: old.id.clone(),
            before: Some(FileState::of(&old)),
            after: new.as_ref().map(FileState::of),
        };
        self.push_file_record(vec![change], vec![(Some(old), new)], label)
    }

    fn push_file_record(
        &mut self,
        changes: Vec<FileDelta>,
        entries: Vec<(Option<Entry>, Option<Entry>)>,
        label: &'static str,
    ) -> u64 {
        if changes.is_empty() {
            return 0;
        }
        self.open_file_record(changes, entries, label)
    }

    /// `push_file_record` whatever `changes` holds.
    fn open_file_record(
        &mut self,
        changes: Vec<FileDelta>,
        entries: Vec<(Option<Entry>, Option<Entry>)>,
        label: &'static str,
    ) -> u64 {
        self.file_history.next += 1;
        let token = self.file_history.next;
        self.file_history.undo.push(Record {
            token,
            label,
            changes,
            entries,
            across: vec![],
            tops: vec![],
            places: Places::default(),
        });
        if self.file_history.undo.len() > 100 {
            self.file_history.undo.remove(0);
        }
        self.file_history.redo.clear();
        token
    }

    /// `Places` back (undo) or again (redo): a pin no longer pinned stays as it is.
    fn apply_places(
        &mut self,
        p: &Places,
        redo: bool,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        let mut result = Ok(());
        for (id, before, after) in &p.pins {
            let key = if redo { after } else { before };
            let Some(e) = self
                .entries
                .edit()
                .iter_mut()
                .find(|e| &e.id == id && e.meta.pinned)
            else {
                continue;
            };
            e.meta.pin_order = key.clone();
            if let Err(err) = self.store.set_pin(&self.store.key(id), Some(key.clone())) {
                result = Err(err);
            }
        }
        if let Some((before, after)) = &p.tops {
            if let Err(err) = self.store.arrange_tops(if redo { after } else { before }) {
                result = Err(err);
            }
            self.tops_changed(cx);
        }
        result
    }

    /// Step `token` also took top-level folders `tops` off the sidebar (`delete_rows`).
    pub(crate) fn file_change_took_tops(
        &mut self,
        token: u64,
        tops: Vec<delu_doc::top_folders::TopFolderEntry>,
    ) {
        if let Some(r) = self.file_history.undo.iter_mut().find(|r| r.token == token) {
            r.tops = tops;
        }
    }

    pub(crate) fn forget_file_change(&mut self, token: u64) {
        self.file_history.undo.retain(|r| r.token != token);
        self.file_history.redo.retain(|r| r.token != token);
    }

    /// Where ⌘Z / ⌘⇧Z go right now: the folders' history, the open
    /// document's own (routed from the margin, which counts with the
    /// page), or down the focused path (the editor's own binding, a
    /// field's own undo). The second value says whether the open document
    /// holds the keys (for the graph refresh after its undo). One rule for
    /// the chord (`capture_file_history`) and the Edit menu
    /// (`undo_menu_names`) so a label can never promise a different undo
    /// than the keys deliver.
    fn undo_routing(&self, window: &Window, cx: &App) -> (UndoTarget, bool) {
        let editor_holds = self
            .editor
            .as_ref()
            .is_some_and(|e| e.read(cx).holds_focus(window, cx));
        let margin_holds = self.reader.focus.contains_focused(window, cx);
        let doc_keys = self.view == View::Doc && (editor_holds || margin_holds);
        if files_take_undo(
            self.rename.is_some() || self.search_open || self.move_dlg.is_some(),
            doc_keys,
        ) {
            return (UndoTarget::Files, doc_keys);
        }
        let field_holds = matches!(
            self.writing(window, cx),
            Some(crate::delu_reader::Writing::OwnNote | crate::delu_reader::Writing::Reply)
        );
        if self.view == View::Doc && margin_holds && !editor_holds && !field_holds {
            (UndoTarget::Document, doc_keys)
        } else {
            (UndoTarget::Focused, doc_keys)
        }
    }

    /// 撤销 / 重做 in the Edit menu: the folders' next steps by name while
    /// ⌘Z is theirs (`undo_routing`); none (plain 撤销 / 重做) while it is a
    /// page's or a field's, whose steps have no names.
    pub(crate) fn undo_menu_names(
        &self,
        window: &Window,
        cx: &App,
    ) -> (Option<String>, Option<String>) {
        if self.undo_routing(window, cx).0 != UndoTarget::Files {
            return (None, None);
        }
        let name = |r: &Record, redo: bool| {
            // one page or folder: its title too
            let title = match &r.entries[..] {
                [(a, b)] => b
                    .as_ref()
                    .or(a.as_ref())
                    .map(|e| crate::settings::display_title(&e.title)),
                _ => None,
            };
            match (title, redo) {
                (Some(t), false) => {
                    crate::localized_format!("撤销{}「{}」", "Undo {} “{}”", r.label, t)
                }
                (Some(t), true) => {
                    crate::localized_format!("重做{}「{}」", "Redo {} “{}”", r.label, t)
                }
                (None, false) => crate::localized_format!("撤销{}", "Undo {}", r.label),
                (None, true) => crate::localized_format!("重做{}", "Redo {}", r.label),
            }
        };
        (
            self.file_history.undo.last().map(|r| name(r, false)),
            self.file_history.redo.last().map(|r| name(r, true)),
        )
    }

    /// ⌘Z / ⌘⇧Z, caught on the way down: the folders' history (创建副本, 移动, 删除…) only while the keys are
    /// in the sidebar or a folder's page. With the open document holding them it is that document's own, even
    /// with nothing left to undo there (as in Notion and 飞书: undo in a page never undoes the sidebar).
    /// The margin over the document counts with the page: a card picked in
    /// it leaves the keys there, and the chord is still the document's.
    /// The editor is not on the focused path then (a sibling, not an
    /// ancestor), so when no field in the margin holds the keys for its
    /// own undo the chord is routed to the editor right here; a field
    /// keeps it, as any text field does.
    pub(crate) fn capture_file_history(
        &mut self,
        redo: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (target, doc_keys) = self.undo_routing(window, cx);
        if doc_keys {
            self.graph_undo_pending = true;
        }
        match target {
            UndoTarget::Files => {
                cx.stop_propagation();
                // held, ⌘Z keeps undoing the sidebar's file steps
                crate::app::press_took(cx, window, crate::app::PressTook::Repeatable);
                self.file_history.requests.push_back(redo);
                self.run_file_history(window, cx);
            }
            UndoTarget::Document => {
                cx.stop_propagation();
                self.undo_from_margin(redo, window, cx);
            }
            // The editor's own binding or the focused field's own undo
            // gets the chord on its way down.
            UndoTarget::Focused => {}
        }
    }

    /// The open document's own undo, routed from `capture_file_history`
    /// while the margin holds the keys and no field in it does.
    pub(crate) fn undo_from_margin(
        &mut self,
        redo: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.view != View::Doc || !self.reader.focus.contains_focused(window, cx) {
            return;
        }
        if let Some(ed) = self.editor.clone() {
            ed.update(cx, |e, cx| e.undo_redo_key(redo, window, cx));
        }
    }

    /// The title of a note this step's undo would take to the 回收站 although the writer has
    /// added something since its creation (see [`note_has_writing`]); `None` when the undo is safe.
    /// Only a creation is guarded: undoing a Restore or an Import takes back something that had
    /// text before and comes back with Redo, and the 回收站 is its intended home meanwhile.
    fn undo_would_trash_writing(&self, record: &Record, cx: &App) -> Option<String> {
        if !creates_a_note(record.label) {
            return None;
        }
        record.changes.iter().find_map(|c| {
            let (None, Some(after)) = (&c.before, &c.after) else {
                return None;
            };
            if after.folder {
                return None;
            }
            // The open editor's buffer may be ahead of the file (a save still pending).
            let row = EntryKey::new(&c.top, &c.id);
            if self.is_open_key(&row)
                && let Some(ed) = &self.editor
                && note_has_writing(&ed.read(cx).core.doc, &after.title)
            {
                return Some(after.title.clone());
            }
            match self.store.load(&row) {
                Ok(doc) if !note_has_writing(&doc, &after.title) => None,
                // A page that will not read is kept too: nothing proves it is the empty one made.
                Ok(_) | Err(_) => Some(after.title.clone()),
            }
        })
    }

    /// 撤销 on a toast: takes back the folders' step `token` made, if it is still the
    /// latest (the toast is short-lived; anything newer is undone with ⌘Z in order).
    pub(crate) fn undo_file_change(
        &mut self,
        token: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .file_history
            .undo
            .last()
            .is_some_and(|r| r.token == token)
        {
            self.file_history.requests.push_back(false);
            self.run_file_history(window, cx);
        }
    }

    /// Only the latest step can be taken back from its message ([`Self::undo_file_change`]).
    pub(crate) fn settle_undo_messages(&mut self, cx: &mut Context<Self>) {
        let latest = self.file_history.undo.last().map(|r| r.token);
        crate::design::toast::steps_settled(self.window, latest, cx);
    }

    fn run_file_history(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.file_history.busy || self.file_history.requests.is_empty() {
            return;
        }
        // A title half typed renames its file first: the step must not write the old title over it.
        if self.finish_title(cx) {
            self.flush(cx);
        }
        if self.tree_writes_pending() {
            // Woken by the queue landing instead of a 12 ms timer poll (A07-10):
            // `after_tree_writes` runs this once nothing is pending.
            self.file_history.busy = true;
            let queued = self.after_tree_writes(|w, window, cx| {
                w.file_history.busy = false;
                w.run_file_history(window, cx);
                cx.notify();
            });
            if !queued {
                // Landed between the check and the queue (same thread: only a
                // re-entrant settle could), so go on now.
                self.file_history.busy = false;
                return self.run_file_history(window, cx);
            }
            cx.notify();
            return;
        }
        let redo = self.file_history.requests.pop_front().unwrap();
        let record = if redo {
            self.file_history.redo.last()
        } else {
            self.file_history.undo.last()
        }
        .cloned();
        let Some(record) = record else {
            self.file_history.requests.clear();
            return;
        };
        // The folders' undo is app-level (a note's creation, a move, a delete), but it may never
        // take a note the writer has written in to the 回收站 (QA 56 P3-1): a stray ⌘Z outside the
        // editor must not lose text. The step stays, so the toast can still offer it later.
        if !redo && let Some(title) = self.undo_would_trash_writing(&record, cx) {
            self.file_history.requests.clear();
            self.show_toast(
                &crate::localized_format!(
                    "「{}」已经写了字，没有撤销它的创建；要删除请用 ⋯ 菜单。",
                    "“{}” has writing in it, so its creation was not undone; delete it from its ⋯ menu.",
                    crate::settings::display_title(&title)
                ),
                cx,
            );
            cx.notify();
            return;
        }
        if record.changes.is_empty() && record.across.is_empty() && record.tops.is_empty() {
            let done = self.apply_places(&record.places, redo, cx);
            if redo {
                self.file_history.redo.pop();
                self.file_history.undo.push(record.clone());
            } else {
                self.file_history.undo.pop();
                self.file_history.redo.push(record.clone());
            }
            self.settle_undo_messages(cx);
            match done {
                Ok(()) => self.show_toast(
                    &format!(
                        "{}{}",
                        if redo {
                            crate::settings::tr("已重做：", "Redone: ")
                        } else {
                            crate::settings::tr("已撤销：", "Undone: ")
                        },
                        record.label
                    ),
                    cx,
                ),
                Err(e) => {
                    self.file_history.requests.clear();
                    self.show_toast_kind(crate::ui::ToastKind::Error, &e.to_string(), cx);
                }
            }
            self.sort();
            cx.notify();
            return self.run_file_history(window, cx);
        }
        // A move that named something anew is taken back here and now, after every window's note
        // is saved: nothing typed is left under an id that goes.
        let renames = record.across.iter().any(|a| !a.moved.renamed().is_empty());
        let saved = if renames {
            self.flush_windows(cx)
        } else {
            self.flush(cx)
        };
        if !saved {
            self.file_history.requests.clear();
            return;
        }
        for c in &record.changes {
            let content = c.before.is_none()
                || c.after.is_none()
                || c.before
                    .as_ref()
                    .zip(c.after.as_ref())
                    .is_some_and(|(a, b)| a.title != b.title);
            let row = EntryKey::new(&c.top, &c.id);
            if content && !self.document_peers_of(&row, window, cx).is_empty() {
                self.show_toast_kind(
                    crate::ui::ToastKind::Error,
                    crate::settings::tr(
                        "请先关闭正在编辑这些文档的其他窗口",
                        "Close other windows editing these notes first",
                    ),
                    cx,
                );
                self.file_history.requests.clear();
                return;
            }
        }
        self.file_history.busy = true;
        let previous = self.entries.to_vec();
        for ((a, b), delta) in record.entries.iter().zip(&record.changes) {
            let target = if redo { b } else { a };
            if let Some(target) = target {
                if let Some(entry) = self.entries.edit().iter_mut().find(|e| is_of(delta, e)) {
                    let fields_changed = delta.before.as_ref().zip(delta.after.as_ref());
                    if fields_changed.is_some_and(|(a, b)| a.title != b.title) {
                        entry.title = target.title.clone();
                        entry.meta.folder = target.meta.folder.clone();
                    }
                    if fields_changed.is_some_and(|(a, b)| {
                        (a.parent.clone(), a.order, a.top_order)
                            != (b.parent.clone(), b.order, b.top_order)
                    }) {
                        entry.meta.parent = target.meta.parent.clone();
                        entry.meta.order = target.meta.order;
                        entry.meta.top_order = target.meta.top_order;
                    }
                } else {
                    self.entries.edit().push(target.clone());
                }
                if let Some(parent) = &target.meta.parent {
                    self.set_unfolded(&EntryKey::new(&delta.top, parent), true);
                }
            } else {
                self.entries.edit().retain(|e| !is_of(delta, e));
            }
        }
        // Each change goes to the top-level folder it happened in (one that is no longer open, to
        // the first: it fails there as changed); a move between two, to both.
        let mut groups: Vec<(String, Vec<FileDelta>)> = vec![];
        let open = |c: &&FileDelta| self.store.top_path(&c.top).is_some();
        let first = record.changes.iter().find(open).map(|c| c.top.clone());
        for c in &record.changes {
            let Some(k) = Some(c)
                .filter(open)
                .map(|c| c.top.clone())
                .or_else(|| first.clone())
            else {
                continue;
            };
            match groups.iter_mut().find(|g| g.0 == k) {
                Some(g) => g.1.push(c.clone()),
                None => groups.push((k, vec![c.clone()])),
            }
        }
        let across = record.across.clone();
        let mut keys: Vec<String> = groups
            .iter()
            .map(|g| g.0.clone())
            .chain(across.iter().flat_map(|a| [a.from.clone(), a.to.clone()]))
            .collect();
        keys.dedup();
        let keys: Vec<String> = keys
            .iter()
            .enumerate()
            .filter(|(i, k)| !keys[..*i].contains(k))
            .map(|(_, k)| k.clone())
            .collect();
        let writers = self.store.writers(&keys);
        if writers.is_empty() || writers.len() != keys.len() {
            self.file_history.busy = false;
            self.entries.set(previous);
            self.file_history.requests.clear();
            return;
        }
        let job = move || {
            let mut ws = writers;
            let at = |ws: &[(String, u64, crate::store::Store)], k: &str| {
                ws.iter().position(|w| w.0 == k).unwrap()
            };
            // A move between two top-level folders, back (undo) or again (redo), to the numbers it had there.
            let cross = |ws: &mut [(String, u64, crate::store::Store)],
                         a: &Across|
             -> anyhow::Result<Moved> {
                let (from, to, place) = if redo {
                    (&a.from, &a.to, &a.after)
                } else {
                    (&a.to, &a.from, &a.before)
                };
                let (id, wanted) = if redo {
                    (a.id.as_str(), a.moved.redo())
                } else {
                    (a.moved.id(), a.moved.undo())
                };
                let (i, j) = (at(ws, from), at(ws, to));
                let (x, y) = if i < j {
                    let (l, r) = ws.split_at_mut(j);
                    (&mut l[i], &mut r[0])
                } else {
                    let (l, r) = ws.split_at_mut(i);
                    (&mut r[0], &mut l[j])
                };
                x.2.move_across_as(
                    &mut y.2,
                    id,
                    place.parent.as_deref(),
                    crate::store::Place::At(place.order, place.top_order),
                    &wanted,
                )
            };
            let mut result = Ok(());
            // Which of `across` were made, and what each named.
            let mut landed: Vec<(usize, Moved)> = vec![];
            if redo {
                for (i, a) in across.iter().enumerate() {
                    result = result.and_then(|_| cross(&mut ws, a).map(|m| landed.push((i, m))));
                }
            }
            for (k, changes) in &groups {
                let i = at(&ws, k);
                result = result.and_then(|_| ws[i].2.apply_file_history(changes, redo));
            }
            if !redo {
                for (i, a) in across.iter().enumerate().rev() {
                    result = result.and_then(|_| cross(&mut ws, a).map(|m| landed.push((i, m))));
                }
            }
            let lists: Vec<(String, u64, crate::store::Store, Vec<Entry>)> = ws
                .into_iter()
                .map(|(k, n, mut w)| {
                    let e = w.list();
                    (k, n, w, e)
                })
                .collect();
            (result, lists, landed)
        };
        if renames {
            let done = job();
            return self.file_history_landed(done, record, previous, redo, window, cx);
        }
        let task = cx.background_executor().spawn(async move { job() });
        cx.spawn_in(window, async move |this, cx| {
            let done = task.await;
            let _ = this.update_in(cx, |w, window, cx| {
                w.file_history_landed(done, record, previous, redo, window, cx)
            });
        })
        .detach();
        cx.notify();
    }

    /// The writers of a folder undo or redo are done: their libraries are taken over.
    fn file_history_landed(
        &mut self,
        (result, lists, landed): FileHistoryDone,
        mut record: Record,
        previous: Vec<Entry>,
        redo: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let w = self;
        let was = w.graph_paths();
        let mut entries = vec![];
        for (key, n, writer, listed) in lists {
            entries = w.store.adopt_written(&key, n, writer, listed);
        }
        w.tops_moved(cx);
        if !record.across.is_empty() {
            w.store.moved_across();
            for (i, moved) in landed {
                let a = &record.across[i];
                let (from, to, id) = if redo {
                    (a.from.clone(), a.to.clone(), a.id.clone())
                } else {
                    (a.to.clone(), a.from.clone(), a.moved.id().to_string())
                };
                w.moved_open_document(&id, &moved, &from, &to, None, cx);
                if redo {
                    record.across[i].moved = moved;
                } else {
                    record.across[i].id = moved.id().to_string();
                }
            }
            // A folder that moved in part: what left is in the other folder.
            let part = result
                .as_ref()
                .err()
                .and_then(|e| e.downcast_ref::<crate::store::MovedExcept>());
            for a in &record.across {
                let (id, from, to) = if redo {
                    (a.id.as_str(), &a.from, &a.to)
                } else {
                    (a.moved.id(), &a.to, &a.from)
                };
                if let Some(p) = part.filter(|p| p.id() == id) {
                    w.moved_open_document(id, p.moved(), from, to, Some(p.went()), cx);
                }
            }
        }
        w.file_history.busy = false;
        match result {
            Ok(()) => {
                // Top-level folders deleted with a folder of another: back with it, or off again.
                if !record.tops.is_empty() {
                    if redo {
                        let dirs: Vec<std::path::PathBuf> =
                            record.tops.iter().map(|t| t.path.clone()).collect();
                        let _ = w.store.take_tops_within(&dirs);
                    } else {
                        w.store.put_back(record.tops.clone());
                    }
                    w.tops_changed(cx);
                }
                let entries = if record.tops.is_empty() {
                    entries
                } else {
                    w.store.list()
                };
                w.entries.set(entries);
                if redo {
                    w.file_history.redo.pop();
                    w.file_history.undo.push(record.clone());
                } else {
                    w.file_history.undo.pop();
                    w.file_history.redo.push(record.clone());
                }
                w.settle_undo_messages(cx);
                if let Some(id) = w.current.clone() {
                    let open = w.store.opened_key(&id);
                    if let Some(entry) = w.entry_at(&open) {
                        if w.editor.is_some() {
                            let title = entry.title.clone();
                            let _ = w.store.accept_file_title(&w.store.key(&id), &title);
                            w.take_file_title(&title, cx);
                        }
                    } else {
                        w.reader_submit_editing(cx);
                        w.editor = None;
                        w.editor_sub = None;
                        w.current = None;
                        w.view = View::Default;
                        window.focus(&w.focus, cx);
                    }
                }
                if w.folder_current
                    .as_ref()
                    .is_some_and(|id| w.entry_at(&w.store.opened_key(id)).is_none())
                {
                    w.folder_current = None;
                    w.view = View::Default;
                }
                w.trash = w.store.list_trash();
                w.batch = None;
                w.row_menu = None;
                w.sync_sub_pages(cx);
                w.show_toast(
                    &format!(
                        "{}{}",
                        if redo {
                            crate::settings::tr("已重做：", "Redone: ")
                        } else {
                            crate::settings::tr("已撤销：", "Undone: ")
                        },
                        record.label
                    ),
                    cx,
                );
            }
            Err(e) => {
                w.entries
                    .set(if entries.is_empty() && !previous.is_empty() {
                        previous
                    } else {
                        entries
                    });
                w.file_history.requests.clear();
                w.show_toast_kind(crate::ui::ToastKind::Error, &e.to_string(), cx);
            }
        }
        w.sort();
        w.graph_paths_changed(cx);
        w.graph_follow_moves(was, cx);
        w.run_file_history(window, cx);
        cx.notify();
    }
}

/// Whose ⌘Z / ⌘⇧Z is, at this moment (`Workspace::undo_routing`): the
/// folders' history, the open document's (reached from the margin, whose
/// card holds the keys but no field does), or the focused path's own
/// (the editor's binding, a field's undo).
#[derive(Clone, Copy, PartialEq, Eq)]
enum UndoTarget {
    Files,
    Document,
    Focused,
}

/// Whose ⌘Z it is: the folders', unless a field of the workspace's own (重命名, 搜索, 移动到) or the open
/// document has the keys.
fn files_take_undo(field: bool, doc_keys: bool) -> bool {
    !field && !doc_keys
}

/// Whether `label` is a note's creation step (the folders' 新建文档), the only
/// app-level undo that can delete words the writer typed.
fn creates_a_note(label: &str) -> bool {
    // Both spellings: the label was fixed in the language of the step, which may have changed
    // before ⌘Z (the tr table's other language still names it).
    matches!(
        label,
        "新建文档" | "New document" | "New note" | "New child note"
    )
}

/// Whether `doc` holds more than the page its creation made: body text, a child or a block that
/// is not an empty paragraph, a table's cells, a picture, an icon or cover, or a title other than
/// the one it was created with. A fresh page is one empty paragraph and the generated title.
fn note_has_writing(doc: &Document, created_title: &str) -> bool {
    doc.icon.is_some()
        || doc.cover.is_some()
        || doc.title.text.trim() != created_title.trim()
        || !matches!(
            doc.blocks.as_slice(),
            [b] if matches!(b.kind, BlockKind::Text) && b.text.is_empty() && b.children.is_empty()
        )
}

#[cfg(test)]
mod tests {
    // (`test` here is GPUI's, through the glob)
    use super::*;

    /// QA 56 P3-1: ⌘Z outside the editor undoes a note's creation, but never a note the writer
    /// has written in: its text would be lost to the 回收站 behind a single key.
    #[core::prelude::v1::test]
    fn an_undo_keeps_a_note_that_has_writing() {
        let fresh = Document {
            title: crate::model::RichText::plain("Untitled"),
            ..Default::default()
        };
        assert!(!note_has_writing(&fresh, "Untitled"));
        let mut typed = fresh.clone();
        typed.blocks[0].text = crate::model::RichText::plain("Second line");
        assert!(note_has_writing(&typed, "Untitled"));
        let mut named = fresh.clone();
        named.title = crate::model::RichText::plain("My title");
        assert!(note_has_writing(&named, "Untitled"));
        let mut pictured = fresh.clone();
        pictured.blocks[0].kind = BlockKind::Divider;
        assert!(note_has_writing(&pictured, "Untitled"));
        // only a creation is guarded: a Restore's undo may take its note back to the 回收站
        assert!(creates_a_note(crate::settings::tr("新建文档", "New note")));
        assert!(!creates_a_note(crate::settings::tr("恢复", "Restore")));
    }
    /// F20: a freshly created note's new labels must stay protected from ⌘Z; the old spellings
    /// still name records already in a user's history.
    #[core::prelude::v1::test]
    fn new_note_labels_are_creation_steps() {
        for label in ["New note", "New child note", "New document"] {
            assert!(creates_a_note(label), "{label} is a creation step");
        }
        assert!(!creates_a_note("Open note"));
    }

    /// The report (2026-11-27): 创建副本 on a folder's page, the copy opened and edited,
    /// ⌘Z undid the 创建副本. Whatever the folders did last, the document's keys keep its ⌘Z, its own
    /// history spent or not; back in the sidebar or a folder's page, ⌘Z is the folders' again.
    #[core::prelude::v1::test]
    fn the_folders_undo_only_without_the_document() {
        let mut h = FileHistory::default();
        h.undo.push(Record {
            token: 1,
            label: "创建副本",
            changes: vec![],
            entries: vec![],
            across: vec![],
            tops: vec![],
            places: Places::default(),
        });
        // in the document: its keys, the folders' step still there
        assert!(!files_take_undo(false, true));
        assert_eq!(h.undo.len(), 1);
        // the sidebar or the folder's page: the folders'; a field of the workspace's own keeps its keys
        assert!(files_take_undo(false, false));
        assert!(!files_take_undo(true, false));
    }
}
