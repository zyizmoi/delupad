//! Writes to the tree the window shows before they are on disk: a drop in
//! the sidebar, 重命名, a file name following its document's title. The rows
//! change at once; the write is queued and made off the window's thread by a
//! copy of the library (`Store::tree_writer`), one at a time. Renaming a
//! folder rewrites every link into and out of it, each file synced to disk:
//! over a second for a few hundred pages, which Enter used to wait for.
//!
//! A write names what it changes by id, never by path, so one queued behind
//! a rename finds the page wherever it is by then. Until a write has landed
//! the window's own library still holds the old paths, so:
//! - a page it moves is opened, deleted or imported into once it has landed
//!   (`after_tree_writes`), and the open document's autosave waits for it;
//! - a save that cannot wait (⌘S, leaving the document, quitting) lands
//!   every queued write first, on the window's thread (`settle_tree_writes`);
//! - anything else that writes takes the library's lock, behind the write
//!   on its way, and reads the index again under it (`Store::begin_write`).

use crate::{
    app::Workspace,
    note_name::{Named, NoteName},
    store::{Entry, EntryKey, FileDelta, Moved, Store},
    ui::ToastKind,
};
use gpui::*;
use std::collections::{HashMap, VecDeque};
#[cfg(feature = "devtools")]
use std::time::Duration;

#[derive(Clone)]
pub(crate) struct PendingMove {
    pub id: String,
    /// The top-level folder the page is in, and the one `parent` is in: two folders can hold
    /// one id. `None`: wherever the id answers.
    pub top: Option<String>,
    pub into: Option<String>,
    pub parent: Option<String>,
    pub before: Option<String>,
    pub history: u64,
    /// One of several pages moved together (移动到), under one record of the file history.
    pub joined: bool,
    /// What the page was called, for the message once it has moved. `None`: nothing is said (a
    /// new place among the same siblings).
    pub named: Option<NoteName>,
}

#[derive(Clone)]
pub(crate) struct PendingRename {
    /// The document or folder as its library knows it (a folder with a 正文: the 正文).
    pub id: String,
    pub title: String,
    /// 重命名 in the sidebar: what to go back to when it fails. `None`: a
    /// title typed in the editor and saved already, whose file name follows.
    pub gesture: Option<RenameGesture>,
    /// The top-level folder of the note renamed, so that another folder's note with the same
    /// id is never renamed. `None`: wherever the id answers.
    pub top: Option<String>,
}

#[derive(Clone)]
pub(crate) struct RenameGesture {
    pub row: EntryKey,
    pub was: String,
    pub history: u64,
}

#[derive(Clone)]
pub(crate) enum TreeWrite {
    Move(PendingMove),
    Rename(PendingRename),
}

impl TreeWrite {
    fn id(&self) -> &str {
        match self {
            TreeWrite::Move(m) => &m.id,
            TreeWrite::Rename(r) => &r.id,
        }
    }
    fn history(&self) -> u64 {
        match self {
            TreeWrite::Move(m) => m.history,
            TreeWrite::Rename(r) => r.gesture.as_ref().map_or(0, |g| g.history),
        }
    }
}

type Later = Box<dyn FnOnce(&mut Workspace, &mut Window, &mut Context<Workspace>)>;

#[derive(Default)]
pub(crate) struct TreeWrites {
    /// The first is being written while `saving`.
    pending: VecDeque<TreeWrite>,
    saving: bool,
    /// Goes up when `settle_tree_writes` makes the writes itself: the answer
    /// of the one that was on its way is then dropped.
    epoch: u64,
    /// What waits for the queue to empty, in the order it was asked for.
    after: VecDeque<Later>,
    /// Each 移动到 of several not all written yet, by its record of the file history.
    batches: HashMap<u64, Batch>,
}

/// The pages of one 移动到 of several: why those refused were, and what the others wrote.
#[derive(Default)]
struct Batch {
    total: usize,
    /// What to say when all of them moved.
    moved: String,
    reasons: Vec<String>,
    /// What its writes so far put on disk, one change a page.
    written: Vec<FileDelta>,
    /// One of them did not say what it did.
    unsure: bool,
    /// A move was refused while it waited, so what the rows recorded cannot stand, also if a
    /// write did not say what it did (`keep_written_history`).
    rewrite: bool,
}

impl Batch {
    /// A write of `page` landed with `changes`. `across`: the top-level folders it went between,
    /// whose changes of the page itself are the record's move between them.
    fn wrote(&mut self, page: &str, changes: &[FileDelta], across: Option<(&str, &str)>) {
        self.unsure |= !changes.iter().any(|c| c.id == page);
        for c in changes {
            if across.is_some_and(|(from, to)| c.id == page && (c.top == from || c.top == to)) {
                continue;
            }
            match self
                .written
                .iter_mut()
                .find(|w| w.id == c.id && w.top == c.top)
            {
                Some(w) => w.after = c.after.clone(),
                None => self.written.push(c.clone()),
            }
        }
    }
}

/// What to say of a 移动到 of several once all of it is written: nothing when all moved, else one
/// line, however many were refused.
fn batch_failed(total: usize, reasons: &[String]) -> Option<String> {
    let first = reasons.first()?;
    // A reason may end in the file it is about ("…already there: Sub/Note.md").
    let kind = |r: &str| {
        let end = [": ", "："].iter().find_map(|at| r.find(at));
        r[..end.unwrap_or(r.len())].to_string()
    };
    if reasons.len() == total && reasons.iter().all(|r| kind(r) == kind(first)) {
        let why = if reasons.iter().all(|r| r == first) {
            first.clone()
        } else {
            kind(first)
        };
        return Some(crate::localized_format!(
            "无法移动这些笔记。{}",
            "Couldn't move these notes. {}",
            why
        ));
    }
    Some(crate::localized_format!(
        "已移动 {} / {} 项。{}",
        "Moved {} of {}. {}",
        total.saturating_sub(reasons.len()),
        total,
        first
    ))
}

/// What a writer brings back from the background.
struct Written {
    result: anyhow::Result<()>,
    entries: Option<Vec<Entry>>,
    changes: Vec<FileDelta>,
    writer: Store,
    warnings: Vec<String>,
}

/// What a move into another top-level folder brings back: each library's writer and what it listed.
struct Crossed {
    result: anyhow::Result<Moved>,
    lists: Vec<(String, u64, Store, Vec<Entry>)>,
    changes: Vec<FileDelta>,
    warnings: Vec<String>,
}

/// The whole error chain in plain words (PO-FINDINGS 101: no OS error
/// numbers, and what to do next, in the toast itself).
fn plain_chain(e: &anyhow::Error) -> String {
    let full = e
        .chain()
        .map(|cause| cause.to_string())
        .collect::<Vec<_>>()
        .join(": ");
    crate::settings::plain_file_error(&full)
}

/// The plain-words reason for a failed move's io error: what a person can
/// fix, no error number (the detail goes to the log in `move_reason`).
fn io_reason(io: &std::io::Error, dest: Option<&str>) -> String {
    use std::io::ErrorKind::*;
    match io.kind() {
        PermissionDenied | ReadOnlyFilesystem => match dest {
            Some(d) => crate::localized_format!(
                "文件夹 {} 无法更改。",
                "The folder {} can't be changed.",
                d
            ),
            None => crate::localized_format!(
                "没有权限移到那里。",
                "There's no permission to move it there."
            ),
        },
        NotFound => crate::localized_format!(
            "那个文件夹或笔记已经不在了。",
            "That folder or note is no longer there."
        ),
        AlreadyExists => crate::localized_format!(
            "那里已经有同名文件了。",
            "A file with that name is already there."
        ),
        StorageFull => crate::localized_format!(
            "没有足够空间完成移动。",
            "There's no space left for the move."
        ),
        CrossesDevices => crate::localized_format!(
            "那个文件夹在另一个存储设备上。",
            "That folder is on another drive."
        ),
        InvalidFilename | InvalidInput => crate::localized_format!(
            "那个位置放不下这则笔记。",
            "That place can't hold this note."
        ),
        NotADirectory => {
            crate::localized_format!("那个位置不是文件夹。", "That place isn't a folder.")
        }
        IsADirectory => crate::localized_format!(
            "那个位置是文件夹，不能放文件。",
            "That place is a folder, not a file spot."
        ),
        DirectoryNotEmpty => crate::localized_format!(
            "那个文件夹还装着别的东西。",
            "That folder still holds other things."
        ),
        _ => crate::settings::diagnostic(&io.to_string()),
    }
}

/// Why a move was refused. `dest` is the destination's display name (a folder, or the top folder).
fn move_reason(e: &anyhow::Error, dest: Option<&str>) -> String {
    crate::logging::write(&format!("Moving a note failed: {e:#}"));
    let reason = e
        .chain()
        .find_map(|c| c.downcast_ref::<std::io::Error>())
        .map(|io| io_reason(io, dest));
    reason.unwrap_or_else(|| crate::settings::diagnostic(&e.to_string()))
}

/// What a move of one page says: `now` is what it is called where it went.
fn moved_line(was: &NoteName, now: Option<&NoteName>, place: &str) -> String {
    use crate::note_name::quoted;
    let renamed =
        now.filter(|n| n.by == Named::Title && was.by == Named::Title && n.text != was.text);
    match renamed {
        Some(n) => format!(
            "Moved {} to {place} as {}",
            quoted(&was.text),
            quoted(&n.text)
        ),
        None => format!("Moved {} to {place}", quoted(&was.text)),
    }
}

/// The last path segment of a top-folder key, for `move_reason`.
fn top_label(to: &str) -> String {
    to.rsplit(['/', '\\']).next().unwrap_or(to).to_string()
}
fn rename_failed(e: &anyhow::Error) -> String {
    crate::logging::write(&format!("Renaming failed: {e:#}"));
    crate::localized_format!("重命名失败：{}", "Renaming failed: {}", plain_chain(e))
}
fn name_not_followed(e: &anyhow::Error) -> String {
    crate::logging::write(&format!("Renaming the file after its title failed: {e:#}"));
    crate::localized_format!(
        "按标题重命名文件失败：{}",
        "Renaming the file after its title failed: {}",
        plain_chain(e)
    )
}

impl Workspace {
    /// The destination's display name for a move's failure line: the folder
    /// it was headed for, else the top folder it belongs to.
    fn move_dest_label(&self, parent: Option<&str>, id: &str) -> Option<String> {
        if let Some(p) = parent
            && let Some(folder) = self
                .entries
                .iter()
                .find(|e| e.id == p)
                .map(|e| e.title.trim().to_string())
                .filter(|t| !t.is_empty())
        {
            return Some(folder);
        }
        self.entries
            .iter()
            .find(|e| e.id == id)
            .map(|e| top_label(&e.top))
            .filter(|t| !t.is_empty())
    }

    pub(crate) fn tree_writes_pending(&self) -> bool {
        self.tree_writes.saving || !self.tree_writes.pending.is_empty()
    }

    /// Whether a pending write moves `id`'s file: itself, or a folder above
    /// it. Where it is on disk is not known here until that write has landed.
    pub(crate) fn awaits_tree_write(&self, id: &str) -> bool {
        if self.tree_writes.pending.is_empty() {
            return false;
        }
        // A 正文 moves with its folder, and everything in it.
        let moved: Vec<String> = self
            .tree_writes
            .pending
            .iter()
            .map(|w| self.row_of(w.id()))
            .collect();
        let mut at = Some(self.row_of(id));
        while let Some(row) = at {
            if moved.contains(&row) {
                return true;
            }
            at = self
                .entries
                .iter()
                .find(|e| e.id == row)
                .and_then(|e| e.meta.parent.clone());
        }
        false
    }

    /// Run `then` once every pending write has landed; false (and nothing
    /// kept) when none is pending, for the caller to go on right away.
    pub(crate) fn after_tree_writes(
        &mut self,
        then: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> bool {
        if !self.tree_writes_pending() {
            return false;
        }
        self.tree_writes.after.push_back(Box::new(then));
        true
    }

    /// The next of `after`, with nothing pending: one at a time, as each may queue a write of its own.
    fn run_after_tree_writes(&mut self, cx: &mut Context<Self>) {
        if !self.tree_writes_pending() {
            // An autosave may be awaiting exactly this (A07-10): wake it now,
            // whether or not any `after` callback is queued.
            self.store.wake_file_task_waiters();
        }
        if self.tree_writes_pending() || self.tree_writes.after.is_empty() {
            return;
        }
        let window = self.window;
        cx.spawn(async move |this, cx| {
            let _ = window.update(cx, |_, window, cx| {
                let _ = this.update(cx, |w, cx| {
                    if w.tree_writes_pending() {
                        return;
                    }
                    if let Some(then) = w.tree_writes.after.pop_front() {
                        then(w, window, cx);
                    }
                    w.run_after_tree_writes(cx);
                    cx.notify();
                });
            });
        })
        .detach();
    }

    /// Whether the move `m` takes something to a folder that already has its id: the library
    /// then names it anew (a namesake there keeps what it has).
    pub(crate) fn takes_new_id(&self, m: &PendingMove) -> bool {
        let Some((from, to)) = self.move_crossing(m) else {
            return false;
        };
        let source = self.entries_in(&from);
        if !source.iter().any(|e| e.id == m.id) {
            return false;
        }
        let there: std::collections::HashSet<&str> = self
            .entries
            .iter()
            .filter(|e| e.top == to)
            .map(|e| e.id.as_str())
            .collect();
        crate::tree::Tree::new(&source)
            .subtree(&m.id)
            .iter()
            .any(|id| there.contains(id.as_str()))
    }

    /// Saves what every window has open, and fixes the folder each has its note from, ahead of a
    /// move that will change ids; false when one could not be saved.
    pub(crate) fn flush_windows(&mut self, cx: &mut Context<Self>) -> bool {
        let ready = |w: &mut Self, cx: &mut Context<Self>| {
            if let Some(id) = w.current.clone() {
                let open = w.store.opened_key(&id);
                w.store.choose(&open);
            }
            w.flush(cx)
        };
        let mut saved = ready(self, cx);
        for peer in Self::other_workspaces(cx) {
            saved &= peer.update(cx, ready);
        }
        saved
    }

    /// A move that names what it takes anew is made here and now, every window's note saved
    /// first: nothing typed is left under an id that goes.
    fn move_beside(&mut self, write: TreeWrite, cx: &mut Context<Self>) {
        if !self.flush_windows(cx) {
            self.forget_file_change(write.history());
            self.show_toast_kind(
                ToastKind::Error,
                crate::settings::tr(
                    "有笔记还没保存，所以没有移动",
                    "Not moved: a note could not be saved",
                ),
                cx,
            );
            return;
        }
        self.tree_writes.pending.push_back(write);
        self.settle_tree_writes(cx);
    }

    pub(crate) fn queue_tree_write(&mut self, write: TreeWrite, cx: &mut Context<Self>) {
        if let TreeWrite::Move(m) = &write
            && self.takes_new_id(m)
        {
            return self.move_beside(write, cx);
        }
        // A title typed on: only the last name is worth following.
        if let TreeWrite::Rename(PendingRename {
            id,
            gesture: None,
            top,
            ..
        }) = &write
        {
            let first = usize::from(self.tree_writes.saving);
            let mut i = 0;
            self.tree_writes.pending.retain(|w| {
                i += 1;
                i <= first
                    || !matches!(w, TreeWrite::Rename(r) if r.gesture.is_none() && r.id == *id && r.top == *top)
            });
        }
        if let TreeWrite::Move(m) = &write
            && m.joined
        {
            self.tree_writes.batches.entry(m.history).or_default().total += 1;
        }
        self.tree_writes.pending.push_back(write);
        self.save_next_tree_write(cx);
    }

    /// A move that was refused: said now, or with the rest of its batch (`say_batches`).
    fn move_refused(
        &mut self,
        m: &PendingMove,
        e: &anyhow::Error,
        dest: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        let reason = move_reason(e, dest);
        // The rows recorded this page as moved, and a 移动到 queued behind may have recorded
        // it from where it never got to.
        for batch in self.tree_writes.batches.values_mut() {
            batch.rewrite = true;
        }
        match self.tree_writes.batches.get_mut(&m.history) {
            Some(batch) if m.joined => batch.reasons.push(reason),
            _ => {
                self.forget_file_change(m.history);
                let said = crate::localized_format!(
                    "无法移动这则笔记。{}",
                    "Couldn't move this note. {}",
                    reason
                );
                self.show_toast_kind(ToastKind::Error, &said, cx);
            }
        }
    }

    /// What a write of a 移动到 of several put on disk, kept until all of it has landed.
    fn batch_wrote(
        &mut self,
        m: &PendingMove,
        changes: &[FileDelta],
        across: Option<(&str, &str)>,
    ) {
        if m.joined
            && let Some(batch) = self.tree_writes.batches.get_mut(&m.history)
        {
            batch.wrote(&m.id, changes, across);
        }
    }

    /// The one toast of each batch with no write left waiting, and its record of the file
    /// history as it was written, not as the rows showed it ahead.
    fn say_batches(&mut self, cx: &mut Context<Self>) {
        let waiting = &self.tree_writes.pending;
        let mut said = vec![];
        let mut moved = vec![];
        let mut rewritten = vec![];
        self.tree_writes.batches.retain(|history, batch| {
            let more = waiting
                .iter()
                .any(|w| matches!(w, TreeWrite::Move(m) if m.history == *history));
            if !more {
                said.extend(batch_failed(batch.total, &batch.reasons));
                if !batch.rewrite && !batch.moved.is_empty() {
                    moved.push((std::mem::take(&mut batch.moved), *history));
                }
                if batch.rewrite || !batch.unsure {
                    let written = (!batch.unsure).then(|| std::mem::take(&mut batch.written));
                    rewritten.push((*history, written));
                }
            }
            more
        });
        for (history, written) in rewritten {
            self.keep_written_history(history, written);
        }
        for line in said {
            self.show_toast_kind(ToastKind::Error, &line, cx);
        }
        for (line, history) in moved {
            self.show_moved(line, history, cx);
        }
    }

    /// What the message says once all the pages of the 移动到 recorded as `history` have moved.
    pub(crate) fn batch_says(&mut self, history: u64, moved: String) {
        if let Some(batch) = self.tree_writes.batches.get_mut(&history) {
            batch.moved = moved;
        }
    }

    /// `m` has landed: what moved and where, by its new name too when the folder had one like it.
    /// `id` is what it is called there: beside a namesake, not the id it had. Never said before the
    /// write: a refusal has its own message.
    fn say_moved(&mut self, m: &PendingMove, id: &str, cx: &mut Context<Self>) {
        let (Some(was), Some(into)) = (&m.named, &m.parent) else {
            return;
        };
        if m.joined {
            return;
        }
        let (_, top) = self.move_folders(m);
        let top = top.unwrap_or_default();
        let now = self
            .entry_at(&EntryKey::new(&top, id))
            .map(crate::note_name::of);
        let place = self.folder_place(&EntryKey::new(&top, into));
        let line = moved_line(was, now.as_ref(), &place);
        self.show_moved(line, m.history, cx);
    }

    fn show_moved(&mut self, line: String, history: u64, cx: &mut Context<Self>) {
        self.show_undo_toast(
            crate::design::Toast::new(ToastKind::Success, line),
            history,
            cx,
        );
    }

    /// A folder's name in a message.
    pub(crate) fn folder_place(&self, folder: &EntryKey) -> String {
        self.entry_at(folder)
            .map(|e| e.title.trim().to_string())
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| self.folder_name(folder.folder()))
    }

    /// `rename_row_ahead` by id, of the notes this window means by them.
    #[cfg(test)]
    pub(crate) fn rename_ahead(
        &mut self,
        row: &str,
        id: &str,
        title: &str,
        cx: &mut Context<Self>,
    ) {
        let (row, id) = (self.store.key(row), self.store.key(id));
        self.rename_row_ahead(&row, &id, title, cx)
    }

    /// 重命名 from the sidebar: the row, the pages showing it and the open
    /// document take `title` now, the library when the write lands. `row` is
    /// the row that was edited, `note` what it names in the library.
    pub(crate) fn rename_row_ahead(
        &mut self,
        row: &EntryKey,
        note: &EntryKey,
        title: &str,
        cx: &mut Context<Self>,
    ) {
        let id = note.id();
        let Some(old) = self.entry_at(note).cloned() else {
            return;
        };
        let mut rename = PendingRename {
            id: id.to_string(),
            title: title.to_string(),
            gesture: None,
            top: Some(note.folder().to_string()),
        };
        self.apply_tree_rename(&rename);
        let new = self.entry_at(note).cloned();
        let history =
            self.remember_title(old.clone(), new, crate::settings::tr("重命名", "Rename"));
        rename.gesture = Some(RenameGesture {
            row: row.clone(),
            was: old.title.trim().to_string(),
            history,
        });
        if self.is_open_key(note) {
            self.take_file_title(title, cx);
        }
        self.queue_tree_write(TreeWrite::Rename(rename), cx);
        self.sort();
    }

    /// The pending writes over rows listed from the library, which does not have them yet.
    pub(crate) fn reapply_pending_tree_writes(&mut self) {
        for write in self.tree_writes.pending.clone() {
            match &write {
                TreeWrite::Move(m) => self.apply_tree_move(m),
                TreeWrite::Rename(r) => self.apply_tree_rename(r),
            }
        }
    }

    /// The top-level folders a move is from and into.
    fn move_folders(&self, m: &PendingMove) -> (Option<String>, Option<String>) {
        let from = m.top.clone().or_else(|| self.store.top_of(&m.id));
        let into = m.into.clone();
        (
            from,
            into.or_else(|| self.store.top_of(m.parent.as_deref()?)),
        )
    }

    /// `Some((from, to))` when the move is between two top-level folders.
    fn move_crossing(&self, m: &PendingMove) -> Option<(String, String)> {
        if crate::shared_store::top_of_row(&m.id).is_some() {
            return None;
        }
        let (from, to) = self.move_folders(m);
        let (from, to) = (from?, to?);
        (from != to).then_some((from, to))
    }

    pub(crate) fn apply_tree_move(&mut self, movement: &PendingMove) {
        // Beside a namesake it gets another id, which only the write knows: no row moves ahead.
        if self.takes_new_id(movement) {
            return;
        }
        // Into another top-level folder: the row and all under it are that one's from now on.
        let (from, into) = self.move_folders(movement);
        if let Some((from, to)) = self.move_crossing(movement) {
            let moved = crate::tree::Tree::new(&self.entries_in(&from)).subtree(&movement.id);
            for e in self
                .entries
                .edit()
                .iter_mut()
                .filter(|e| e.top == from && moved.contains(&e.id))
            {
                e.top = to.clone();
            }
        }
        // The folder the page is in now: a namesake's rows elsewhere stay as they are.
        let folder = into.or(from);
        let there = |e: &Entry| folder.as_ref().is_none_or(|f| e.top == *f);
        let listed: Vec<Entry> = self.entries.iter().filter(|e| there(e)).cloned().collect();
        let tree = crate::tree::Tree::new(&listed);
        let mut siblings: Vec<String> = tree
            .children(movement.parent.as_deref())
            .iter()
            .filter(|e| e.id != movement.id)
            .map(|e| e.id.clone())
            .collect();
        let pos = movement
            .before
            .as_ref()
            .and_then(|id| siblings.iter().position(|key| key == id))
            .unwrap_or(siblings.len());
        siblings.insert(pos, movement.id.clone());
        for e in self.entries.edit().iter_mut().filter(|e| there(e)) {
            if e.id == movement.id {
                e.meta.parent = movement.parent.clone();
            }
            if let Some(i) = siblings.iter().position(|id| *id == e.id) {
                if movement.parent.is_none() {
                    e.meta.top_order = Some(i as u64 + 1);
                } else {
                    e.meta.order = i as u64 + 1;
                    e.meta.top_order = None;
                }
            }
        }
    }

    /// Whether the open note is the one `r` renames.
    fn is_renamed_note(&self, r: &PendingRename) -> bool {
        match &r.top {
            Some(top) => self.is_open_key(&EntryKey::new(top, &r.id)),
            None => self.current.as_deref() == Some(r.id.as_str()),
        }
    }

    fn apply_tree_rename(&mut self, r: &PendingRename) {
        // The open document's title is the editor's, typed on since this was queued.
        if r.gesture.is_none() && self.is_renamed_note(r) {
            return;
        }
        let Some(e) = self
            .entries
            .edit()
            .iter_mut()
            .find(|e| e.id == r.id && r.top.as_ref().is_none_or(|top| e.top == *top))
        else {
            return;
        };
        if e.title != r.title {
            e.meta.modified = e.meta.modified.max(crate::time::now());
        }
        e.title = r.title.clone();
        if e.meta.folder.is_some() {
            e.meta.folder = Some(r.title.clone());
        }
    }

    /// `write` made by `store`, a writer off the window's thread or the window's own (`settle_tree_writes`).
    fn write_tree(
        store: &mut Store,
        write: &TreeWrite,
        parent: Option<&str>,
        before: Option<&str>,
    ) -> anyhow::Result<()> {
        match write {
            TreeWrite::Move(m) => store.move_in_tree(&m.id, parent, before),
            TreeWrite::Rename(r) if r.gesture.is_some() => {
                store.rename(&r.id, &r.title).map(|_| ())
            }
            TreeWrite::Rename(r) => store.follow_name(&r.id, &r.title),
        }
    }

    /// A move's folder and anchor as the library sees them (the target's, for a move into another top-level folder).
    fn tree_write_place(
        &self,
        write: &TreeWrite,
    ) -> anyhow::Result<(Option<String>, Option<String>)> {
        let TreeWrite::Move(m) = write else {
            return Ok((None, None));
        };
        let (from, into) = self.move_folders(m);
        // The very top of no top-level folder, or a destination that is nowhere.
        if m.parent.is_none() || from.is_none() || from != into {
            self.store.same_top(
                &self.store.key(&m.id),
                m.parent.as_deref().map(|p| self.store.key(p)).as_ref(),
            )?;
        }
        Ok((
            self.store
                .real_parent(m.parent.as_deref())
                .map(str::to_string),
            self.store
                .real_parent(m.before.as_deref())
                .map(str::to_string),
        ))
    }

    fn save_next_tree_write(&mut self, cx: &mut Context<Self>) {
        if self.tree_writes.saving {
            return;
        }
        // the last write of a batch may have just left the queue, however it ended
        self.say_batches(cx);
        let Some(write) = self.tree_writes.pending.front().cloned() else {
            return self.run_after_tree_writes(cx);
        };
        // Asked as it starts: a move queued behind one into another top-level folder finds its pages there.
        if let TreeWrite::Move(m) = &write
            && let Some((from, to)) = self.move_crossing(m)
        {
            return self.save_cross_write(m.clone(), from, to, cx);
        }
        let writer = match &write {
            TreeWrite::Rename(PendingRename { top: Some(top), .. })
            | TreeWrite::Move(PendingMove { top: Some(top), .. }) => {
                self.store.tree_writer_in(top.clone())
            }
            _ => self.store.tree_writer_at(&self.store.key(write.id())),
        };
        let Some((key, n, mut writer)) = writer else {
            self.tree_writes.pending.pop_front();
            return self.save_next_tree_write(cx);
        };
        self.tree_writes.saving = true;
        let (epoch, window, place) = (
            self.tree_writes.epoch,
            self.window,
            self.tree_write_place(&write),
        );
        let job = write.clone();
        let task = cx.background_executor().spawn(async move {
            // Scripted runs hold the write back (`FDL_TREE_WRITE_DELAY`, ms) to act while it is on its way.
            #[cfg(feature = "devtools")]
            if let Some(ms) = std::env::var("FDL_TREE_WRITE_DELAY")
                .ok()
                .and_then(|v| v.parse().ok())
            {
                std::thread::sleep(Duration::from_millis(ms));
            }
            let journal = writer.track_file_changes();
            let at = |w: &Store| {
                w.file_path(job.id())
                    .or_else(|| w.folder_dir(Some(job.id())))
            };
            let was = at(&writer);
            let result = place.and_then(|(parent, before)| {
                Self::write_tree(&mut writer, &job, parent.as_deref(), before.as_deref())
            });
            // Rows from what the write left where files moved (paths, a name numbered because
            // it was taken, links rewritten), for the library to take over; a failed write's,
            // to put the rows back. A new place among the same siblings moves nothing.
            let entries =
                (result.is_err() || matches!(job, TreeWrite::Rename(_)) || at(&writer) != was)
                    .then(|| writer.list());
            let warnings = writer.take_warnings();
            Written {
                result,
                entries,
                changes: journal.take(),
                writer,
                warnings,
            }
        });
        cx.spawn(async move |this, cx| {
            let done = task.await;
            let _ = window.update(cx, |_, window, cx| {
                let _ = this.update(cx, |w, cx| {
                    // Made here meanwhile (`settle_tree_writes`): the rows are that library's.
                    if w.tree_writes.epoch != epoch {
                        return;
                    }
                    w.tree_writes.pending.pop_front();
                    w.tree_writes.saving = false;
                    w.tree_write_done(&key, n, write, done, window, cx);
                    w.save_next_tree_write(cx);
                    cx.notify();
                });
            });
        })
        .detach();
    }

    /// `save_next_tree_write` for a move from top-level folder `from` into `to`: a writer of each
    /// (`Store::move_across`), both listed afterwards and taken over.
    fn save_cross_write(
        &mut self,
        m: PendingMove,
        from: String,
        to: String,
        cx: &mut Context<Self>,
    ) {
        let mut writers = self.store.writers(&[from.clone(), to.clone()]);
        if writers.len() != 2 {
            self.tree_writes.pending.pop_front();
            return self.save_next_tree_write(cx);
        }
        self.tree_writes.saving = true;
        let (epoch, window) = (self.tree_writes.epoch, self.window);
        let (parent, before) = (
            self.store
                .real_parent(m.parent.as_deref())
                .map(str::to_string),
            self.store
                .real_parent(m.before.as_deref())
                .map(str::to_string),
        );
        let id = m.id.clone();
        let task = cx.background_executor().spawn(async move {
            #[cfg(feature = "devtools")]
            if let Some(ms) = std::env::var("FDL_TREE_WRITE_DELAY")
                .ok()
                .and_then(|v| v.parse().ok())
            {
                std::thread::sleep(Duration::from_millis(ms));
            }
            let (mut b, mut a) = (writers.pop().unwrap(), writers.pop().unwrap());
            let journal = b.2.track_file_changes();
            let result = a.2.move_across(
                &mut b.2,
                &id,
                parent.as_deref(),
                crate::store::Place::Before(before),
            );
            let mut warnings = vec![];
            let lists = [a, b]
                .into_iter()
                .map(|(k, n, mut w)| {
                    let e = w.list();
                    warnings.extend(w.take_warnings());
                    (k, n, w, e)
                })
                .collect();
            Crossed {
                result,
                lists,
                changes: journal.take(),
                warnings,
            }
        });
        cx.spawn(async move |this, cx| {
            let done = task.await;
            let _ = window.update(cx, |_, _, cx| {
                let _ = this.update(cx, |w, cx| {
                    if w.tree_writes.epoch != epoch {
                        return;
                    }
                    w.tree_writes.pending.pop_front();
                    w.tree_writes.saving = false;
                    w.cross_write_done(&m, &from, &to, done, cx);
                    w.save_next_tree_write(cx);
                    cx.notify();
                });
            });
        })
        .detach();
    }

    /// A move into another top-level folder landed (or failed): both libraries take over what
    /// their writers read and wrote; the rows are theirs. A failed one's rows are back where they were.
    fn cross_write_done(
        &mut self,
        m: &PendingMove,
        from: &str,
        to: &str,
        done: Crossed,
        cx: &mut Context<Self>,
    ) {
        let Crossed {
            result,
            lists,
            changes,
            warnings,
        } = done;
        for warning in warnings {
            crate::logging::write(&warning);
        }
        for (key, n, writer, entries) in lists {
            self.entries
                .set(self.store.adopt_written(&key, n, writer, entries));
        }
        self.tops_moved(cx);
        self.store.moved_across();
        match result {
            Ok(moved) => {
                self.graph_paths_changed(cx);
                self.batch_wrote(m, &changes, Some((from, to)));
                self.cross_tree_history(m.history, from, to, &m.id, &moved, changes);
                self.moved_open_document(&m.id, &moved, from, to, None, cx);
                self.say_moved(m, moved.new_id(&m.id), cx);
            }
            Err(e) => {
                if !self.partly_moved(m.history, from, to, &e, cx) {
                    self.reapply_pending_tree_writes();
                    let dest = top_label(to);
                    self.move_refused(m, &e, Some(&dest), cx);
                }
            }
        }
        self.sort();
        self.sync_sub_pages(cx);
    }

    /// A folder that moved but for what changed while it was going (`MovedExcept`): it is in both
    /// folders now, so its open notes are handed on, there is no Undo, and the toast says just
    /// that. False: `e` is another failure.
    fn partly_moved(
        &mut self,
        history: u64,
        from: &str,
        to: &str,
        e: &anyhow::Error,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(part) = e.downcast_ref::<crate::store::MovedExcept>() else {
            return false;
        };
        crate::logging::write(&format!("Moving a folder left some of it behind: {e}"));
        for batch in self.tree_writes.batches.values_mut() {
            batch.rewrite = true;
        }
        self.forget_file_change(history);
        self.reapply_pending_tree_writes();
        self.graph_paths_changed(cx);
        self.moved_open_document(part.id(), part.moved(), from, to, Some(part.went()), cx);
        self.show_toast_kind(ToastKind::Error, &part.to_string(), cx);
        true
    }

    /// The open document went to another top-level folder with `id` (itself, or a folder
    /// it is in): its editor's baseline goes along, and the next look at the file
    /// (`refresh_external`) takes in what the move rewrote in it. `went`: of a folder that moved
    /// in part, the ids that left.
    pub(crate) fn moved_open_document(
        &mut self,
        id: &str,
        moved: &Moved,
        from: &str,
        to: &str,
        went: Option<&[String]>,
        cx: &mut Context<Self>,
    ) {
        // What a window has under an id that changed is shown under the new one: the old one
        // names another note there, or none.
        let renamed_ids = moved.renamed();
        let renamed = |k: &EntryKey| {
            let new = moved.new_id(k.id());
            (k.folder() == from && new != k.id()).then(|| EntryKey::new(to, new))
        };
        // A copy's comments are in a log under a new id, which a reader open on `to` has not read.
        let copied = moved.copied_logs();
        for peer in Self::other_workspaces(cx) {
            peer.update(cx, |w, cx| {
                w.reader.take_logs(to, copied);
                w.follow_new_ids(&renamed, cx);
            });
        }
        self.reader.take_logs(to, copied);
        self.follow_new_ids(&renamed, cx);
        // Every window's note, not only this one's: without its text in `to`, another window's save
        // would be refused. Notes no window shows are found in `to` from here on too.
        let open_in = |w: &Workspace| {
            let c = w.current.as_deref()?;
            Some((w.store.opened_key(c), w.unsaved))
        };
        let mut notes: Vec<(EntryKey, bool)> = Self::other_workspaces(cx)
            .iter()
            .filter_map(|w| open_in(w.read(cx)))
            .collect();
        notes.extend(open_in(self));
        self.store.follow_across(from, to, renamed_ids);
        // Those with edits first: the text handed over is taken once.
        notes.sort_by_key(|(_, unsaved)| !unsaved);
        let listed = self.entries_in(to);
        let moved = crate::tree::Tree::new(&listed).subtree(moved.new_id(id));
        for (open, unsaved) in notes {
            // A namesake open in a third folder stays where it is.
            if open.folder() != from && open.folder() != to {
                continue;
            }
            let open = open.id();
            let gone = match went {
                Some(went) => went.iter().any(|id| id == open),
                None => {
                    let row = self.row_of_key(&EntryKey::new(to, open));
                    moved.iter().any(|m| m == row.id())
                }
            };
            if gone {
                self.store.hand_loaded(from, to, open, unsaved);
            }
        }
    }

    fn tree_write_done(
        &mut self,
        key: &str,
        n: u64,
        write: TreeWrite,
        done: Written,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let was = self.graph_paths();
        let Written {
            result,
            entries,
            changes,
            writer,
            warnings,
        } = done;
        for warning in warnings {
            crate::logging::write(&warning);
        }
        match (&write, result) {
            (TreeWrite::Move(m), Ok(())) => {
                self.graph_paths_changed(cx);
                self.tree_move_written(m, changes);
                // Into another folder: the library takes over the writer, so paths are right from here on.
                if let Some(entries) = entries {
                    self.entries
                        .set(self.store.adopt_written(key, n, writer, entries));
                    self.sort();
                    self.sync_sub_pages(cx);
                    self.tops_moved(cx);
                }
                self.say_moved(m, &m.id, cx);
            }
            (TreeWrite::Move(m), Err(e)) => {
                // Restore only hierarchy, preserving edits made while the write was pending.
                if let Some(restored) = entries.map(|r| self.store.merge_entries(key, r)) {
                    for entry in self.entries.edit().iter_mut() {
                        let same = |e: &&Entry| e.id == entry.id && e.top == entry.top;
                        if let Some(saved) = restored.iter().find(same) {
                            entry.meta.parent = saved.meta.parent.clone();
                            entry.meta.order = saved.meta.order;
                            entry.meta.top_order = saved.meta.top_order;
                        }
                    }
                }
                self.reapply_pending_tree_writes();
                self.sync_sub_pages(cx);
                let dest = self.move_dest_label(m.parent.as_deref(), &m.id);
                self.move_refused(m, &e, dest.as_deref(), cx);
            }
            (TreeWrite::Rename(r), result) => {
                if result.is_ok() {
                    self.graph_paths_changed(cx);
                }
                // The library takes over what the writer read and wrote, so paths are right from here on.
                if let Some(entries) = entries {
                    self.entries
                        .set(self.store.adopt_written(key, n, writer, entries));
                    self.tops_moved(cx);
                }
                let open = self.is_open_key(&EntryKey::new(key, &r.id));
                if open && result.is_ok() {
                    // The open note was renamed on disk: the reader's mirror takes the
                    // new name now, from the entry list (the one owner), not at the
                    // next typing pause.
                    self.reader_name_landed(&r.id);
                }
                match (&r.gesture, result) {
                    (Some(g), Ok(())) => {
                        self.confirm_tree_history(g.history, changes);
                        // The open document's file has the new title now: its next save is against that.
                        if open {
                            let _ = self
                                .store
                                .accept_file_title(&self.store.key(&r.id), &r.title);
                        }
                    }
                    (Some(g), Err(e)) => {
                        self.forget_file_change(g.history);
                        self.rename_undone(r, g, cx);
                        // Back to the field with what was typed, unless the row was renamed again since.
                        let again = self.tree_writes.pending.iter().any(|w| matches!(w, TreeWrite::Rename(next) if next.id == r.id && next.top == r.top && next.gesture.is_some()));
                        if !again && self.rename.is_none() && self.entry_at(&g.row).is_some() {
                            self.start_rename_row(&g.row, window, cx);
                            if let Some(field) = self.rename.as_ref().map(|n| n.field.clone()) {
                                field.update(cx, |f, cx| {
                                    f.set_text(&r.title, cx);
                                    f.select_all_text(cx);
                                });
                            }
                        }
                        self.show_toast_kind(ToastKind::Error, &rename_failed(&e), cx);
                    }
                    (None, Ok(())) => {}
                    (None, Err(e)) => {
                        self.title_not_followed(&r.id);
                        self.show_toast_kind(ToastKind::Error, &name_not_followed(&e), cx)
                    }
                }
                self.sort();
                self.sync_sub_pages(cx);
            }
        }
        self.graph_follow_moves(was, cx);
        // A shared note, or one that goes with it, is somewhere else now.
        self.share_listed(cx);
    }

    /// What a move wrote takes the place of what the rows recorded for it.
    fn tree_move_written(&mut self, m: &PendingMove, changes: Vec<FileDelta>) {
        self.batch_wrote(m, &changes, None);
        if m.joined {
            self.join_tree_history(m.history, changes)
        } else {
            self.confirm_tree_history(m.history, changes)
        }
    }

    /// A 重命名 that failed: the open document shows its old title again (the rows are the library's already).
    fn rename_undone(&mut self, r: &PendingRename, g: &RenameGesture, cx: &mut Context<Self>) {
        if self.is_renamed_note(r) {
            self.take_file_title(&g.was, cx);
        }
    }

    /// Make every pending write now, on the window's thread, for what cannot
    /// wait behind them. The one on its way is waited for at the library's
    /// lock and made again, which changes nothing: writes go by id, and a
    /// page already named or placed so stays as it is.
    pub(crate) fn settle_tree_writes(&mut self, cx: &mut Context<Self>) {
        // After a data removal the removal already settled these; writing
        // again would recreate the removed folder's state.
        if cx.try_global::<crate::app::DataRemoved>().is_some() {
            return;
        }
        if !self.tree_writes_pending() {
            return;
        }
        self.tree_writes.epoch += 1;
        self.tree_writes.saving = false;
        let was = self.graph_paths();
        let mut landed = vec![];
        for write in std::mem::take(&mut self.tree_writes.pending) {
            let journal = self.store.track_file_changes();
            if let TreeWrite::Move(m) = &write
                && let Some((from, to)) = self.move_crossing(m)
            {
                let (parent, before) = (
                    self.store
                        .real_parent(m.parent.as_deref())
                        .map(str::to_string),
                    self.store
                        .real_parent(m.before.as_deref())
                        .map(str::to_string),
                );
                // A move that names anew is never on a writer's way, so its failure stands.
                let beside = self.takes_new_id(m);
                let mut result = self.store.move_across(
                    &from,
                    &to,
                    &m.id,
                    parent.as_deref(),
                    crate::store::Place::Before(before),
                );
                // The writer on its way made it already: the page is there.
                if result.is_err() && !beside {
                    self.store.list();
                    if self.store.top_of(&m.id).as_deref() == Some(to.as_str()) {
                        result = Ok(Moved::kept(&m.id));
                    }
                }
                let changes = journal.take();
                match result {
                    Ok(moved) => {
                        self.batch_wrote(m, &changes, Some((&from, &to)));
                        if !changes.is_empty() {
                            self.cross_tree_history(m.history, &from, &to, &m.id, &moved, changes);
                        }
                        self.moved_open_document(&m.id, &moved, &from, &to, None, cx);
                        landed.push((m.clone(), moved.new_id(&m.id).to_string()));
                    }
                    Err(e) => {
                        if !self.partly_moved(m.history, &from, &to, &e, cx) {
                            let dest = top_label(&to);
                            self.move_refused(m, &e, Some(&dest), cx);
                        }
                    }
                }
                continue;
            }
            let result = self.tree_write_place(&write).and_then(|(parent, before)| {
                let made = |s: &mut Store| {
                    Self::write_tree(s, &write, parent.as_deref(), before.as_deref())
                };
                match &write {
                    TreeWrite::Rename(PendingRename { top: Some(top), .. })
                    | TreeWrite::Move(PendingMove { top: Some(top), .. }) => {
                        self.store.with_top(top, made)
                    }
                    _ => self.store.with(Some(&self.store.key(write.id())), made),
                }
            });
            let changes = journal.take();
            match (result, &write) {
                // Nothing recorded: the writer on its way had made it; what the rows recorded stands.
                (Ok(()), TreeWrite::Move(m)) => {
                    if changes.is_empty() {
                        self.batch_wrote(m, &changes, None);
                    } else {
                        self.tree_move_written(m, changes);
                    }
                    landed.push((m.clone(), m.id.clone()));
                }
                (Ok(()), TreeWrite::Rename(r)) => {
                    if !changes.is_empty() {
                        self.confirm_tree_history(write.history(), changes);
                    }
                    if self.is_renamed_note(r) {
                        self.reader_name_landed(&r.id);
                    }
                }
                (Err(e), TreeWrite::Rename(r)) => {
                    self.forget_file_change(write.history());
                    match &r.gesture {
                        Some(g) => self.rename_undone(r, g, cx),
                        None => self.title_not_followed(&r.id),
                    }
                    self.show_toast_kind(
                        ToastKind::Error,
                        &if r.gesture.is_some() {
                            rename_failed(&e)
                        } else {
                            name_not_followed(&e)
                        },
                        cx,
                    );
                }
                (Err(e), TreeWrite::Move(m)) => {
                    let dest = self.move_dest_label(m.parent.as_deref(), &m.id);
                    self.move_refused(m, &e, dest.as_deref(), cx);
                }
            }
        }
        self.say_batches(cx);
        self.entries.set(self.store.list());
        for (m, id) in &landed {
            self.say_moved(m, id, cx);
        }
        self.graph_follow_moves(was, cx);
        self.sort();
        self.sync_sub_pages(cx);
        self.run_after_tree_writes(cx);
        cx.notify();
    }

    /// The open document's autosave holds off while a write is on its way (it may move the file).
    /// Woken by completion, not a timer: a guard drop calls
    /// `SharedStore::wake_file_task_waiters`, and a window whose tree writes land calls it
    /// too (`run_after_tree_writes`), so this awaits that signal and re-checks (A07-10).
    pub(crate) async fn tree_writes_landed(this: &WeakEntity<Self>, cx: &mut AsyncWindowContext) {
        loop {
            let registered = this.update(cx, |w, _| {
                if !(w.store.file_task_busy() || w.tree_writes_pending()) {
                    return None;
                }
                Some(w.store.file_task_waiter())
            });
            let Some(waiter) = registered.ok().flatten() else {
                return;
            };
            if waiter.await.is_err() {
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{batch_failed, moved_line};
    use crate::note_name::{Named, NoteName};

    #[test]
    fn a_move_says_the_new_name_when_the_folder_had_one_like_it() {
        let name = |text: &str, by| NoteName {
            text: text.to_string().into(),
            by,
        };
        let title = |text| name(text, Named::Title);
        for (was, now, said) in [
            (title("Beta"), title("Beta"), "Moved “Beta” to Notes"),
            (
                title("Beta"),
                title("Beta (2)"),
                "Moved “Beta” to Notes as “Beta (2)”",
            ),
            // the number is not shown on a note without a title, so there is nothing to say
            (
                name("Untitled", Named::Blank),
                name("Untitled", Named::Blank),
                "Moved “Untitled” to Notes",
            ),
        ] {
            assert_eq!(moved_line(&was, Some(&now), "Notes"), said);
        }
    }

    #[test]
    fn a_batch_says_its_refusals_once() {
        let why = |reasons: &[&str]| reasons.iter().map(ToString::to_string).collect::<Vec<_>>();
        assert_eq!(batch_failed(3, &why(&[])), None, "all moved");
        assert_eq!(
            batch_failed(2, &why(&["Taken.", "Taken."])).as_deref(),
            Some("Couldn't move these notes. Taken.")
        );
        assert_eq!(
            batch_failed(3, &why(&["Taken."])).as_deref(),
            Some("Moved 2 of 3. Taken.")
        );
        assert_eq!(
            batch_failed(2, &why(&["Taken: a.md", "Taken: b.md"])).as_deref(),
            Some("Couldn't move these notes. Taken"),
            "one reason, two files"
        );
        assert_eq!(
            batch_failed(2, &why(&["Taken.", "Gone."])).as_deref(),
            Some("Moved 0 of 2. Taken.")
        );
    }
}
