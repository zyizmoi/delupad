//! The top-level folders the windows share: every top-level folder's library behind one
//! handle. A call about a document goes to the top-level folder it is in; a new one goes
//! into its folder's top-level folder, else the top-level folder of the document in front (`active`),
//! else the first top-level folder. Links stay inside one (the retired design notes, W6); a
//! page or folder moved into another is handed from one library to the other (`move_across`).

use crate::model::Document;
use crate::store::*;
use anyhow::Result;
use delu_doc::top_folders::{AddError, RenameError, TopFolder, TopFolders};
use delu_doc::vfs::PathExt as _;
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

struct Shared {
    tops: TopFolders,
    active: Option<String>,
    /// Each top-level folder's entries and 回收站 as last listed, so a background writer's
    /// list (one top-level folder's) can stand in for that top-level folder among the others.
    entries: Vec<(String, Vec<Entry>)>,
    trash: Vec<(String, Vec<TrashEntry>)>,
    /// `Store::set_place_by_hand` for every top-level folder, also those opened later.
    place_by_hand: bool,
    /// The first listing is still running off the main thread (`loading`):
    /// listing here reads no document, and whether anything was listed
    /// (after a write) meanwhile.
    loading: bool,
    listed_meanwhile: bool,
    /// `begin_relist` until `end_relist`.
    relisting: bool,
    /// Top-level folders that moved with a folder of another (`follow`), for the windows (`take_moved`).
    moved: Vec<String>,
    /// The top-level folder each window's note under an id was opened from (`choose`): two folders
    /// can hold one id, and the calls that name a note by id alone then go to that folder.
    chosen: HashMap<(usize, String), String>,
    /// The last such choice of any window, for a window that made none of its own.
    chosen_last: HashMap<String, String>,
    /// Each folder's library id, by folder key (`SharedStore::library_id_of`).
    #[cfg(not(target_family = "wasm"))]
    libraries: HashMap<String, String>,
    /// Handles made by `for_window` so far.
    windows: usize,
}

impl Shared {
    /// The top-level folder `id` is in, for window `window`: the one its note was opened from,
    /// else wherever it is found.
    fn home(&mut self, window: usize, id: &str) -> Option<String> {
        let chosen = self
            .chosen
            .get(&(window, id.to_string()))
            .or_else(|| self.chosen_last.get(id))
            // A folder taken out of the sidebar is not where anything is.
            .filter(|k| self.tops.folder(k).is_some())
            .cloned();
        match chosen {
            Some(from) => Some(self.moved_outside(id, &from).unwrap_or(from)),
            None => self.tops.owner(id),
        }
    }
    /// Where the note chosen in folder `from` went, when another program (the `delu` command)
    /// moved it: what was chosen follows, and saves with it. Only when nothing can be mistaken:
    /// `from` no longer has it, exactly one other folder holds the id, and the text there is the
    /// one that was opened. With other holders of the id but no such match, `from` lets go of the
    /// opened text: its save is refused rather than making the file again.
    fn moved_outside(&mut self, id: &str, from: &str) -> Option<String> {
        if self.tops.store(from).is_none_or(|s| s.has(id)) {
            return None;
        }
        let others: Vec<String> = self
            .tops
            .folders
            .iter()
            .filter(|r| r.key != from && r.store.as_ref().is_some_and(|s| s.has(id)))
            .map(|r| r.key.clone())
            .collect();
        if others.is_empty() {
            return None;
        }
        let opened = self.tops.store(from)?.baseline_text(id)?;
        let same = |new: &mut Store| match new.baseline_text(id) {
            // A window has that folder's note open: only the very same text can be shared.
            Some(held) => held == opened,
            None => {
                new.disk_text(id).is_ok_and(|t| t == opened) && new.load_for_edit(id, false).is_ok()
            }
        };
        let to = match others.as_slice() {
            [to] if self.tops.store(to).is_some_and(&same) => to,
            _ => {
                self.tops.store(from)?.forget_loaded(id);
                return None;
            }
        };
        for ((_, i), folder) in &mut self.chosen {
            if i == id && folder == from {
                folder.clone_from(to);
            }
        }
        if let Some(folder) = self.chosen_last.get_mut(id)
            && folder == from
        {
            folder.clone_from(to);
        }
        Some(to.clone())
    }
    /// The choices of notes that went from folder `from` to `to` follow them. Not one named anew
    /// (`renamed`: old to new): its old id is another note's there.
    fn retarget(&mut self, from: &str, to: &str, renamed: &[(String, String)]) {
        let chosen = self.chosen.iter_mut().map(|((_, id), f)| (id.as_str(), f));
        let last = self.chosen_last.iter_mut().map(|(id, f)| (id.as_str(), f));
        for (id, folder) in chosen.chain(last) {
            if folder == from
                && !renamed.iter().any(|(old, _)| old == id)
                && !self.tops.store(from).is_some_and(|s| s.has(id))
                && self.tops.store(to).is_some_and(|s| s.has(id))
            {
                *folder = to.to_string();
            }
        }
    }
}

#[derive(Clone)]
pub struct SharedStore(
    Rc<RefCell<Shared>>,
    Arc<AtomicBool>,
    /// Tasks waiting for the file-task flag (and tree writes) to clear, woken
    /// when a guard drops or a window reports its tree writes landed: no timer
    /// polling (A07-10).
    Arc<std::sync::Mutex<Vec<futures::channel::oneshot::Sender<()>>>>,
    /// Which window's handle this is (`for_window`); 0 for the app's own.
    usize,
    /// The one note this handle is pinned to (`at`).
    Option<Rc<EntryKey>>,
);
pub struct FileTaskGuard(
    Arc<AtomicBool>,
    Arc<std::sync::Mutex<Vec<futures::channel::oneshot::Sender<()>>>>,
);

impl Drop for FileTaskGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
        let waiters: Vec<futures::channel::oneshot::Sender<()>> = {
            let mut w = self
                .1
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            std::mem::take(&mut *w)
        };
        for tx in waiters {
            let _ = tx.send(());
        }
    }
}

/// With two or more top-level folders, each shows as a row at the top of the sidebar's
/// tree, its own top level inside it; this is that row's id. Only the
/// window sees these rows: a library is handed its own top level (`None`).
const TOP_ROW: &str = "top:";
pub fn top_row(key: &str) -> String {
    format!("{TOP_ROW}{key}")
}
/// The top-level folder whose row `id` is.
pub fn top_of_row(id: &str) -> Option<&str> {
    id.strip_prefix(TOP_ROW)
}

/// The folder `key` names; none for one of an id that no folder has.
fn folder_of(key: &EntryKey) -> Option<String> {
    (!key.folder().is_empty()).then(|| key.folder().to_string())
}

/// `s` takes over `writer`, which listed `entries`: those, or its own listing when an open note
/// kept an entry the writer did not know.
fn take_over(s: &mut Store, writer: Store, entries: Vec<Entry>) -> Vec<Entry> {
    if s.adopt(writer) { s.list() } else { entries }
}

/// Said when something needs a top-level folder and none is open (or can be).
pub fn no_folder() -> anyhow::Error {
    anyhow::anyhow!(
        "{}",
        crate::settings::tr("还没有打开任何文件夹", "No folder is open yet")
    )
}

impl gpui::Global for SharedStore {}
/// Each folder's Trash is listed newest first; together they are too. Rows deleted in one
/// second keep their folder's order (the sort is stable).
fn newest_first(rows: &mut [TrashEntry]) {
    rows.sort_by_key(|t| std::cmp::Reverse(t.deleted));
}

impl SharedStore {
    pub fn open() -> Self {
        Self::with_top_folders(TopFolders::load())
    }
    pub fn with_top_folders(tops: TopFolders) -> Self {
        let s = Self(
            Rc::new(RefCell::new(Shared {
                tops,
                active: None,
                entries: vec![],
                trash: vec![],
                place_by_hand: true,
                loading: false,
                listed_meanwhile: false,
                relisting: false,
                moved: vec![],
                chosen: HashMap::new(),
                chosen_last: HashMap::new(),
                #[cfg(not(target_family = "wasm"))]
                libraries: HashMap::new(),
                windows: 0,
            })),
            Arc::new(AtomicBool::new(false)),
            Arc::new(std::sync::Mutex::new(vec![])),
            0,
            None,
        );
        if let Some(r) = s.0.borrow().tops.first() {
            Store::set_active_dir(&r.path);
        }
        s.folders_changed();
        s
    }
    /// A handle for one window: what it opens is remembered apart from other windows'.
    pub fn for_window(&self) -> Self {
        let mut s = self.clone();
        let mut sh = self.0.borrow_mut();
        sh.windows += 1;
        s.3 = sh.windows;
        s
    }
    /// The note `key` is the one this window has under its id from here on.
    pub fn choose(&self, key: &EntryKey) {
        let mut sh = self.0.borrow_mut();
        let (id, folder) = (key.id().to_string(), key.folder().to_string());
        sh.chosen.insert((self.3, id.clone()), folder.clone());
        sh.chosen_last.insert(id, folder);
    }
    /// A handle for one row: under `key`'s id it reaches `key`'s folder and no other, whatever
    /// note this window has open under that id. Other ids route as usual.
    pub fn at(&self, key: &EntryKey) -> Self {
        let mut s = self.clone();
        s.4 = Some(Rc::new(key.clone()));
        s
    }
    /// The folder and id of the note this window means by `id`.
    pub fn key(&self, id: &str) -> EntryKey {
        EntryKey::new(&self.top_of(id).unwrap_or_default(), id)
    }
    /// `key`, but of the folder the open note was taken from: not followed anywhere, for a note
    /// whose file has just gone.
    pub fn opened_key(&self, id: &str) -> EntryKey {
        let chosen = {
            let sh = self.0.borrow();
            sh.chosen
                .get(&(self.3, id.to_string()))
                .or_else(|| sh.chosen_last.get(id))
                .cloned()
        };
        chosen.map_or_else(|| self.key(id), |folder| EntryKey::new(&folder, id))
    }
    fn home(&self, sh: &mut Shared, id: &str) -> Option<String> {
        match &self.4 {
            Some(k) if k.id() == id => sh.tops.folder(k.folder()).map(|_| k.folder().to_string()),
            _ => sh.home(self.3, id),
        }
    }
    /// Notes went from folder `from` to `to`: what windows chose of them is there now.
    pub fn follow_across(&self, from: &str, to: &str, renamed: &[(String, String)]) {
        let mut sh = self.0.borrow_mut();
        // A choice of what was named anew is of nothing now.
        let gone = |id: &str, folder: &str| folder == from && renamed.iter().any(|r| r.0 == id);
        sh.chosen.retain(|(_, id), folder| !gone(id, folder));
        sh.chosen_last.retain(|id, folder| !gone(id, folder));
        sh.retarget(from, to, renamed);
    }
    /// After top-level folders came or went: whether there is a top-level folder's look to use.
    fn folders_changed(&self) {
        crate::settings::set_has_folders(self.0.borrow().tops.first().is_some());
    }
    pub fn file_task_busy(&self) -> bool {
        self.1.load(Ordering::Acquire)
    }
    pub fn begin_file_task(&self) -> Option<FileTaskGuard> {
        self.1
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Relaxed)
            .is_ok()
            .then(|| FileTaskGuard(self.1.clone(), self.2.clone()))
    }
    /// A receiver woken when the current file task ends (its guard drops) or a
    /// window reports its tree writes landed (`wake_file_task_waiters`): the
    /// completion signal `tree_writes_landed` awaits instead of polling.
    pub fn file_task_waiter(&self) -> futures::channel::oneshot::Receiver<()> {
        let (tx, rx) = futures::channel::oneshot::channel();
        let mut w = self
            .2
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        w.push(tx);
        rx
    }
    /// Wake every file-task waiter: a window calls this when its tree writes
    /// land, so an autosave waiting on tree writes plus a file task re-checks
    /// both instead of waking on a timer (A07-10).
    pub fn wake_file_task_waiters(&self) {
        let waiters: Vec<futures::channel::oneshot::Sender<()>> = {
            let mut w = self
                .2
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            std::mem::take(&mut *w)
        };
        for tx in waiters {
            let _ = tx.send(());
        }
    }

    // ---- top-level folders

    /// The top-level folders, in sidebar order: (key, name, path, error).
    pub fn top_folders(&self) -> Vec<(String, String, PathBuf, Option<String>)> {
        self.0
            .borrow()
            .tops
            .folders
            .iter()
            .map(|r: &TopFolder| (r.key.clone(), r.name(), r.path.clone(), r.error.clone()))
            .collect()
    }
    /// Which of `entries` are the same file again through a nested top-level folder (`TopFolders::twins`):
    /// what lists every top-level folder at once shows each file once, `prefer`'s first.
    pub fn twins(&self, entries: &[Entry], prefer: &str) -> Vec<bool> {
        self.0.borrow().tops.twins(entries, prefer)
    }
    /// Whether `dir` may be added as a top-level folder (`TopFolders::check`); nothing changes.
    pub fn check_folder(&self, dir: &Path) -> std::result::Result<PathBuf, AddError> {
        self.0.borrow().tops.check(dir)
    }
    pub fn add_folder(&self, dir: &Path) -> std::result::Result<String, AddError> {
        let r = self.0.borrow_mut().tops.add(dir);
        self.folders_changed();
        r
    }
    /// The user chose `dir` again, a folder that needs permission (`TopFolders::regrant`): its key when it opened.
    pub fn regrant_folder(&self, dir: &Path) -> Option<String> {
        let key = self.0.borrow_mut().tops.regrant(dir);
        if key.is_some() {
            self.folders_changed();
        }
        key
    }
    /// The names of the folders whose permission is gone (`TopFolder::needs_access`).
    /// With whether any of them is a first grant (the list came across from before the sandbox).
    pub fn folders_needing_access(&self) -> (Vec<String>, bool) {
        let sh = self.0.borrow();
        let lost = sh.tops.folders.iter().filter(|r| r.needs_access);
        (
            lost.clone().map(|r| r.name()).collect(),
            lost.clone().any(|r| r.first_grant),
        )
    }
    pub fn remove_folder(&self, key: &str) -> Result<()> {
        let mut sh = self.0.borrow_mut();
        if let Some(s) = sh.tops.store(key) {
            let _ = s.flush_view_state();
        }
        sh.tops.remove(key)?;
        if sh.active.as_deref() == Some(key) {
            sh.active = None;
            if let Some(r) = sh.tops.first() {
                Store::set_active_dir(&r.path);
            }
        }
        drop(sh);
        self.folders_changed();
        Ok(())
    }
    pub fn retry_folder(&self, key: &str) {
        self.0.borrow_mut().tops.retry(key)
    }
    /// `folders.json` as it is now against the list here: top-level folders another program
    /// (the `delu` CLI) added there, and the keys of those it removed (`TopFolders::changed_elsewhere`).
    #[cfg(not(target_family = "wasm"))]
    pub fn changed_elsewhere(
        &self,
        now: &[delu_doc::top_folders::TopFolderEntry],
    ) -> (Vec<delu_doc::top_folders::TopFolderEntry>, Vec<String>) {
        self.0.borrow().tops.changed_elsewhere(now)
    }
    /// Top-level folders another program added to the list, opened here; their keys.
    #[cfg(not(target_family = "wasm"))]
    pub fn adopt_folders(&self, added: Vec<delu_doc::top_folders::TopFolderEntry>) -> Vec<String> {
        let keys = added.iter().map(|e| e.key.clone()).collect();
        for e in added {
            self.0.borrow_mut().tops.adopt(e);
        }
        self.folders_changed();
        keys
    }
    /// The top-level folders the window shows: those open (one gone from the disk is not shown).
    pub fn shown_tops(&self) -> Vec<(String, String, PathBuf, Option<String>)> {
        self.top_folders()
            .into_iter()
            .filter(|r| r.3.is_none())
            .collect()
    }
    /// Each top-level folder against the disk: one whose folder is gone (no `.delu/library/format.json`
    /// any more) closes and leaves the window; one gone before that is back opens again.
    /// The keys lost and found.
    #[cfg(not(target_family = "wasm"))]
    pub fn check_presence(&self) -> (Vec<String>, Vec<String>) {
        let mut sh = self.0.borrow_mut();
        let here = |p: &Path| {
            p.join(crate::store::INTERNAL)
                .join("format.json")
                .fs_exists()
        };
        let lost: Vec<String> = sh
            .tops
            .folders
            .iter()
            .filter(|r| r.store.is_some() && !here(&r.path))
            .map(|r| r.key.clone())
            .collect();
        let back: Vec<String> = sh
            .tops
            .folders
            .iter()
            .filter(|r| r.store.is_none() && here(&r.path))
            .map(|r| r.key.clone())
            .collect();
        for k in &lost {
            sh.tops.lose(
                k,
                crate::settings::tr(
                    "文件夹不在原来的位置了",
                    "The folder is no longer where it was",
                )
                .to_string(),
            );
            sh.entries.retain(|(e, _)| e != k);
        }
        for k in &back {
            sh.tops.retry(k);
        }
        let back = back
            .into_iter()
            .filter(|k| sh.tops.store(k).is_some())
            .collect();
        (lost, back)
    }
    /// The window's rows from what was last listed, without reading the disk.
    pub fn listed_rows(&self) -> Vec<Entry> {
        let all: Vec<Entry> = self
            .0
            .borrow()
            .entries
            .iter()
            .flat_map(|(_, v)| v.iter().cloned())
            .collect();
        self.with_top_rows(all)
    }
    /// 重命名 a top-level folder: its folder on disk (2.11). Ids and the key stay.
    pub fn rename_folder_top(
        &self,
        key: &str,
        name: &str,
    ) -> std::result::Result<PathBuf, RenameError> {
        let mut sh = self.0.borrow_mut();
        let r = sh.tops.rename(key, name);
        // Writing `folders.json` points `active_dir` at the first top-level folder; the one in front stays in front.
        let front = sh
            .active
            .clone()
            .and_then(|k| {
                sh.tops
                    .folder(&k)
                    .filter(|r| r.store.is_some())
                    .map(|r| r.path.clone())
            })
            .or_else(|| sh.tops.first().map(|r| r.path.clone()));
        if let Some(p) = front {
            Store::set_active_dir(&p);
        }
        r
    }
    /// The top-level folders in the order of `keys` (`TopFolders::arrange`); the one in front stays in front.
    pub fn arrange_tops(&self, keys: &[String]) -> Result<()> {
        let mut sh = self.0.borrow_mut();
        let r = sh.tops.arrange(keys);
        let front = sh
            .active
            .clone()
            .and_then(|k| {
                sh.tops
                    .folder(&k)
                    .filter(|r| r.store.is_some())
                    .map(|r| r.path.clone())
            })
            .or_else(|| sh.tops.first().map(|r| r.path.clone()));
        if let Some(p) = front {
            Store::set_active_dir(&p);
        }
        r
    }
    pub fn can_rename_folder_top(&self, key: &str) -> bool {
        self.0.borrow().tops.can_rename(key)
    }
    pub fn folder_top_keeps_name(&self, key: &str) -> bool {
        self.0.borrow().tops.keeps_name(key)
    }
    /// Where a 快速笔记 goes: the top-level folder picked in Settings while it is open, else the first open one.
    pub fn quick_note_folder(&self) -> Option<String> {
        self.0
            .borrow()
            .tops
            .quick_note_folder(&crate::settings::prefs().quick_note_folder)
            .map(|r| r.key.clone())
    }
    pub fn top_path(&self, key: &str) -> Option<PathBuf> {
        self.0.borrow().tops.folder(key).map(|r| r.path.clone())
    }
    /// The top-level folder `id` is in (a top-level folder's row: that top-level folder).
    pub fn top_of(&self, id: &str) -> Option<String> {
        if let Some(k) = top_of_row(id) {
            return Some(k.to_string());
        }
        self.home(&mut self.0.borrow_mut(), id)
    }
    /// The folder of the library note `id` is in, where its pictures are kept and looked for;
    /// the one in front for an id no library holds.
    pub fn library_of(&self, key: &EntryKey) -> PathBuf {
        folder_of(key)
            .and_then(|k| self.top_path(&k))
            .unwrap_or_else(Store::active_dir)
    }
    /// The top-level folder holding `path`, if one is open.
    pub fn folder_of_path(&self, path: &Path) -> Option<String> {
        self.0
            .borrow()
            .tops
            .folder_of_path(path)
            .map(|r| r.key.clone())
    }

    /// The document in front is `id`: new ones without a folder go to its
    /// top-level folder, and images, 数据库 and 画板 resolve against it.
    /// True when that is another top-level folder than before (its look should take over).
    pub fn set_active(&self, key: &EntryKey) -> bool {
        let key = folder_of(key);
        key.is_some_and(|k| self.set_active_top(&k))
    }
    /// `set_active` for top-level folder `key`; true when the top-level folder in front changed.
    pub fn set_active_top(&self, key: &str) -> bool {
        let mut sh = self.0.borrow_mut();
        let Some(path) = sh
            .tops
            .folder(key)
            .filter(|r| r.store.is_some())
            .map(|r| r.path.clone())
        else {
            return false;
        };
        let changed = Store::active_dir() != path;
        Store::set_active_dir(&path);
        sh.active = Some(key.to_string());
        changed
    }
    /// The top-level folder things go to when nothing else says: the active one, else the first.
    pub fn active_top(&self) -> Option<String> {
        let sh = self.0.borrow();
        sh.active
            .clone()
            .filter(|k| sh.tops.folder(k).is_some_and(|r| r.store.is_some()))
            .or_else(|| sh.tops.first().map(|r| r.key.clone()))
    }

    // ---- routing

    /// `f` on the library `id` is in.
    fn on<R>(&self, key: &EntryKey, f: impl FnOnce(&mut Store) -> R) -> Option<R> {
        let r = self.0.borrow_mut().tops.store(key.folder()).map(f);
        self.follow();
        r
    }
    /// What one of two nested top-level folders moved on disk, carried into the other before it
    /// looks (`TopFolders::follow_moves`); a top-level folder moved along waits for the windows.
    pub fn follow(&self) {
        let mut sh = self.0.borrow_mut();
        let moved = sh.tops.follow_moves();
        if moved.is_empty() {
            return;
        }
        if let Some(p) = sh
            .active
            .clone()
            .filter(|k| moved.contains(k))
            .and_then(|k| sh.tops.folder(&k).map(|r| r.path.clone()))
        {
            Store::set_active_dir(&p);
        }
        for k in moved {
            if !sh.moved.contains(&k) {
                sh.moved.push(k);
            }
        }
    }
    /// The top-level folders that moved with a folder of another since last asked (renamed through the one holding them).
    pub fn take_moved(&self) -> Vec<String> {
        std::mem::take(&mut self.0.borrow_mut().moved)
    }
    /// Whether one open top-level folder is inside another.
    pub fn nests(&self) -> bool {
        self.0.borrow().tops.nests()
    }
    /// Whether notes `a` and `b` are one file.
    pub fn same_note(&self, a: &EntryKey, b: &EntryKey) -> bool {
        if a == b {
            return true;
        }
        let (mine, theirs) = (a.id(), b.id());
        let (a, b) = (folder_of(a), folder_of(b));
        if top_of_row(mine).is_some() || top_of_row(theirs).is_some() || !self.nests() {
            return false;
        }
        let mut sh = self.0.borrow_mut();
        let mut at = |key: Option<String>, id: &str| {
            sh.tops
                .store(&key?)
                .and_then(|s| s.file_path(id))
                .map(|p| delu_doc::top_folders::plain(p.fs_canonicalize().unwrap_or(p)))
        };
        let x = at(a, mine);
        x.is_some() && x == at(b, theirs)
    }
    /// `key`'s file in the other top-level folders nested with its own (none when none nest). With
    /// their folders: a third one can hold another note under a twin's id.
    pub fn twin_keys(&self, key: &EntryKey) -> Vec<EntryKey> {
        let id = key.id();
        let mut sh = self.0.borrow_mut();
        if top_of_row(id).is_some() || !sh.tops.nests() {
            return vec![];
        }
        let Some(path) = sh.tops.store(key.folder()).and_then(|s| s.file_path(id)) else {
            return vec![];
        };
        let path = delu_doc::top_folders::plain(path.fs_canonicalize().unwrap_or(path));
        let mut out = vec![];
        for r in sh.tops.folders.iter() {
            let Some(s) = r.store.as_ref() else { continue };
            // Both as the system names them (`\\?\` left off on Windows, links followed): a path, not text.
            let top = delu_doc::top_folders::plain(
                s.top_dir()
                    .fs_canonicalize()
                    .unwrap_or_else(|_| s.top_dir().to_path_buf()),
            );
            let Ok(rel) = path.strip_prefix(&top) else {
                continue;
            };
            let rel = rel
                .components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("/");
            let twins = s.ids_at(&rel).into_iter();
            out.extend(
                twins
                    .map(|id| EntryKey::new(&r.key, &id))
                    .filter(|twin| twin != key),
            );
        }
        out
    }
    /// `key` was just saved: its twins' editors (`twin_keys`) show the same text, so that file is their baseline now.
    pub fn saved(&self, key: &EntryKey) {
        let twins = self.twin_keys(key);
        if twins.is_empty() {
            return;
        }
        let Some(text) = self.on(key, |s| s.baseline_text(key.id())).flatten() else {
            return;
        };
        for twin in twins {
            let _ = self.on(&twin, |s| s.follow_saved(twin.id(), &text));
        }
    }
    /// The open top-level folders inside folders `dirs` (deleted through the one holding them),
    /// off the sidebar; what `put_back` takes to bring them back.
    pub fn take_tops_within(&self, dirs: &[PathBuf]) -> Vec<delu_doc::top_folders::TopFolderEntry> {
        let taken = self.0.borrow_mut().tops.take_within(dirs);
        if taken.is_empty() {
            return taken;
        }
        let mut sh = self.0.borrow_mut();
        sh.entries
            .retain(|(k, _)| !taken.iter().any(|e| e.key == *k));
        if sh
            .active
            .as_ref()
            .is_some_and(|a| taken.iter().any(|e| e.key == *a))
        {
            sh.active = None;
            if let Some(r) = sh.tops.first() {
                Store::set_active_dir(&r.path);
            }
        }
        drop(sh);
        self.folders_changed();
        taken
    }
    /// `take_tops_within`'s top-level folders back (their folders are back, 撤销).
    pub fn put_back(&self, entries: Vec<delu_doc::top_folders::TopFolderEntry>) {
        self.0.borrow_mut().tops.put_back(entries);
        self.folders_changed();
    }
    /// The top-level folders at or under one of folders `dirs`: (key, name).
    pub fn tops_within(&self, dirs: &[PathBuf]) -> Vec<(String, String)> {
        self.0
            .borrow()
            .tops
            .folders
            .iter()
            .filter(|r| dirs.iter().any(|d| r.path.starts_with(d)))
            .map(|r| (r.key.clone(), r.name()))
            .collect()
    }
    fn on_res<R>(&self, key: &EntryKey, f: impl FnOnce(&mut Store) -> Result<R>) -> Result<R> {
        self.on(key, f).unwrap_or_else(|| {
            Err(anyhow::anyhow!(crate::settings::tr(
                "文档或文件夹不存在",
                "This page or folder is no longer here"
            )))
        })
    }
    /// `f` on the library a new entry in `parent` goes to, with `parent` as
    /// that library sees it (a top-level folder's own row is its top level).
    fn put<R>(
        &self,
        parent: Option<&EntryKey>,
        f: impl FnOnce(&mut Store, Option<&str>) -> Result<R>,
    ) -> Result<R> {
        let (key, real) = match parent.and_then(|p| top_of_row(p.id())) {
            Some(k) => (Some(k.to_string()), None),
            None => (
                match parent {
                    Some(p) => folder_of(p),
                    None => self.active_top(),
                },
                parent.map(EntryKey::id),
            ),
        };
        let mut sh = self.0.borrow_mut();
        let by_hand = sh.place_by_hand;
        let s = key.and_then(|k| sh.tops.store(&k)).ok_or_else(no_folder)?;
        s.set_place_by_hand(by_hand);
        f(s, real)
    }
    /// The new entry `made` in `parent`'s folder is what this window means by its id, though
    /// another folder may hold the same one.
    fn chosen_new(&self, parent: Option<&EntryKey>, made: Result<String>) -> Result<String> {
        let id = made?;
        let folder = match parent {
            Some(p) => top_of_row(p.id())
                .map(str::to_string)
                .or_else(|| folder_of(p)),
            None => self.active_top(),
        };
        if let Some(folder) = folder {
            self.choose(&EntryKey::new(&folder, &id));
        }
        Ok(id)
    }
    /// Whether new pages get a hand-order number: only under 手动排序.
    pub fn set_place_by_hand(&self, on: bool) {
        self.0.borrow_mut().place_by_hand = on;
    }
    /// `f` on the library `id` is in, else (no id) the active top-level folder's.
    pub fn with<R>(
        &self,
        key: Option<&EntryKey>,
        f: impl FnOnce(&mut Store) -> Result<R>,
    ) -> Result<R> {
        match key {
            Some(key) => self.on_res(key, f),
            None => self.put(None, |s, _| f(s)),
        }
    }
    /// `f` on every open top-level folder's library.
    pub fn each(&self, mut f: impl FnMut(&mut Store)) {
        for r in self.0.borrow_mut().tops.folders.iter_mut() {
            if let Some(s) = r.store.as_mut() {
                f(s);
            }
        }
    }

    /// The ids of the pages that link to the page named `stem` at `page`, in every open top-level
    /// folder, from the libraries' last listings (`Store::linking_pages`): no file is read.
    pub fn linking_pages(&self, stem: &str, page: &std::path::Path) -> HashSet<String> {
        let sh = self.0.borrow();
        let mut out = HashSet::new();
        for r in &sh.tops.folders {
            if let Some(s) = &r.store {
                out.extend(s.linking_pages(stem, page).into_iter().map(str::to_owned));
            }
        }
        out
    }

    /// What the links of every listed note name, with the top-level folder of each, from the
    /// libraries' last listings (`Store::note_links`): no file is read.
    pub fn note_links(&self) -> Vec<(String, PathBuf, Vec<crate::store::Named>)> {
        let sh = self.0.borrow();
        let stores = sh
            .tops
            .folders
            .iter()
            .filter_map(|r| Some((r, r.store.as_ref()?)));
        stores
            .flat_map(|(r, s)| {
                s.note_links()
                    .map(move |(at, named)| (r.key.clone(), at, named))
            })
            .collect()
    }

    /// `Store::links_stamp` of every open top-level folder.
    pub fn links_stamps(&self) -> Vec<u64> {
        let sh = self.0.borrow();
        let stores = sh.tops.folders.iter().filter_map(|r| r.store.as_ref());
        stores.map(crate::store::Store::links_stamp).collect()
    }

    pub fn take_warnings(&self) -> Vec<String> {
        self.0.borrow_mut().tops.take_warnings()
    }
    pub fn list(&mut self) -> Vec<Entry> {
        let all = {
            let mut sh = self.0.borrow_mut();
            let parse = !sh.loading;
            sh.listed_meanwhile |= !parse;
            let all = sh.tops.list_with(parse);
            let keys: Vec<String> = sh.tops.folders.iter().map(|r| r.key.clone()).collect();
            sh.entries = keys
                .into_iter()
                .map(|k| {
                    let v: Vec<Entry> = all.iter().filter(|e| e.top == k).cloned().collect();
                    (k, v)
                })
                .collect();
            all
        };
        self.with_top_rows(all)
    }
    /// The first listing goes off the main thread: until `end_loading`,
    /// `list` reads no document (one opened from the Finder still works).
    #[cfg(not(target_family = "wasm"))]
    pub fn begin_loading(&self) {
        let mut sh = self.0.borrow_mut();
        sh.loading = true;
        sh.listed_meanwhile = false;
    }
    /// Takes over each top-level folder's `tree_writer` that listed it; true
    /// when something was written (and listed) meanwhile, so a `list` is due.
    #[cfg(not(target_family = "wasm"))]
    pub fn end_loading(&self, done: Vec<(String, Store)>) -> bool {
        let mut sh = self.0.borrow_mut();
        for (key, w) in done {
            let due = sh.tops.store(&key).is_some_and(|s| s.adopt(w));
            sh.listed_meanwhile |= due;
        }
        sh.loading = false;
        std::mem::take(&mut sh.listed_meanwhile)
    }
    pub fn loading(&self) -> bool {
        self.0.borrow().loading
    }
    /// Writers to list top-level folders `keys` again off the main thread, each with
    /// its library's `Store::writes` now; `None` while another listing runs.
    pub fn begin_relist(&self, keys: &[String]) -> Option<Vec<(String, u64, Store)>> {
        self.follow();
        let mut sh = self.0.borrow_mut();
        if sh.relisting || sh.loading {
            return None;
        }
        sh.relisting = true;
        Some(
            keys.iter()
                .filter_map(|k| {
                    let s = sh.tops.store(k)?;
                    Some((k.clone(), s.writes(), s.tree_writer()))
                })
                .collect(),
        )
    }
    /// What the writers listed: taken over where nothing was written meanwhile, else
    /// that top-level folder is listed here. The window's rows.
    pub fn end_relist(&self, done: Vec<(String, u64, Store, Vec<Entry>)>) -> Vec<Entry> {
        self.0.borrow_mut().relisting = false;
        let mut replaced = false;
        for (key, n, w, entries) in done {
            let fresh = {
                let mut sh = self.0.borrow_mut();
                match sh.tops.store(&key) {
                    Some(s) if s.writes() == n => Some(take_over(s, w, entries)),
                    Some(s) => Some(s.list()),
                    None => None,
                }
            };
            if let Some(e) = fresh {
                self.replace_entries(&key, e);
                replaced = true;
            }
        }
        if replaced {
            self.ordered_rows()
        } else {
            self.listed_rows()
        }
    }
    /// A writer of top-level folder `key` done writing and listing (an import): its library
    /// takes over what it read and wrote, and every top-level folder's entries with `entries` for `key`.
    pub fn adopt_listed(&self, key: &str, writer: Store, entries: Vec<Entry>) -> Vec<Entry> {
        let entries = match self.0.borrow_mut().tops.store(key) {
            Some(s) => take_over(s, writer, entries),
            None => entries,
        };
        self.merge_entries(key, entries)
    }
    /// Whether top-level folders show as rows of the tree: always, one or many (
    /// every top-level folder a folder under it, with a page and a "+" of its own; 2026-11-25).
    pub fn top_rows(&self) -> bool {
        !self.0.borrow().tops.folders.is_empty()
    }
    /// `entries` as the window shows them: a row for each top-level folder, holding what is at its top level.
    fn with_top_rows(&self, mut entries: Vec<Entry>) -> Vec<Entry> {
        if !self.top_rows() {
            return entries;
        }
        for e in entries
            .iter_mut()
            .filter(|e| e.meta.parent.is_none() && !e.meta.local() && !e.top.is_empty())
        {
            e.meta.parent = Some(top_row(&e.top));
            // Its place at the top of its top-level folder, now that it sits in the top-level folder's row.
            e.meta.order = e.meta.top_order.unwrap_or(0);
        }
        // a top-level folder gone from the disk has no row (`check_presence`)
        for (i, (key, name, _, _)) in self.shown_tops().into_iter().enumerate() {
            let meta = Meta {
                folder: Some(name.clone()),
                top_order: Some(i as u64 + 1),
                ..Default::default()
            };
            entries.push(Entry {
                id: top_row(&key),
                meta,
                title: name,
                icon: None,
                body: Default::default(),
                reminders: vec![],
                links: vec![],
                note: None,
                top: key,
            });
        }
        entries
    }
    /// A `Meta` a library hands back for `id`, as the window's rows hold it
    /// (`with_top_rows`): at a top-level folder's top level, under that top-level folder's row.
    pub fn as_row(&self, key: &EntryKey, mut m: Meta) -> Meta {
        if m.parent.is_none()
            && !m.local()
            && self.top_rows()
            && let Some(k) = folder_of(key)
        {
            m.parent = Some(top_row(&k));
            m.order = m.top_order.unwrap_or(0);
        }
        m
    }
    /// `parent` as its library sees it: a top-level folder's row is that top-level folder's top level.
    pub fn real_parent<'a>(&self, parent: Option<&'a str>) -> Option<&'a str> {
        parent.filter(|p| top_of_row(p).is_none())
    }
    /// Every top-level folder's entries, top-level folder `key`'s replaced by `fresh` (a background
    /// writer's list of that top-level folder).
    pub fn merge_entries(&self, key: &str, fresh: Vec<Entry>) -> Vec<Entry> {
        self.replace_entries(key, fresh);
        self.ordered_rows()
    }

    fn replace_entries(&self, key: &str, mut fresh: Vec<Entry>) {
        for e in &mut fresh {
            e.top = key.to_string();
        }
        let mut sh = self.0.borrow_mut();
        // (the list replaced freed off the main thread: thousands of entries take milliseconds)
        match sh.entries.iter_mut().find(|(k, _)| k == key) {
            Some((_, v)) => delu_doc::drop_later::drop_later(std::mem::replace(v, fresh)),
            None => sh.entries.push((key.to_string(), fresh)),
        }
    }

    fn ordered_rows(&self) -> Vec<Entry> {
        let sh = self.0.borrow();
        let mut out = Vec::with_capacity(
            sh.entries.iter().map(|(_, rows)| rows.len()).sum::<usize>() + sh.tops.folders.len(),
        );
        for folder in &sh.tops.folders {
            if let Some((_, rows)) = sh.entries.iter().find(|(key, _)| *key == folder.key) {
                out.extend(rows.iter().cloned());
            }
        }
        drop(sh);
        self.with_top_rows(out)
    }
    /// `merge_entries` for the 回收站.
    pub fn merge_trash(&self, key: &str, fresh: Vec<TrashEntry>) -> Vec<TrashEntry> {
        let mut sh = self.0.borrow_mut();
        let order: Vec<String> = sh.tops.folders.iter().map(|r| r.key.clone()).collect();
        match sh.trash.iter_mut().find(|(k, _)| k == key) {
            Some((_, v)) => *v = fresh,
            None => sh.trash.push((key.to_string(), fresh)),
        }
        let mut out = vec![];
        for k in order {
            if let Some((_, v)) = sh.trash.iter().find(|(x, _)| *x == k) {
                out.extend(v.iter().cloned());
            }
        }
        newest_first(&mut out);
        out
    }
    pub fn load(&self, key: &EntryKey) -> Result<Document> {
        let id = key.id();
        self.on_res(key, |s| s.load(id))
    }
    /// The file of `id` while it is still only in iCloud (#406).
    pub fn cloud_only(&self, key: &EntryKey) -> Option<std::path::PathBuf> {
        let id = key.id();
        self.on(key, |s| s.cloud_only(id)).flatten()
    }
    pub fn load_for_edit(&self, key: &EntryKey, shared: bool) -> Result<Document> {
        let id = key.id();
        self.on_res(key, |s| s.load_for_edit(id, shared))
    }
    /// What is typed and not saved, kept as a version of `id`, never written to its file.
    pub fn keep_unsaved(&self, key: &EntryKey, doc: &Document) {
        let id = key.id();
        self.on(key, |s| s.keep_unsaved(id, doc));
    }
    /// `f` on the library of top-level folder `key`.
    pub fn with_top<R>(&self, key: &str, f: impl FnOnce(&mut Store) -> Result<R>) -> Result<R> {
        let r = f(self.0.borrow_mut().tops.store(key).ok_or_else(no_folder)?);
        self.follow();
        r
    }
    /// [`delu_doc::store::Store::load_with_text`] in `id`'s folder.
    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn load_with_text(&self, key: &EntryKey) -> Result<(String, Document)> {
        let id = key.id();
        self.on_res(key, |s| s.load_with_text(id))
    }
    /// [`delu_doc::store::Store::may_carry_note_id`] in `id`'s folder.
    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn may_carry_note_id(&self, key: &EntryKey, note: &str) -> bool {
        let id = key.id();
        self.on(key, |s| s.may_carry_note_id(id, note))
            .unwrap_or(false)
    }
    /// The listed notes of top-level folder `top` with their note ids
    /// ([`delu_doc::store::Store::listed_note_ids`]).
    pub(crate) fn listed_note_ids(&self, top: &str) -> HashMap<String, Option<String>> {
        let mut sh = self.0.borrow_mut();
        let Some(store) = sh.tops.store(top) else {
            return HashMap::new();
        };
        store
            .listed_note_ids()
            .map(|(id, line)| (id.to_owned(), line.map(str::to_owned)))
            .collect()
    }
    /// The library id of top-level folder `key`, read once: it goes with the folder when it is
    /// moved, and a copy of the folder gets its own.
    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn library_id_of(&self, key: &str) -> String {
        let mut sh = self.0.borrow_mut();
        if let Some(id) = sh.libraries.get(key) {
            return id.clone();
        }
        let id = sh.tops.store(key).map(|s| s.library_id());
        let Some(id) = id else {
            return String::new();
        };
        // An empty one is asked for again: the file that names it may still be in the cloud.
        if !id.is_empty() {
            sh.libraries.insert(key.to_string(), id.clone());
        }
        id
    }
    /// Whether a folder with the library id `library` is open.
    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn has_library(&self, library: &str) -> bool {
        let sh = self.0.borrow();
        let mut open = sh.tops.folders.iter().filter_map(|r| r.store.as_ref());
        open.any(|s| s.library_id() == library)
    }
    /// Whether entry `id` is in the 回收站 of the open folder whose library is `library`, or of
    /// any when that is empty.
    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn trashed(&self, library: &str, id: &str) -> bool {
        !id.is_empty()
            && self
                .0
                .borrow_mut()
                .tops
                .folders
                .iter_mut()
                .filter_map(|r| r.store.as_mut())
                .filter(|s| library.is_empty() || s.library_id() == library)
                .any(|s| s.trashed(id))
    }
    /// Whether the 回收站 of the open folder whose library is `library` (of any when that is
    /// empty) holds the note with note id `note`.
    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn note_in_trash(&self, library: &str, note: &str) -> bool {
        self.0
            .borrow()
            .tops
            .folders
            .iter()
            .filter_map(|r| r.store.as_ref())
            .filter(|s| library.is_empty() || s.library_id() == library)
            .any(|s| s.note_in_trash(note))
    }
    pub fn markdown_load(&self, key: &EntryKey) -> Option<crate::store::MarkdownLoad> {
        let id = key.id();
        self.on(key, |s| s.markdown_load(id)).flatten()
    }
    pub fn finish_markdown_load(
        &self,
        key: &EntryKey,
        read: crate::store::ReadMarkdown,
        shared: bool,
    ) -> Result<Document> {
        let id = key.id();
        self.on_res(key, |s| s.finish_markdown_load(id, read, shared))
    }
    pub fn forget_loaded(&self, key: &EntryKey) {
        let id = key.id();
        self.on(key, |s| s.forget_loaded(id));
    }
    pub fn recover_later(&self, doc: &Document) -> Result<PathBuf> {
        self.put(None, |s, _| s.recover_later(doc))
    }
    /// `recover_later` in `id`'s own top-level folder's store, so the recovery
    /// copy lands in that folder's recovery dir even while another folder is
    /// active (A05-06's shared-store side; the caller is `check_folders`).
    #[allow(
        dead_code,
        reason = "A05-06's caller in check_folders is B23's side, landing separately"
    )]
    pub fn recover_later_for(&self, key: &EntryKey, doc: &Document) -> Result<PathBuf> {
        let id = key.id();
        self.on_res(key, |s| s.recover_later_for(id, doc))
            .or_else(|_| self.recover_later(doc))
    }
    pub fn save(&mut self, key: &EntryKey, doc: &Document) -> Result<Meta> {
        let id = key.id();
        self.on_res(key, |s| s.save(id, doc))
            .map(|m| self.as_row(key, m))
    }
    /// A copy of a note, at the top ([`delu_doc::store::Store::create_copy`]).
    pub fn create_copy(&mut self, doc: &Document, from_markdown: bool) -> Result<String> {
        let made = self.put(None, |s, _| s.create_copy(doc, from_markdown, None));
        self.chosen_new(None, made)
    }
    pub fn size_of(&self, key: &EntryKey, doc: &Document) -> u64 {
        let id = key.id();
        self.on(key, |s| s.size_of(id, doc)).unwrap_or(0)
    }
    pub fn list_trash(&mut self) -> Vec<TrashEntry> {
        let mut sh = self.0.borrow_mut();
        let mut lists = vec![];
        for r in sh.tops.folders.iter_mut() {
            if let Some(s) = r.store.as_mut() {
                lists.push((r.key.clone(), s.list_trash()));
            }
        }
        let mut out: Vec<TrashEntry> = lists.iter().flat_map(|(_, v)| v.iter().cloned()).collect();
        newest_first(&mut out);
        sh.trash = lists;
        out
    }
    /// Restores `id` from the Trash that holds it: a handle `at` a row, from that row's only.
    pub fn restore(&mut self, key: &EntryKey) -> Result<bool> {
        let id = key.id();
        let mut sh = self.0.borrow_mut();
        let s = sh
            .tops
            .folders
            .iter_mut()
            .filter(|r| key.folder().is_empty() || key.folder() == r.key)
            .filter_map(|r| r.store.as_mut())
            .find_map(|s| s.trashed(id).then_some(s))
            .ok_or_else(|| {
                anyhow::anyhow!(crate::settings::tr(
                    "回收站里没有这篇文档",
                    "That note is not in the Trash"
                ))
            })?;
        s.restore(id)
    }
    pub fn set_width(&mut self, key: &EntryKey, width: PageWidth) -> Result<()> {
        let id = key.id();
        self.on_res(key, |s| s.set_width(id, width))
    }
    pub fn update_meta(&mut self, key: &EntryKey, f: impl FnOnce(&mut Meta)) -> Result<()> {
        let id = key.id();
        self.on_res(key, |s| s.update_meta(id, f))
    }
    pub fn set_catalogue(&mut self, key: &EntryKey, pinned: bool) -> Result<()> {
        let id = key.id();
        self.on_res(key, |s| s.set_catalogue(id, pinned))
    }
    /// 应用级 settings: this computer's, the same whatever top-level folder is in front.
    pub fn settings(&self) -> Settings {
        Store::app_settings()
    }
    pub fn save_settings(&self, s: &Settings) -> Result<()> {
        Store::save_app_settings(s)
    }
    /// 版本历史's snapshots kept per document: the top-level folder in front's (文件夹级, 2.1).
    pub fn history_limit(&self) -> u32 {
        self.put(None, |s, _| Ok(s.settings().history_limit()))
            .unwrap_or_else(|_| delu_doc::versions::default_history_limit())
    }
    pub fn set_history_limit(&self, n: u32) -> Result<()> {
        self.put(None, |s, _| {
            let mut v = s.settings();
            v.set_history_limit(n);
            s.save_settings(&v)
        })
    }
    /// Total pinned (pre-sync) History bytes across every open
    /// top-level folder, for Settings' Version history row (H2):
    /// the cost of sync backups, shown beside their cap.
    pub fn history_pinned_bytes(&self) -> u64 {
        self.top_dirs()
            .iter()
            .map(|d| delu_doc::versions::pinned_bytes(&d.join(delu_doc::store::INTERNAL)))
            .sum()
    }
    /// 回收站's 自动删除 days: the top-level folder in front's; set on every one, as the 回收站 shows them all.
    pub fn trash_days(&self) -> u64 {
        self.put(None, |s, _| Ok(s.settings().trash_days()))
            .unwrap_or(delu_doc::store::TRASH_DAYS)
    }
    pub fn set_trash_days(&self, n: u64) -> Result<()> {
        let mut out = Ok(());
        self.each(|s| {
            let mut v = s.settings();
            v.set_trash_days(n);
            if let Err(e) = s.save_settings(&v) {
                out = Err(e)
            }
        });
        out
    }
    pub fn scroll_top(&self, key: &EntryKey) -> Option<(usize, f32)> {
        let id = key.id();
        self.on(key, |s| s.scroll_top(id)).flatten()
    }
    /// Every top-level folder's files refused as non-UTF-8, tagged with `top`, sorted by
    /// path. Read after a list or an open, never per frame.
    pub fn not_utf8(&self) -> Vec<delu_doc::not_utf8::NotUtf8File> {
        let sh = self.0.borrow();
        let mut out = vec![];
        for r in sh.tops.folders.iter() {
            let key = r.key.clone();
            let Some(s) = r.store.as_ref() else { continue };
            for f in s.not_utf8() {
                let mut f = f.clone();
                f.top = key.clone();
                out.push(f);
            }
        }
        drop(sh);
        out.sort_by(|a, b| {
            a.rel
                .cmp(&b.rel)
                .then_with(|| a.top.cmp(&b.top))
                .then_with(|| a.name.cmp(&b.name))
        });
        out
    }
    pub fn remember_scroll(&self, key: &EntryKey, top: Option<(usize, f32)>) {
        let id = key.id();
        self.on(key, |s| s.remember_scroll(id, top));
    }
    pub fn flush_view_state(&self) -> Result<()> {
        let mut r = Ok(());
        self.each(|s| {
            if let Err(e) = s.flush_view_state() {
                r = Err(e)
            }
        });
        r
    }
    pub fn versions(&self, key: &EntryKey) -> Vec<delu_doc::versions::Version> {
        let id = key.id();
        self.on(key, |s| s.versions(id)).unwrap_or_default()
    }
    pub fn version_diff(
        &self,
        key: &EntryKey,
        name: &str,
        baseline: Option<&str>,
    ) -> Result<Vec<delu_doc::diff::Line>> {
        let id = key.id();
        self.on_res(key, |s| s.version_diff(id, name, baseline))
    }
    pub fn version_document(&self, key: &EntryKey, name: &str) -> Result<Document> {
        let id = key.id();
        self.on_res(key, |s| s.version_document(id, name))
    }
    pub fn version_text(&self, key: &EntryKey, name: &str) -> Result<String> {
        let id = key.id();
        self.on_res(key, |s| s.version_text(id, name))
    }
    /// The note's current on-disk text (History pick's base and check).
    pub fn current_text(&self, key: &EntryKey) -> Result<String> {
        let id = key.id();
        self.on_res(key, |s| s.current_text(id))
    }
    /// Byte-exact replace for History pick: snapshots the current text
    /// first and refuses when it is not `expect_current`.
    pub fn replace_text(
        &self,
        key: &EntryKey,
        text: &str,
        expect_current: &str,
    ) -> Result<Document> {
        let id = key.id();
        self.on_res(key, |s| s.replace_text(id, text, expect_current))
    }
    pub fn set_version_label(&self, key: &EntryKey, name: &str, label: Option<&str>) -> Result<()> {
        let id = key.id();
        self.on_res(key, |s| s.set_version_label(id, name, label))
    }
    pub fn delete_version(&self, key: &EntryKey, name: &str) -> Result<()> {
        let id = key.id();
        self.on_res(key, |s| s.delete_version(id, name))
    }
    pub fn restore_version(&self, key: &EntryKey, name: &str) -> Result<Document> {
        let id = key.id();
        self.on_res(key, |s| s.restore_version(id, name))
    }
    pub fn save_version_now(&self, key: &EntryKey) -> Result<bool> {
        let id = key.id();
        self.on_res(key, |s| s.save_version_now(id))
    }
    pub fn convert(&mut self, key: &EntryKey, markdown: bool) -> Result<()> {
        let id = key.id();
        self.on_res(key, |s| s.convert(id, markdown))
    }
    pub fn touch(&mut self, key: &EntryKey) -> Option<Meta> {
        let id = key.id();
        self.on(key, |s| s.touch(id))
            .flatten()
            .map(|m| self.as_row(key, m))
    }
    pub fn create_folder(&mut self, title: &str, parent: Option<&EntryKey>) -> Result<String> {
        let made = self.put(parent, |s, parent| s.create_folder(title, parent));
        self.chosen_new(parent, made)
    }
    /// `Store::folder_at` in `parent`'s top-level folder; `parent` itself for an empty path.
    pub fn folder_at(
        &mut self,
        parent: Option<&EntryKey>,
        path: &[&str],
    ) -> Result<Option<String>> {
        let here = parent.map(|p| p.id().to_string());
        self.put(parent, |s, parent| s.folder_at(parent, path))
            .map(|f| f.or(here))
    }
    /// One page to the 回收站, nothing asked (an empty 快速笔记 closed).
    pub fn delete(&self, key: &EntryKey) -> Result<()> {
        let id = key.id();
        self.on_res(key, |s| s.delete(id, None))
    }
    pub fn accept_file_title(&self, key: &EntryKey, title: &str) -> Result<()> {
        let id = key.id();
        self.on_res(key, |s| s.accept_file_title(id, title))
    }
    /// True when some top-level folder numbered something.
    pub fn initialize_manual_order(&mut self) -> Result<bool> {
        let mut r = Ok(false);
        self.each(|s| match s.initialize_manual_order() {
            Err(e) => r = Err(e),
            Ok(true) => {
                if let Ok(c) = &mut r {
                    *c = true
                }
            }
            Ok(false) => {}
        });
        r
    }
    /// One journal of file changes across every top-level folder.
    pub fn track_file_changes(&mut self) -> FileChanges {
        let mut sh = self.0.borrow_mut();
        let mut stores = sh.tops.folders.iter_mut().filter_map(|r| r.store.as_mut());
        let Some(first) = stores.next() else {
            return FileChanges::none();
        };
        let changes = first.track_file_changes();
        for s in stores {
            s.share_file_changes(&changes);
        }
        changes
    }
    /// A copy of the library `id` is in (else the active top-level folder's) and its
    /// top-level folder's key, for writes off the main thread; what it lists afterwards
    /// goes back through `merge_entries`.
    pub fn tree_writer(&self, row: Option<&EntryKey>) -> Option<(String, Store)> {
        let key = match row {
            Some(row) => folder_of(row),
            None => self.active_top(),
        }?;
        let mut sh = self.0.borrow_mut();
        let w = sh.tops.store(&key)?.tree_writer();
        Some((key, w))
    }
    /// `tree_writer` for a write of the tree made ahead on screen (`tree_writes.rs`), with
    /// its library's `Store::writes` now, for `adopt_written`.
    pub fn tree_writer_at(&self, key: &EntryKey) -> Option<(String, u64, Store)> {
        self.follow();
        let key = folder_of(key)?;
        self.tree_writer_in(key)
    }
    /// [`Self::tree_writer_at`] for top-level folder `key`.
    pub fn tree_writer_in(&self, key: String) -> Option<(String, u64, Store)> {
        self.follow();
        let mut sh = self.0.borrow_mut();
        let s = sh.tops.store(&key)?;
        Some((key, s.writes(), s.tree_writer()))
    }
    /// A copy of `id`'s library for saving it off the window's thread (`autosave.rs`), with its top-level
    /// folder's key and the library's `Store::writes` now, for `adopt_saved`. None when the save has to be
    /// made here: the page is not a Markdown file, or its file is also listed by a nested top-level folder.
    #[cfg_attr(
        target_family = "wasm",
        expect(dead_code, reason = "native-only: the browser build never reaches it")
    )]
    pub fn save_writer(&self, key: &EntryKey) -> Option<(String, u64, Store)> {
        let id = key.id();
        if top_of_row(id).is_some() || self.0.borrow().tops.nests() {
            return None;
        }
        self.follow();
        let key = folder_of(key)?;
        let mut sh = self.0.borrow_mut();
        let s = sh.tops.store(&key)?;
        s.is_markdown(id)
            .then(|| (key, s.writes(), s.save_writer(id)))
    }
    /// Whether a background save of `id` is on its way (from any window): the disk may hold text the library
    /// has not taken over yet, so it is not read for outside edits meanwhile.
    pub fn saving(&self, key: &EntryKey) -> bool {
        let id = key.id();
        let Some(key) = folder_of(key) else {
            return false;
        };
        self.0
            .borrow_mut()
            .tops
            .store(&key)
            .is_some_and(|s| s.saving(id))
    }
    /// What `save_writer`'s copy left of saving `id`, taken over by its library.
    pub fn adopt_saved(&self, key: &str, n: u64, id: &str, writer: Store) {
        if let Some(s) = self.0.borrow_mut().tops.store(key) {
            s.adopt_saved(n, id, writer);
        }
    }
    /// That writer done and listed: its library takes it over when nothing was written
    /// here meanwhile, else lists itself (reading what the writer left). The window's rows.
    pub fn adopt_written(
        &self,
        key: &str,
        n: u64,
        writer: Store,
        entries: Vec<Entry>,
    ) -> Vec<Entry> {
        let fresh = match self.0.borrow_mut().tops.store(key) {
            Some(s) if s.writes() == n => take_over(s, writer, entries),
            Some(s) => s.list(),
            None => entries,
        };
        let out = self.merge_entries(key, fresh);
        self.follow();
        out
    }
    /// `Store::move_across` on the window's thread: `id` from top-level folder `from` into folder
    /// `parent` of `to` (as that library sees it).
    pub fn move_across(
        &self,
        from: &str,
        to: &str,
        id: &str,
        parent: Option<&str>,
        place: Place,
    ) -> Result<Moved> {
        let mut sh = self.0.borrow_mut();
        let (a, b) = sh.tops.pair(from, to).ok_or_else(no_folder)?;
        let r = a.move_across(b, id, parent, place);
        sh.tops.forget_owners();
        sh.retarget(from, to, r.as_ref().map_or(&[], Moved::renamed));
        r
    }
    /// Interrupted moves in every open top-level folder, finished or rolled
    /// back from their journals (an unreachable target keeps its journal
    /// for the next sweep).
    pub fn recover_move_journals(&self) {
        self.follow();
        let mut sh = self.0.borrow_mut();
        for r in sh.tops.folders.iter_mut() {
            if let Some(s) = r.store.as_mut() {
                s.recover_move_journal();
            }
        }
    }
    /// Reserves `did` for the note at `rel` in `top` (minted in memory by
    /// the bridge, not yet in the file): a move records it. The path is
    /// resolved through the index to the entry, and keyed by that entry,
    /// so renames in the top need no rekeying.
    pub fn reserve_note_id(&self, top: &str, rel: &str, did: &str) {
        self.follow();
        let mut sh = self.0.borrow_mut();
        if let Some(s) = sh.tops.store(top) {
            let entry = s
                .list()
                .into_iter()
                .find(|e| e.meta.rel == rel && e.meta.folder.is_none())
                .map(|e| e.id);
            if let Some(entry) = entry {
                s.reserve_note_id(&entry, did);
            }
        }
    }

    /// The top-level folder key whose directory is `dir`, if known.
    pub fn top_key_for_dir(&self, dir: &std::path::Path) -> Option<String> {
        self.follow();
        let sh = self.0.borrow();
        sh.tops
            .folders
            .iter()
            .find(|r| r.path == dir)
            .map(|r| r.key.clone())
    }

    /// Decides settle jobs for every open top (records, carriers, stamps
    /// only — no log contents read): the window thread's whole share.
    /// `priority` (the shown note's id) goes first in its top; `exclude`
    /// (ids failed since the last fresh sweep) are left out entirely.
    pub fn plan_settle(
        &self,
        priority: Option<&str>,
        exclude: &std::collections::HashSet<String>,
    ) -> Vec<delu_doc::store::SettleJob> {
        self.follow();
        let mut sh = self.0.borrow_mut();
        let mut out = vec![];
        for r in sh.tops.folders.iter_mut() {
            if let Some(s) = r.store.as_mut() {
                out.extend(s.plan_settle(priority, 64, exclude));
            }
        }
        out
    }

    /// Books executed settle jobs back into their tops (stamps remembered,
    /// cleared ids' records removed). Short borrow: no file work here.
    pub fn apply_settled(&self, results: &[(delu_doc::store::SettleJob, bool)]) {
        self.follow();
        let mut sh = self.0.borrow_mut();
        for r in sh.tops.folders.iter_mut() {
            if let Some(s) = r.store.as_mut() {
                for (job, ok) in results {
                    if job.src.starts_with(s.top_dir()) {
                        s.apply_settled(job, *ok);
                    }
                }
            }
        }
    }
    /// Orphaned annotation logs brought to the note carrying their id in another
    /// top-level folder (a note moved between tops while the app was closed):
    /// the (top-level folder key, note id) pairs that received a log. Global
    /// rule: exactly one carrier in all known tops and no closed top, or
    /// nothing moves.
    pub fn carry_orphaned_logs(&self) -> Vec<(String, String)> {
        self.follow();
        let sh = self.0.borrow();
        if sh.tops.folders.iter().any(|r| r.store.is_none()) {
            return vec![];
        }
        let keys: Vec<String> = sh.tops.folders.iter().map(|r| r.key.clone()).collect();
        let refs: Vec<_> = sh
            .tops
            .folders
            .iter()
            .filter_map(|r| r.store.as_ref())
            .collect();
        match delu_doc::store::carry_orphaned_logs(&refs) {
            Ok(pairs) => pairs
                .into_iter()
                .map(|(i, did)| (keys[i].clone(), did))
                .collect(),
            Err(_) => vec![],
        }
    }
    /// Pages went from one top-level folder to another (taken over from writers): which holds what is looked up again.
    pub fn moved_across(&self) {
        self.0.borrow_mut().tops.forget_owners();
    }
    /// The open document `id` went from top-level folder `from` to `to`: its editor's baseline
    /// goes along. `fresh`: what its file holds now (an editor with edits not saved yet, whose
    /// save writes over it); else the one it had, so the next look (`refresh_external`) takes
    /// in what the move rewrote (pictures, links).
    pub fn hand_loaded(&self, from: &str, to: &str, id: &str, fresh: bool) {
        let mut sh = self.0.borrow_mut();
        sh.retarget(from, to, &[]);
        let mine = sh.chosen.iter().any(|((_, i), f)| i == id && f == to);
        // A move made on the window's thread has already dropped the text in `from`: the open
        // note then takes what its file holds now, or its next save would be refused.
        let old = sh.tops.store(from).and_then(|s| s.take_loaded(id));
        if old.is_none() && !mine {
            return;
        }
        if let Some(s) = sh.tops.store(to) {
            s.give_loaded(id, old.filter(|_| !fresh));
        }
    }
    /// Writers of top-level folders `keys`, each with its library's `Store::writes` now (`adopt_written`).
    pub fn writers(&self, keys: &[String]) -> Vec<(String, u64, Store)> {
        self.follow();
        let mut sh = self.0.borrow_mut();
        keys.iter()
            .filter_map(|k| {
                let s = sh.tops.store(k)?;
                Some((k.clone(), s.writes(), s.tree_writer()))
            })
            .collect()
    }
    /// `tree_writer` for top-level folder `key`.
    pub fn top_writer(&self, key: &str) -> Option<Store> {
        self.follow();
        self.0.borrow_mut().tops.store(key).map(|s| s.tree_writer())
    }
    /// A move in one top-level folder (`set_parent`, `move_in_tree`); between two, `move_across`.
    pub fn same_top(&self, key: &EntryKey, parent: Option<&EntryKey>) -> Result<()> {
        // With top-level folders as rows, the very top is no top-level folder's: nothing goes there.
        let stray = parent.is_none() && self.top_rows();
        if stray || parent.is_some_and(|p| folder_of(p) != folder_of(key)) {
            anyhow::bail!(
                "{}",
                crate::settings::tr(
                    "暂不支持在文件夹之间移动",
                    "Moving between folders isn't supported yet"
                )
            );
        }
        Ok(())
    }
    /// `Store::set_pin`: 置顶 at a place of its own (`delu_doc::pins`), or off.
    pub fn set_pin(&mut self, key: &EntryKey, pin: Option<Option<String>>) -> Result<()> {
        let id = key.id();
        self.on_res(key, |s| s.set_pin(id, pin))
    }
    pub fn is_markdown(&self, key: &EntryKey) -> bool {
        let id = key.id();
        self.on(key, |s| s.is_markdown(id)).unwrap_or(false)
    }
    /// [`Store::object_address`], in the library that holds `id`.
    pub fn object_address(
        &self,
        key: &EntryKey,
        object: &delu_doc::model::InlineKind,
    ) -> Option<String> {
        let id = key.id();
        self.on(key, |s| s.object_address(id, object)).flatten()
    }
    pub fn create_markdown_in(
        &mut self,
        doc: &Document,
        front: &str,
        parent: Option<&EntryKey>,
    ) -> Result<String> {
        let made = self.put(parent, |s, parent| s.create_markdown_in(doc, front, parent));
        self.chosen_new(parent, made)
    }
    /// A child page of document `id` (#357): `id` becomes its folder's 正文, in its own top-level folder.
    pub fn create_child(&mut self, key: &EntryKey, doc: &Document) -> Result<String> {
        let id = key.id();
        let made = self.on_res(key, |s| s.create_child(id, doc, true));
        self.chosen_new(Some(key), made)
    }
    /// A top-level folder's own row is a folder, never a 正文: it takes no child page this way.
    pub fn can_have_children(&self, key: &EntryKey) -> bool {
        let id = key.id();
        top_of_row(id).is_none() && self.on(key, |s| s.can_have_children(id)).unwrap_or(false)
    }
    /// A Markdown file opened where it is: in the top-level folder holding it, else kept
    /// with the active top-level folder's 本机文件.
    pub fn open_local(&mut self, path: &Path) -> Result<String> {
        let key = self
            .folder_of_path(path)
            .or_else(|| self.active_top())
            .ok_or_else(no_folder)?;
        let id = {
            let mut sh = self.0.borrow_mut();
            sh.tops
                .store(&key)
                .ok_or_else(no_folder)?
                .open_local(path)?
        };
        self.choose(&EntryKey::new(&key, &id));
        Ok(id)
    }
    pub fn local_path(&self, key: &EntryKey) -> Option<PathBuf> {
        let id = key.id();
        self.on(key, |s| s.local_path(id)).flatten()
    }
    /// A folder on disk; `None` the active top-level folder itself.
    pub fn folder_dir(&self, key: Option<&EntryKey>) -> Option<PathBuf> {
        match key {
            Some(key) => self.on(key, |s| s.folder_dir(Some(key.id()))).flatten(),
            None => self.active_top().and_then(|k| self.top_path(&k)),
        }
    }
    pub fn file_path(&self, key: &EntryKey) -> Option<PathBuf> {
        let id = key.id();
        self.on(key, |s| s.file_path(id)).flatten()
    }
    /// The note's delu-id as the parsed cache holds it: outer `None` when
    /// not parsed yet (identity unknown without a read).
    pub fn cached_note_id(&self, key: &EntryKey) -> Option<Option<String>> {
        let id = key.id();
        self.on(key, |s| s.cached_note_id(id)).flatten()
    }

    /// True when the note's file still has the stamp this store last
    /// wrote for it: our own save, not an outside change.
    pub fn written_stamp_matches(&self, key: &EntryKey) -> bool {
        let id = key.id();
        self.on(key, |s| s.written_stamp_matches(id))
            .unwrap_or(false)
    }

    pub fn front_matter_of(&self, key: &EntryKey) -> String {
        let id = key.id();
        self.on(key, |s| s.front_matter_of(id)).unwrap_or_default()
    }
    /// Every open top-level folder by key, for the folder-shape look.
    pub fn top_keys_dirs(&self) -> Vec<(String, PathBuf)> {
        self.0
            .borrow()
            .tops
            .folders
            .iter()
            .filter(|r| r.store.is_some())
            .map(|r| (r.key.clone(), r.path.clone()))
            .collect()
    }
    /// Every open top-level folder, for what scans them all (unused images, wiki links).
    pub fn top_dirs(&self) -> Vec<PathBuf> {
        self.0
            .borrow()
            .tops
            .folders
            .iter()
            .filter(|r| r.store.is_some())
            .map(|r| r.path.clone())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Block, BlockKind, RichText};

    /// Two top-level folders, each with a "Note 00.md": one id in both. Returns their directories,
    /// keys and the id.
    fn namesakes() -> (SharedStore, [PathBuf; 2], [String; 2], String) {
        let root = delu_doc::test_dir::test_dir("delu-namesakes");
        let dirs = [root.join("a"), root.join("b")];
        let mut tops = TopFolders::transient();
        let keys = dirs.each_ref().map(|d| {
            delu_doc::vfs::create_dir_all(d).unwrap();
            let name = d.file_name().unwrap().to_string_lossy().into_owned();
            delu_doc::vfs::write(d.join("Note 00.md"), format!("from {name}\n")).unwrap();
            tops.add(d).unwrap()
        });
        let mut s = SharedStore::with_top_folders(tops);
        let list = s.list();
        let notes: Vec<&Entry> = list.iter().filter(|e| e.meta.rel == "Note 00.md").collect();
        assert_eq!(notes.len(), 2);
        assert_eq!(notes[0].id, notes[1].id);
        let id = notes[0].id.clone();
        (s, dirs, keys, id)
    }

    fn text(dir: &std::path::Path, name: &str) -> String {
        delu_doc::vfs::read_to_string(dir.join(name)).unwrap()
    }

    /// Each window saves the note it opened, whichever folder the listing names last.
    #[test]
    fn two_windows_each_save_their_own_namesake() {
        let (s, dirs, keys, id) = namesakes();
        let (one, two) = (s.for_window(), s.for_window());
        one.choose(&EntryKey::new(&keys[0], &id));
        let mut a = one.load_for_edit(&one.key(&id), false).unwrap();
        two.choose(&EntryKey::new(&keys[1], &id));
        let mut b = two.load_for_edit(&two.key(&id), false).unwrap();
        assert!(!one.same_note(&one.key(&id), &two.key(&id)));
        s.moved_across();
        a.blocks.push(Block::text("typed in a"));
        b.blocks.push(Block::text("typed in b"));
        one.with(Some(&one.key(&id)), |st| st.save_editor(&id, &a))
            .unwrap();
        two.with(Some(&two.key(&id)), |st| st.save_editor(&id, &b))
            .unwrap();
        let (a, b) = (text(&dirs[0], "Note 00.md"), text(&dirs[1], "Note 00.md"));
        assert!(a.contains("typed in a") && !a.contains("typed in b"), "{a}");
        assert!(b.contains("typed in b") && !b.contains("typed in a"), "{b}");
    }

    /// The folder the note was opened from is gone: the save is refused, not made elsewhere.
    #[test]
    fn a_note_of_a_closed_folder_is_not_saved_into_its_namesake() {
        let (s, dirs, keys, id) = namesakes();
        let w = s.for_window();
        w.choose(&EntryKey::new(&keys[1], &id));
        let note = w.load_for_edit(&w.key(&id), false).unwrap();
        w.remove_folder(&keys[1]).unwrap();
        assert!(
            w.with(Some(&w.key(&id)), |st| st.save_editor(&id, &note))
                .is_err()
        );
        assert_eq!(text(&dirs[0], "Note 00.md"), "from a\n");
    }

    /// A move on the window's thread drops the opened text with the note: it still saves, where
    /// it went.
    #[test]
    fn a_moved_open_note_still_saves() {
        let root = delu_doc::test_dir::test_dir("delu-moved-open");
        let dirs = [root.join("a"), root.join("b")];
        let mut tops = TopFolders::transient();
        let [a, b] = dirs.each_ref().map(|d| {
            delu_doc::vfs::create_dir_all(d).unwrap();
            tops.add(d).unwrap()
        });
        delu_doc::vfs::write(dirs[0].join("Only.md"), "from a\n").unwrap();
        let mut s = SharedStore::with_top_folders(tops);
        let list = s.list();
        let only = list.iter().find(|e| e.meta.rel == "Only.md").unwrap();
        let id = only.id.clone();
        s.choose(&only.key());
        let mut note = s.load_for_edit(&s.key(&id), false).unwrap();
        s.move_across(&a, &b, &id, None, Place::Before(None))
            .unwrap();
        s.hand_loaded(&a, &b, &id, true);
        note.blocks.push(Block::text("typed after the move"));
        s.with(Some(&s.key(&id)), |st| st.save_editor(&id, &note))
            .unwrap();
        let moved = text(&dirs[1], "Only.md");
        assert!(moved.contains("typed after the move"), "{moved}");
    }

    /// The `delu` command moves the open note to another folder: its saves follow it, while the file
    /// there is the one that was opened.
    #[test]
    fn a_note_moved_by_another_program_is_saved_where_it_went() {
        for (there, follows) in [("from a\n", true), ("something else\n", false)] {
            let root = delu_doc::test_dir::test_dir("delu-moved-outside");
            let dirs = [root.join("a"), root.join("b")];
            let mut tops = TopFolders::transient();
            for d in &dirs {
                delu_doc::vfs::create_dir_all(d).unwrap();
                tops.add(d).unwrap();
            }
            delu_doc::vfs::write(dirs[0].join("Only.md"), "from a\n").unwrap();
            let mut s = SharedStore::with_top_folders(tops);
            let list = s.list();
            let only = list.iter().find(|e| e.meta.rel == "Only.md").unwrap();
            let id = only.id.clone();
            s.choose(&only.key());
            let mut note = s.load_for_edit(&s.key(&id), false).unwrap();
            delu_doc::vfs::remove_file(dirs[0].join("Only.md")).unwrap();
            delu_doc::vfs::write(dirs[1].join("Only.md"), there).unwrap();
            s.list();
            note.blocks.push(Block::text("typed after the move"));
            let saved = s.with(Some(&s.key(&id)), |st| st.save_editor(&id, &note));
            assert_eq!(saved.is_ok(), follows);
            let now = text(&dirs[1], "Only.md");
            assert_eq!(now.contains("typed after the move"), follows, "{now}");
            // Refused or followed, nothing is made again where the note was.
            for gone in ["Only.md", "Only.xml"] {
                assert!(
                    !delu_doc::vfs::exists(dirs[0].join(gone)).unwrap(),
                    "{gone}"
                );
            }
        }
    }

    /// Outer holding Inner, both top-level folders, each with a page of its own and one shared (`inner/<name>`).
    fn nested(name: &str, body: &str) -> (SharedStore, PathBuf) {
        let o = delu_doc::test_dir::test_dir("delu-shared");
        let o = o.fs_canonicalize().unwrap();
        delu_doc::vfs::create_dir_all(o.join("inner")).unwrap();
        delu_doc::vfs::write(o.join("inner").join(name), body).unwrap();
        let mut tops = TopFolders::transient();
        tops.add(&o).unwrap();
        tops.add(&o.join("inner")).unwrap();
        (SharedStore::with_top_folders(tops), o)
    }

    fn ids(s: &mut SharedStore, rel_end: &str) -> (String, String) {
        let list = s.list();
        let mut v: Vec<&Entry> = list
            .iter()
            .filter(|e| e.meta.rel.ends_with(rel_end))
            .collect();
        v.sort_by_key(|e| e.meta.rel.len());
        assert_eq!(
            v.len(),
            2,
            "{:?}",
            list.iter().map(|e| &e.meta.rel).collect::<Vec<_>>()
        );
        (v[1].id.clone(), v[0].id.clone())
    }

    /// The same page through both, edited in turn as the windows do (the editors show one
    /// document, `sync_document`; each save then follows through `saved`): every edit on disk.
    fn alternate(name: &str, body: &str) {
        let (mut s, o) = nested(name, body);
        let (outer, inner) = ids(&mut s, name);
        let (o_key, i_key) = (s.key(&outer), s.key(&inner));
        assert!(
            s.same_note(&o_key, &i_key)
                && s.twin_keys(&o_key) == [i_key.clone()]
                && s.twin_keys(&i_key) == [o_key.clone()]
        );
        let mut d = s.load_for_edit(&s.key(&outer), false).unwrap();
        s.load_for_edit(&s.key(&inner), false).unwrap();
        for i in 0..6 {
            let id = if i % 2 == 0 { &outer } else { &inner };
            d.blocks.push(Block::new(
                BlockKind::Text,
                RichText::plain(format!("typed{i}")),
            ));
            s.with(Some(&s.key(id)), |st| st.save_editor_naming_later(id, &d))
                .unwrap_or_else(|e| panic!("save {i}: {e}"));
            s.saved(&s.key(id));
        }
        let text = delu_doc::vfs::read_to_string(o.join("inner").join(name)).unwrap();
        for i in 0..6 {
            assert!(text.contains(&format!("typed{i}")), "typed{i} lost: {text}");
        }
    }

    #[test]
    fn a_markdown_page_typed_into_through_both_keeps_everything() {
        alternate("note.md", "# Note\n\nfirst\n");
    }

    #[test]
    fn a_page_typed_into_through_both_keeps_everything() {
        alternate("Note.xml", "<title>Note</title>\n<p>first</p>\n");
    }

    /// A third folder's note has the id that the saved file has in the inner one: the save is not
    /// its baseline, so a change made to it outside is still seen.
    #[test]
    fn a_save_through_nested_folders_never_vouches_for_a_third_note() {
        let page = "<title>Note</title>\n<p>first</p>\n";
        let (mut s, _) = nested("Note.xml", page);
        let (outer, inner) = ids(&mut s, "Note.xml");
        let (outer, inner) = (s.key(&outer), s.key(&inner));
        let c = delu_doc::test_dir::test_dir("delu-shared-third");
        let c = c.fs_canonicalize().unwrap();
        delu_doc::vfs::write(c.join("Note.xml"), page).unwrap();
        s.add_folder(&c).unwrap();
        let third = s.list().iter().map(Entry::key).find(|k| {
            let at = s.top_path(k.folder());
            k.id() == inner.id() && at.as_deref() == Some(c.as_path())
        });
        let third = third.expect("one id in both");
        // Read last, in another window.
        s.choose(&third);
        assert_eq!(s.twin_keys(&outer), [inner]);

        let mut d = s.load_for_edit(&outer, false).unwrap();
        s.load_for_edit(&third, false).unwrap();
        delu_doc::vfs::write(c.join("Note.xml"), page.replace("first", "outside")).unwrap();
        d.blocks
            .push(Block::new(BlockKind::Text, RichText::plain("a")));
        let save = |s: &SharedStore, key: &EntryKey| {
            s.with(Some(key), |st| st.save_editor_naming_later(key.id(), &d))
        };
        save(&s, &outer).unwrap();
        s.saved(&outer);
        assert!(save(&s, &third).is_err(), "it would write over the change");
    }

    /// Without `saved` the second library's save of the same DocxXML text finds a file it did not load.
    #[test]
    fn without_following_the_save_the_other_refuses() {
        let (mut s, _) = nested("Note.xml", "<title>Note</title>\n<p>first</p>\n");
        let (outer, inner) = ids(&mut s, "Note.xml");
        let mut d = s.load_for_edit(&s.key(&outer), false).unwrap();
        s.load_for_edit(&s.key(&inner), false).unwrap();
        d.blocks
            .push(Block::new(BlockKind::Text, RichText::plain("a")));
        s.with(Some(&s.key(&outer)), |st| {
            st.save_editor_naming_later(&outer, &d)
        })
        .unwrap();
        d.blocks
            .push(Block::new(BlockKind::Text, RichText::plain("b")));
        assert!(
            s.with(Some(&s.key(&inner)), |st| st
                .save_editor_naming_later(&inner, &d))
                .is_err()
        );
    }
}
