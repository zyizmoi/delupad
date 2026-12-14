//! Settings › About → "Remove Delupad's data…": the plan the sheet shows and the removal it
//! confirms.
//!
//! The notes are the one thing this never deletes. Every note folder (each top-level folder and
//! the library) is resolved first: a path that is one, holds one, or sits inside one is left
//! alone, and the sheet says where the kept notes are.

use std::path::{Path, PathBuf};

/// The keychain services Delupad itself writes: its AI keys and ChatGPT sign-in
/// (`pad.delu.reader`), and its sync token, git tokens and SSH keys (`app.delu.pad`).
pub const CREDENTIAL_SERVICES: &[&str] = &["pad.delu.reader", "app.delu.pad"];

/// The folder each library keeps beside its notes: index, settings, Trash, history, graph.
pub const SIDECAR: &str = ".delu";

/// What the sheet shows and the confirm removes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Plan {
    /// Every note folder, resolved: nothing here is deleted.
    pub note_folders: Vec<PathBuf>,
    /// App data and cache folders to remove, minus the note folders inside them.
    pub data_dirs: Vec<PathBuf>,
    /// Unsaved text waiting in the recovery folders: the sheet warns with this count.
    pub recovery_copies: usize,
    /// `.delu` folders inside the note folders: the optional removal.
    pub sidecar_dirs: Vec<PathBuf>,
    /// Note folders that live inside an app data folder: they stay, and the sheet says where.
    pub kept_inside: Vec<PathBuf>,
}

impl Plan {
    /// Resolves the note folders and the folders to remove, and counts what the sheet warns
    /// about. Nothing is deleted here.
    pub fn build(
        note_folders: impl IntoIterator<Item = PathBuf>,
        data_dirs: impl IntoIterator<Item = PathBuf>,
    ) -> Self {
        let note_folders = unique(note_folders.into_iter().map(|p| resolved(&p)));
        let data_dirs = unique(data_dirs.into_iter().map(|p| resolved(&p)));
        let recovery_copies = data_dirs
            .iter()
            .map(|d| count_recovery_copies(&d.join("recovery")))
            .sum();
        let sidecar_dirs = note_folders
            .iter()
            .map(|n| n.join(SIDECAR))
            .filter(|d| d.is_dir())
            .collect();
        let kept_inside = note_folders
            .iter()
            .filter(|n| data_dirs.iter().any(|d| n.starts_with(d)))
            .cloned()
            .collect();
        Self {
            note_folders,
            data_dirs,
            recovery_copies,
            sidecar_dirs,
            kept_inside,
        }
    }
}

/// What the sheet has decided when the user confirms.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ask {
    /// What the sheet lists and the confirm removes.
    pub plan: Plan,
    /// The unchecked option: also remove the `.delu` folders beside the notes.
    pub sidecars: bool,
}

impl Ask {
    /// The sheet's first state: sidecars off (the owner's default: the Trash stays).
    pub fn new(plan: Plan) -> Self {
        Self {
            plan,
            sidecars: false,
        }
    }
}

/// Deletes every saved credential of one keychain service.
pub trait Credentials {
    /// Returns how many entries were deleted.
    ///
    /// # Errors
    /// The store's message when it cannot be opened or cannot delete.
    fn delete_service(&self, service: &str) -> Result<usize, String>;
}

/// The real keychain.
pub struct Keychain;

impl Credentials for Keychain {
    fn delete_service(&self, service: &str) -> Result<usize, String> {
        // No usable keychain on this machine: the app kept its secrets in memory, so there is
        // nothing of Delupad's to remove here.
        let Ok(store) = delu_native::KeyringSecretStore::platform(service) else {
            return Ok(0);
        };
        store.delete_all().map_err(|e| e.to_string())
    }
}

/// What the removal did, for the error it shows before deciding to quit.
#[derive(Debug, Default)]
pub struct Report {
    /// Paths removed whole.
    pub removed: Vec<PathBuf>,
    /// Credential entries deleted.
    pub credentials: usize,
    /// What could not be removed, one line each.
    pub errors: Vec<String>,
}

impl Report {
    /// Nothing failed: the app may quit.
    pub fn ok(&self) -> bool {
        self.errors.is_empty()
    }
}

/// Removes the plan's app data, the optional `.delu` folders, and Delupad's credential items.
/// It never removes a note folder, nor anything inside one (except the `.delu` folder of a
/// note folder, and only when `sidecars` is on).
pub fn remove(plan: &Plan, sidecars: bool, creds: &dyn Credentials) -> Report {
    let mut report = Report::default();
    for dir in &plan.data_dirs {
        remove_tree(dir, &plan.note_folders, &mut report);
    }
    if sidecars {
        for sidecar in &plan.sidecar_dirs {
            // The note folder holding this `.delu` is not a reason to refuse it; every other
            // note folder still is.
            let parent = sidecar.parent().unwrap_or(sidecar.as_path());
            let others: Vec<PathBuf> = plan
                .note_folders
                .iter()
                .filter(|n| n.as_path() != parent)
                .cloned()
                .collect();
            remove_tree(sidecar, &others, &mut report);
        }
    }
    for service in CREDENTIAL_SERVICES {
        match creds.delete_service(service) {
            Ok(n) => report.credentials += n,
            Err(e) => report.errors.push(format!("{service}: {e}")),
        }
    }
    report
}

/// Removes `path` and what is under it, but never a path in `protected` nor anything inside
/// one. A path that is protected, or sits inside one, is left untouched.
fn remove_tree(path: &Path, protected: &[PathBuf], report: &mut Report) {
    let path = resolved(path);
    if protected.iter().any(|p| same_or_inside(&path, p)) {
        return;
    }
    let Ok(meta) = std::fs::symlink_metadata(&path) else {
        return; // nothing there
    };
    if !meta.is_dir() {
        match std::fs::remove_file(&path) {
            Ok(()) => report.removed.push(path),
            Err(e) => report.errors.push(format!("{}: {e}", path.display())),
        }
        return;
    }
    let kept = remove_contents(&path, protected, report);
    if kept {
        // The notes inside stay, and the folder holding them with them.
        return;
    }
    match std::fs::remove_dir(&path) {
        Ok(()) => report.removed.push(path),
        Err(e) => report.errors.push(format!("{}: {e}", path.display())),
    }
}

/// Empties `dir` but keeps every protected path under it. Returns whether anything was kept
/// (so `dir` itself must stay).
fn remove_contents(dir: &Path, protected: &[PathBuf], report: &mut Report) -> bool {
    let mut kept = false;
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) => {
            report.errors.push(format!("{}: {e}", dir.display()));
            return true;
        }
    };
    for entry in entries.flatten() {
        let child = resolved(&entry.path());
        if protected.contains(&child) {
            kept = true;
            continue;
        }
        if protected.iter().any(|p| p.starts_with(&child)) {
            // An ancestor of a note folder: go in and keep the notes, remove the rest.
            let is_dir = std::fs::symlink_metadata(&child).is_ok_and(|m| m.is_dir());
            if is_dir {
                kept |= remove_contents(&child, protected, report);
            } else {
                kept = true;
            }
            continue;
        }
        let is_dir = std::fs::symlink_metadata(&child).is_ok_and(|m| m.is_dir());
        let done = if is_dir {
            std::fs::remove_dir_all(&child)
        } else {
            std::fs::remove_file(&child)
        };
        match done {
            Ok(()) => report.removed.push(child),
            Err(e) => report.errors.push(format!("{}: {e}", child.display())),
        }
    }
    kept
}

/// `path` is `other` or lives under it.
fn same_or_inside(path: &Path, other: &Path) -> bool {
    path == other || path.starts_with(other)
}

/// Counts the unsaved recovery copies (`<uuid>.xml`, under one folder per library).
fn count_recovery_copies(dir: &Path) -> usize {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    let mut n = 0;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            n += count_recovery_copies(&path);
        } else if path.extension().is_some_and(|x| x == "xml") {
            n += 1;
        }
    }
    n
}

/// A path as this system really names it: symlinks followed when it exists, `\\?\` stripped
/// on Windows.
fn resolved(path: &Path) -> PathBuf {
    match std::fs::canonicalize(path) {
        Ok(p) => delu_doc::top_folders::plain(p),
        Err(_) => delu_doc::top_folders::plain(path.to_path_buf()),
    }
}

/// The paths without repeats, first one kept.
fn unique(paths: impl IntoIterator<Item = PathBuf>) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    for p in paths {
        if !out.contains(&p) {
            out.push(p);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::collections::BTreeMap;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT: AtomicU64 = AtomicU64::new(0);

    /// A temp folder removed when the test ends.
    struct Temp(PathBuf);

    impl Temp {
        fn new(name: &str) -> Self {
            let n = NEXT.fetch_add(1, Ordering::Relaxed);
            let dir =
                std::env::temp_dir().join(format!("delu-remove-{}-{name}-{n}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
        fn path(&self) -> &Path {
            &self.0
        }
        fn dir(&self, rel: &str) -> PathBuf {
            let p = self.0.join(rel);
            std::fs::create_dir_all(&p).unwrap();
            p
        }
        fn file(&self, rel: &str) -> PathBuf {
            let p = self.0.join(rel);
            if let Some(parent) = p.parent() {
                std::fs::create_dir_all(parent).unwrap();
            }
            std::fs::write(&p, b"x").unwrap();
            p
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[derive(Default)]
    struct FakeKeychain {
        items: RefCell<BTreeMap<String, Vec<String>>>,
        asked: RefCell<Vec<String>>,
    }

    impl FakeKeychain {
        fn with(&self, service: &str, keys: &[&str]) {
            self.items.borrow_mut().insert(
                service.to_owned(),
                keys.iter().map(|k| (*k).to_owned()).collect(),
            );
        }
    }

    impl Credentials for FakeKeychain {
        fn delete_service(&self, service: &str) -> Result<usize, String> {
            self.asked.borrow_mut().push(service.to_owned());
            Ok(self
                .items
                .borrow_mut()
                .remove(service)
                .map_or(0, |v| v.len()))
        }
    }

    #[test]
    fn refuses_a_note_folder_itself() {
        let t = Temp::new("refuse-self");
        let note = t.dir("notes");
        let kept = note.join("a.md");
        std::fs::write(&kept, b"my words").unwrap();
        let mut report = Report::default();
        remove_tree(&note, &[resolved(&note)], &mut report);
        assert!(kept.exists(), "the note and its folder stay");
        assert!(report.removed.is_empty());
    }

    #[test]
    fn refuses_what_sits_inside_a_note_folder() {
        let t = Temp::new("refuse-inside");
        let note = t.dir("notes");
        let data = t.dir("notes/cache");
        let file = data.join("x");
        std::fs::write(&file, b"x").unwrap();
        let mut report = Report::default();
        remove_tree(&data, &[resolved(&note)], &mut report);
        assert!(file.exists(), "nothing inside a note folder goes");
        assert!(report.removed.is_empty());
    }

    #[test]
    fn keeps_a_note_folder_nested_in_the_data_folder() {
        let t = Temp::new("nested");
        let data = t.dir("data");
        let note = t.dir("data/Documents/notes");
        let kept = note.join("a.md");
        std::fs::write(&kept, b"my words").unwrap();
        let junk = data.join("settings/preferences.json");
        std::fs::create_dir_all(junk.parent().unwrap()).unwrap();
        std::fs::write(&junk, b"{}").unwrap();
        let plan = Plan::build([note.clone()], [data.clone()]);
        assert_eq!(plan.kept_inside, vec![resolved(&note)]);
        let report = remove(&plan, false, &FakeKeychain::default());
        assert!(report.ok(), "{:?}", report.errors);
        assert!(kept.exists(), "the nested notes stay");
        assert!(!junk.exists(), "the rest of the data folder goes");
        assert!(data.exists(), "the folder holding the notes stays");
    }

    #[test]
    fn removes_only_delu_pads_credential_items() {
        let t = Temp::new("creds");
        let data = t.dir("data");
        let kc = FakeKeychain::default();
        kc.with("pad.delu.reader", &["provider/anthropic", "chatgpt/tokens"]);
        kc.with("app.delu.pad", &["delu-sync/v1/identity"]);
        kc.with("another-app", &["secret"]);
        let plan = Plan::build([], [data]);
        let report = remove(&plan, false, &kc);
        assert_eq!(report.credentials, 3);
        assert_eq!(*kc.asked.borrow(), CREDENTIAL_SERVICES);
        let items = kc.items.borrow();
        assert!(!items.contains_key("pad.delu.reader"));
        assert!(!items.contains_key("app.delu.pad"));
        assert_eq!(items["another-app"], vec!["secret".to_owned()]);
    }

    #[test]
    fn leaves_the_notes_and_their_sidecar_when_the_option_is_off() {
        let t = Temp::new("sidecar-off");
        let note = t.dir("notes");
        let note_file = note.join("a.md");
        std::fs::write(&note_file, b"my words").unwrap();
        let sidecar = t.dir("notes/.delu/graph");
        let graph = sidecar.join("relations.jsonl");
        std::fs::write(&graph, b"{}").unwrap();
        let data = t.dir("data");
        let junk = data.join("index.json");
        std::fs::write(&junk, b"{}").unwrap();
        let plan = Plan::build([note.clone()], [data.clone()]);
        assert_eq!(plan.sidecar_dirs, vec![resolved(&note.join(SIDECAR))]);
        let report = remove(&plan, false, &FakeKeychain::default());
        assert!(report.ok(), "{:?}", report.errors);
        assert!(!data.exists());
        assert!(note_file.exists());
        assert!(graph.exists(), "the .delu folder stays unless asked");
    }

    #[test]
    fn removes_the_sidecar_only_when_asked() {
        let t = Temp::new("sidecar-on");
        let note = t.dir("notes");
        let note_file = note.join("a.md");
        std::fs::write(&note_file, b"my words").unwrap();
        let sidecar = t.dir("notes/.delu");
        let graph = sidecar.join("graph.json");
        std::fs::write(&graph, b"{}").unwrap();
        let plan = Plan::build([note.clone()], [t.dir("data")]);
        let report = remove(&plan, true, &FakeKeychain::default());
        assert!(report.ok(), "{:?}", report.errors);
        assert!(!sidecar.exists(), "the .delu folder goes");
        assert!(note_file.exists(), "the note stays");
    }

    #[test]
    fn counts_unsaved_recovery_copies() {
        let t = Temp::new("recovery");
        let data = t.dir("data");
        t.file("data/recovery/lib-1/one.xml");
        t.file("data/recovery/lib-1/two.xml");
        t.file("data/recovery/lib-1/not-a-copy.json");
        t.file("data/recovery/lib-2/three.xml");
        let plan = Plan::build([], [data]);
        assert_eq!(plan.recovery_copies, 3);
    }

    #[test]
    fn lists_the_real_note_folders() {
        let t = Temp::new("notes-list");
        let a = t.dir("notes-a");
        let b = t.dir("notes-b");
        // The same folder twice (a library that is also a top folder) is listed once.
        let plan = Plan::build([a.clone(), b.clone(), a.clone()], [t.dir("data")]);
        assert_eq!(plan.note_folders, vec![resolved(&a), resolved(&b)]);
    }

    #[test]
    fn a_missing_data_folder_is_not_an_error() {
        let t = Temp::new("missing");
        let plan = Plan::build([], [t.path().join("never-created")]);
        let report = remove(&plan, false, &FakeKeychain::default());
        assert!(report.ok(), "{:?}", report.errors);
    }
}
