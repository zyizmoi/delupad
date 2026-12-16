//! Settings › About → "Remove Delupad's data…": the plan the sheet shows and the removal it
//! confirms.
//!
//! The notes are the one thing this never deletes. Every note folder (each top-level folder and
//! the library) is resolved first: a path that is one, holds one, or sits inside one is left
//! alone, and the sheet says where the kept notes are.

use std::path::{Path, PathBuf};

/// Every keychain service Delupad writes or has written: the current and legacy service
/// for its AI keys and ChatGPT sign-in, and the current and legacy service for its sync
/// token, git tokens and SSH keys. Removal clears all four, so a key saved by an older
/// build can never come back after "Remove Delupad's data".
pub const CREDENTIAL_SERVICES: &[&str] = &[
    delu_native::AI_KEYS_SERVICE,
    delu_native::AI_KEYS_LEGACY_SERVICE,
    delu_native::SYNC_GIT_SERVICE,
    delu_native::SYNC_GIT_LEGACY_SERVICE,
];

/// The folder each library keeps beside its notes: index, settings, Trash, history, graph.
pub const SIDECAR: &str = ".delu";

/// What the sheet shows and the confirm removes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Plan {
    /// Every note folder, resolved: the comparison set removals are refused
    /// against, and what the sheet lists. Nothing here is deleted, and no
    /// resolved path is ever a deletion target.
    pub note_folders: Vec<PathBuf>,
    /// App data and cache folders to remove, minus the note folders inside
    /// them, in the spelling they were given (never resolved): a root that
    /// is a link must reach removal as a link, so only the link goes.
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
        // Data roots stay as given. Resolving one here would collapse a root
        // link onto its target before removal ever lstats it, and removal
        // would then delete the target folder — everything beside the notes
        // in it included. The resolved form is comparison-only below, for
        // refusing overlap with the note folders.
        let data_dirs = unique(data_dirs);
        let data_resolved: Vec<PathBuf> = data_dirs.iter().map(|p| resolved(p)).collect();
        // A linked root loses only the link, so nothing behind it is counted
        // as about to be lost.
        let recovery_copies = data_dirs
            .iter()
            .filter(|d| !std::fs::symlink_metadata(d).is_ok_and(|m| is_link(&m)))
            .map(|d| count_recovery_copies(&d.join("recovery")))
            .sum();
        let sidecar_dirs = note_folders
            .iter()
            .map(|n| n.join(SIDECAR))
            // A `.delu` that is a link still counts: removal unlinks it, never its target.
            // The `.delu` component itself is never resolved; `remove_tree`
            // lstats it before touching anything.
            .filter(|d| std::fs::symlink_metadata(d).is_ok_and(|m| m.is_dir() || is_link(&m)))
            .collect();
        let kept_inside = note_folders
            .iter()
            .filter(|n| data_resolved.iter().any(|d| n.starts_with(d)))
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
        // A forced-memory run (harness, devtools script, perf probe) never touches the
        // real keychain: this session stored nothing there, so nothing is deleted.
        if crate::delu_settings::secrets_forced_memory() {
            return Ok(0);
        }
        // An unusable keychain is an error, not an empty one: entries may still be
        // there, so the removal must not report success and quit over them.
        let store =
            delu_native::KeyringSecretStore::platform(service).map_err(|e| e.to_string())?;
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
    // Every root is classified by lstat, in the spelling it was given: a
    // root that is a link is unlinked itself, never resolved into the
    // folder behind it. `resolved_path` is for comparison against the
    // protected note folders only; no removal below uses it.
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return; // nothing there
    };
    let resolved_path = resolved(path);
    if is_link(&meta) {
        // Never followed: the link goes, nothing behind it is touched. The one
        // exception is a link that *is* a protected note folder (an alias for
        // it): that entry stays, like the folder it names.
        if protected.contains(&resolved_path) {
            report.errors.push(format!(
                "{}: kept because it is a note folder",
                path.display()
            ));
            return;
        }
        match unlink_link(path) {
            Ok(()) => report.removed.push(path.to_path_buf()),
            Err(e) => report.errors.push(format!("{}: {e}", path.display())),
        }
        return;
    }
    if protected.iter().any(|p| same_or_inside(&resolved_path, p)) {
        report.errors.push(format!(
            "{}: kept because it is a note folder",
            path.display()
        ));
        return;
    }
    if !meta.is_dir() {
        match std::fs::remove_file(path) {
            Ok(()) => report.removed.push(path.to_path_buf()),
            Err(e) => report.errors.push(format!("{}: {e}", path.display())),
        }
        return;
    }
    let kept = remove_contents(path, protected, report);
    if kept {
        // The notes inside stay, and the folder holding them with them.
        return;
    }
    match std::fs::remove_dir(path) {
        Ok(()) => report.removed.push(path.to_path_buf()),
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
        let entry_path = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&entry_path) else {
            continue; // gone since the listing
        };
        if is_link(&meta) {
            // Only the link itself goes. Its target is re-checked against the
            // note folders so a link naming one exactly stays with it, but a
            // link merely pointing into one is unlinked without touching the
            // notes behind it.
            let target = resolved(&entry_path);
            if protected.contains(&target) {
                kept = true;
                continue;
            }
            match unlink_link(&entry_path) {
                Ok(()) => report.removed.push(entry_path),
                Err(e) => report.errors.push(format!("{}: {e}", entry_path.display())),
            }
            continue;
        }
        // The resolved child is comparison-only; removal uses `entry_path`,
        // the spelling lstat just classified.
        let child = resolved(&entry_path);
        if protected.iter().any(|p| same_or_inside(&child, p)) {
            kept = true;
            continue;
        }
        if protected.iter().any(|p| p.starts_with(&child)) {
            // An ancestor of a note folder: go in and keep the notes, remove the rest.
            if meta.is_dir() {
                kept |= remove_contents(&entry_path, protected, report);
            } else {
                kept = true;
            }
            continue;
        }
        match remove_entry_no_follow(&entry_path, &child) {
            Ok(()) => report.removed.push(entry_path),
            Err(e) => report.errors.push(format!("{}: {e}", entry_path.display())),
        }
    }
    kept
}

/// Whether `meta` (from `symlink_metadata`, never `metadata`) is a link: a
/// symlink, or on Windows any reparse point, junctions included.
fn is_link(meta: &std::fs::Metadata) -> bool {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::fs::MetadataExt;
        /// `FILE_ATTRIBUTE_REPARSE_POINT`: the entry is a link of some kind.
        const REPARSE_POINT: u32 = 0x400;
        if meta.file_attributes() & REPARSE_POINT != 0 {
            return true;
        }
    }
    meta.file_type().is_symlink()
}

/// Removes a link itself. On Windows a link to a folder comes off with
/// `remove_dir`; a link to a file with `remove_file`.
fn unlink_link(path: &Path) -> std::io::Result<()> {
    #[cfg(target_os = "windows")]
    {
        std::fs::remove_file(path).or_else(|_| std::fs::remove_dir(path))
    }
    #[cfg(not(target_os = "windows"))]
    {
        std::fs::remove_file(path)
    }
}

/// Removes `path` and, for a real folder, everything under it, without ever
/// following a link: links met on the way are unlinked themselves, and a
/// real entry whose resolved path escapes `root` is refused.
fn remove_entry_no_follow(path: &Path, root: &Path) -> std::io::Result<()> {
    let meta = std::fs::symlink_metadata(path)?;
    if is_link(&meta) {
        return unlink_link(path);
    }
    if !resolved(path).starts_with(root) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "refusing to remove a path outside the folder being removed",
        ));
    }
    if meta.is_dir() {
        for entry in std::fs::read_dir(path)? {
            remove_entry_no_follow(&entry?.path(), root)?;
        }
        std::fs::remove_dir(path)
    } else {
        std::fs::remove_file(path)
    }
}

/// `path` is `other` or lives under it.
fn same_or_inside(path: &Path, other: &Path) -> bool {
    path == other || path.starts_with(other)
}

/// Counts the unsaved recovery copies (`<uuid>.xml`, under one folder per library).
/// Links are never followed, so a loop under `recovery/` cannot spin the count
/// and a link out cannot inflate it; the depth bound covers the rest.
fn count_recovery_copies(dir: &Path) -> usize {
    count_recovery_in(dir, 0)
}

fn count_recovery_in(dir: &Path, depth: usize) -> usize {
    if depth > 64 {
        return 0;
    }
    let Ok(meta) = std::fs::symlink_metadata(dir) else {
        return 0;
    };
    if is_link(&meta) || !meta.is_dir() {
        return 0;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    let mut n = 0;
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if is_link(&meta) {
            continue;
        } else if meta.is_dir() {
            n += count_recovery_in(&path, depth + 1);
        } else if path.extension().is_some_and(|x| x == "xml") {
            n += 1;
        }
    }
    n
}

/// A path as this system really names it: symlinks followed when it exists, `\\?\` stripped
/// on Windows. A path that does not exist yet (an unplugged disk, a denied
/// folder) is joined onto its nearest existing ancestor, canonicalized, with
/// `..` walked off lexically, so it matches the spelling an existing child
/// enumerates with.
fn resolved(path: &Path) -> PathBuf {
    use std::path::Component;
    for ancestor in path.ancestors() {
        let Ok(real) = std::fs::canonicalize(ancestor) else {
            continue;
        };
        let Ok(rest) = path.strip_prefix(ancestor) else {
            continue;
        };
        let mut out = delu_doc::top_folders::plain(real);
        for part in rest.components() {
            match part {
                Component::Normal(name) => out.push(name),
                Component::ParentDir => {
                    out.pop();
                }
                Component::CurDir | Component::RootDir | Component::Prefix(_) => {}
            }
        }
        return out;
    }
    delu_doc::top_folders::plain(path.to_path_buf())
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
        assert!(
            !report.errors.is_empty(),
            "a refused folder is reported, not silent"
        );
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
        assert!(
            !report.errors.is_empty(),
            "a refused folder is reported, not silent"
        );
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
        kc.with(delu_native::AI_KEYS_SERVICE, &["provider/anthropic"]);
        kc.with(
            delu_native::AI_KEYS_LEGACY_SERVICE,
            &["provider/anthropic", "chatgpt/tokens"],
        );
        kc.with(delu_native::SYNC_GIT_SERVICE, &["delu-sync/v1/identity"]);
        kc.with(delu_native::SYNC_GIT_LEGACY_SERVICE, &["git-token:x"]);
        kc.with("another-app", &["secret"]);
        let plan = Plan::build([], [data]);
        let report = remove(&plan, false, &kc);
        assert_eq!(report.credentials, 5);
        assert_eq!(*kc.asked.borrow(), CREDENTIAL_SERVICES);
        assert_eq!(CREDENTIAL_SERVICES.len(), 4);
        let items = kc.items.borrow();
        for service in CREDENTIAL_SERVICES {
            assert!(!items.contains_key(*service), "{service} cleared");
        }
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

    #[test]
    fn resolves_a_missing_path_onto_its_existing_parent() {
        let t = Temp::new("resolved-missing");
        let notes = t.dir("notes");
        let missing = notes.join("gone/../other");
        assert_eq!(resolved(&missing), resolved(&notes.join("other")));
    }

    #[cfg(unix)]
    fn link_to(target: &Path, link: &Path) {
        std::os::unix::fs::symlink(target, link).unwrap();
    }

    #[cfg(unix)]
    fn link_gone(path: &Path) -> bool {
        std::fs::symlink_metadata(path).is_err()
    }

    #[cfg(unix)]
    #[test]
    fn a_symlinked_file_loses_only_the_link() {
        let t = Temp::new("link-file");
        let note = t.dir("notes");
        let kept = note.join("a.md");
        std::fs::write(&kept, b"my words").unwrap();
        let data = t.dir("data");
        link_to(&kept, &data.join("link.md"));
        let plan = Plan::build([note], [data.clone()]);
        let report = remove(&plan, false, &FakeKeychain::default());
        assert!(report.ok(), "{:?}", report.errors);
        assert_eq!(std::fs::read(&kept).unwrap(), b"my words");
        assert!(link_gone(&data.join("link.md")), "the link itself goes");
        assert!(!data.exists(), "the data folder goes once emptied");
    }

    #[cfg(unix)]
    #[test]
    fn a_symlinked_folder_into_the_notes_loses_only_the_link() {
        let t = Temp::new("link-into-notes");
        let note = t.dir("notes");
        let sub = t.dir("notes/sub");
        let kept = sub.join("a.md");
        std::fs::write(&kept, b"my words").unwrap();
        let data = t.dir("data");
        t.dir("data/junk/inner");
        link_to(&sub, &data.join("link"));
        link_to(&sub, &data.join("junk/inner/nested-link"));
        let plan = Plan::build([note], [data.clone()]);
        let report = remove(&plan, false, &FakeKeychain::default());
        assert!(report.ok(), "{:?}", report.errors);
        assert_eq!(std::fs::read(&kept).unwrap(), b"my words");
        assert!(link_gone(&data.join("link")), "the top link goes");
        assert!(!data.exists(), "the data folder goes once emptied");
    }

    #[cfg(unix)]
    #[test]
    fn a_symlinked_folder_to_the_notes_parent_keeps_the_siblings() {
        let t = Temp::new("link-to-parent");
        let docs = t.dir("Documents");
        let note = t.dir("Documents/notes");
        let kept = note.join("a.md");
        std::fs::write(&kept, b"my words").unwrap();
        let sibling = docs.join("other.txt");
        std::fs::write(&sibling, b"mine").unwrap();
        let data = t.dir("data");
        link_to(&docs, &data.join("link"));
        let plan = Plan::build([note], [data.clone()]);
        let report = remove(&plan, false, &FakeKeychain::default());
        assert!(report.ok(), "{:?}", report.errors);
        assert_eq!(std::fs::read(&sibling).unwrap(), b"mine");
        assert_eq!(std::fs::read(&kept).unwrap(), b"my words");
        assert!(link_gone(&data.join("link")), "the link itself goes");
        assert!(!data.exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_symlinked_sidecar_loses_only_the_link() {
        let t = Temp::new("link-sidecar");
        let note = t.dir("notes");
        let sub = t.dir("notes/sub");
        let kept = sub.join("a.md");
        std::fs::write(&kept, b"my words").unwrap();
        link_to(&sub, &note.join(SIDECAR));
        let plan = Plan::build([note.clone()], [t.dir("data")]);
        assert_eq!(
            plan.sidecar_dirs.len(),
            1,
            "a linked .delu is still offered"
        );
        let report = remove(&plan, true, &FakeKeychain::default());
        assert!(report.ok(), "{:?}", report.errors);
        assert_eq!(std::fs::read(&kept).unwrap(), b"my words");
        assert!(link_gone(&note.join(SIDECAR)), "the .delu link itself goes");
    }

    #[cfg(unix)]
    #[test]
    fn a_link_loop_is_unlinked_not_followed() {
        let t = Temp::new("link-loop");
        let note = t.dir("notes");
        let kept = note.join("a.md");
        std::fs::write(&kept, b"my words").unwrap();
        let data = t.dir("data");
        t.file("data/recovery/lib/one.xml");
        link_to(&data.join("recovery"), &data.join("recovery/loop"));
        link_to(&data, &data.join("loop"));
        let plan = Plan::build([note], [data.clone()]);
        assert_eq!(plan.recovery_copies, 1, "the loop is not counted through");
        let report = remove(&plan, false, &FakeKeychain::default());
        assert!(report.ok(), "{:?}", report.errors);
        assert_eq!(std::fs::read(&kept).unwrap(), b"my words");
        assert!(!data.exists(), "loop links go with the folder, unfollowed");
    }

    #[cfg(unix)]
    #[test]
    fn a_link_that_is_the_note_folder_itself_stays() {
        let t = Temp::new("link-is-notes");
        let note = t.dir("notes");
        let kept = note.join("a.md");
        std::fs::write(&kept, b"my words").unwrap();
        let data = t.dir("data");
        let junk = data.join("junk.txt");
        std::fs::write(&junk, b"{}").unwrap();
        link_to(&note, &data.join("notes-link"));
        let plan = Plan::build([note], [data.clone()]);
        let report = remove(&plan, false, &FakeKeychain::default());
        assert!(report.ok(), "{:?}", report.errors);
        assert_eq!(std::fs::read(&kept).unwrap(), b"my words");
        assert!(
            std::fs::symlink_metadata(data.join("notes-link")).is_ok(),
            "an alias for the note folder itself stays"
        );
        assert!(!junk.exists(), "the rest of the data folder goes");
        assert!(data.exists(), "the folder holding the kept link stays");
    }

    #[cfg(unix)]
    #[test]
    fn a_data_root_link_to_the_notes_parent_loses_only_the_link() {
        let t = Temp::new("root-link-parent");
        let docs = t.dir("Documents");
        let note = t.dir("Documents/notes");
        let kept = note.join("a.md");
        std::fs::write(&kept, b"my words").unwrap();
        let sibling = docs.join("other.txt");
        std::fs::write(&sibling, b"mine").unwrap();
        let root = t.path().join("data-root");
        link_to(&docs, &root);
        let plan = Plan::build([note.clone()], [root.clone()]);
        assert_eq!(
            plan.data_dirs,
            vec![root.clone()],
            "the root is not resolved"
        );
        let report = remove(&plan, false, &FakeKeychain::default());
        assert!(report.ok(), "{:?}", report.errors);
        assert!(link_gone(&root), "the root link itself goes");
        assert_eq!(
            std::fs::read(&sibling).unwrap(),
            b"mine",
            "siblings beside the notes survive"
        );
        assert_eq!(std::fs::read(&kept).unwrap(), b"my words");
    }

    #[cfg(unix)]
    #[test]
    fn a_data_root_link_to_the_note_folder_stays_with_an_error() {
        let t = Temp::new("root-link-notes");
        let note = t.dir("notes");
        let kept = note.join("a.md");
        std::fs::write(&kept, b"my words").unwrap();
        let root = t.path().join("data-root");
        link_to(&note, &root);
        let plan = Plan::build([note], [root.clone()]);
        let report = remove(&plan, false, &FakeKeychain::default());
        assert!(!report.ok(), "a refused root is reported, not silent");
        assert!(
            std::fs::symlink_metadata(&root).is_ok(),
            "an alias for the note folder itself stays"
        );
        assert_eq!(std::fs::read(&kept).unwrap(), b"my words");
    }

    #[cfg(unix)]
    #[test]
    fn a_delu_root_link_loses_only_the_link() {
        let t = Temp::new("delu-root-link");
        let note = t.dir("notes");
        let kept = note.join("a.md");
        std::fs::write(&kept, b"my words").unwrap();
        let elsewhere = t.dir("elsewhere/sub");
        let sibling = elsewhere.join("keep.txt");
        std::fs::write(&sibling, b"mine").unwrap();
        link_to(&elsewhere, &note.join(SIDECAR));
        let plan = Plan::build([note.clone()], [t.dir("data")]);
        assert_eq!(
            plan.sidecar_dirs.len(),
            1,
            "a linked .delu is still offered"
        );
        let report = remove(&plan, true, &FakeKeychain::default());
        assert!(report.ok(), "{:?}", report.errors);
        assert!(link_gone(&note.join(SIDECAR)), "the .delu link itself goes");
        assert_eq!(
            std::fs::read(&sibling).unwrap(),
            b"mine",
            "the folder behind the link survives"
        );
        assert_eq!(std::fs::read(&kept).unwrap(), b"my words");
    }

    #[cfg(unix)]
    #[test]
    fn a_root_link_to_the_filesystem_root_loses_only_the_link() {
        let t = Temp::new("root-link-slash");
        let note = t.dir("notes");
        let kept = note.join("a.md");
        std::fs::write(&kept, b"my words").unwrap();
        let root = t.path().join("data-root");
        link_to(Path::new("/"), &root);
        let plan = Plan::build([note], [root.clone()]);
        let report = remove(&plan, false, &FakeKeychain::default());
        assert!(report.ok(), "{:?}", report.errors);
        assert!(link_gone(&root), "the root link itself goes");
        assert!(Path::new("/").exists(), "the filesystem root is untouched");
        assert_eq!(std::fs::read(&kept).unwrap(), b"my words");
    }

    #[cfg(unix)]
    #[test]
    fn a_root_link_to_the_home_folder_loses_only_the_link() {
        // A simulated home folder: documents and files that are not Delupad's.
        let t = Temp::new("root-link-home");
        let home = t.dir("home");
        let note = t.dir("home/Documents/notes");
        let kept = note.join("a.md");
        std::fs::write(&kept, b"my words").unwrap();
        let sibling = t.file("home/Documents/other.txt");
        let photo = t.file("home/Pictures/photo.jpg");
        let root = t.path().join("data-root");
        link_to(&home, &root);
        let plan = Plan::build([note.clone()], [root.clone()]);
        let report = remove(&plan, false, &FakeKeychain::default());
        assert!(report.ok(), "{:?}", report.errors);
        assert!(link_gone(&root), "the root link itself goes");
        assert_eq!(std::fs::read(&kept).unwrap(), b"my words");
        assert!(sibling.exists(), "the home folder's own files survive");
        assert!(photo.exists(), "the home folder's own files survive");
    }
}
