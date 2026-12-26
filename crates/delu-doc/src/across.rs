//! A page or folder moved into another top-level folder: in the Finder, a
//! file put somewhere else. Each top-level folder is a library of its own
//! (its `.delu/library/`, its index), so the move is one library handing entries to
//! another: the files go over (renamed on the same disk, else copied and the
//! originals removed), the entries keep their ids and everything the index
//! says about them (pins, order, 页宽 …), and the source writes them
//! off the way a deletion is written (FORMAT 6: its fields go, which the
//! other devices read as gone).
//!
//! Why the same ids: ids are UUIDs, unique across top-level folders (W14),
//! and nothing in a file names them except a mention across top-level
//! folders, which is written by id (`doc-id`) because no relative path in
//! one library reaches the other. The mentions of what moved from pages left
//! behind become such mentions, and keep working; so do the window's rows,
//! its open document, its undo and anything another top-level folder says
//! about the page by id.
//!
//! What crosses the edge is rewritten as `Store::relocate` does inside one
//! library: pictures and attachments the pages keep in the source (its
//! `.assets/`, or anywhere in it but what moves) are copied into the
//! target's `.assets/`; plain links to files that leave
//! the moved folder are written as paths from where they are now.
//!
//! The order keeps both libraries whole at every step (a crash leaves the
//! page in one of them, at worst in both, never half of it): a copy is made
//! under the target's `.delu/library/moving/` first, out of every listing; the
//! target's index names the entries before their files arrive (an entry
//! without its file is dropped by the next `list`); the files arrive by one
//! rename that replaces nothing (`vfs::rename_new`); only then does the source
//! let go of them. From another disk that is a rename to
//! `.delu/library/leaving/`, where only what still has the copied bytes is
//! deleted and the rest goes back (`let_go`). Whatever is left in
//! `.delu/library/moving/` afterwards is a copy the move no longer needs, and the
//! next move clears it.

use super::comment_copies::{Carry, carried_log, with_home};
use super::relink::LineEdits;
use super::*;

/// Where what moves goes among its new siblings: before one (`None`: last),
/// or at the numbers it had there (撤销 and 重做 put it back so).
#[derive(Clone, Debug, PartialEq)]
pub enum Place {
    Before(Option<String>),
    At(u64, Option<u64>),
}

/// What a move between two top-level folders named what it moved.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Moved {
    id: String,
    /// (old, new) of each entry that took another id.
    renamed: Vec<(String, String)>,
    /// (old, new) file or folder name of what was moved, when it took another.
    names: Option<(String, String)>,
    /// Where it was before, from its top folder.
    from: String,
    /// What the move changed in each file it rewrote: its top folder, its id there now, the lines.
    rewrote: Vec<(PathBuf, String, LineEdits)>,
    /// The comment logs the move wrote for copies (`comment_copies`).
    copied: Vec<String>,
}

impl Moved {
    /// The comment logs the move wrote in the folder for notes that share a `delu-id` with
    /// another: a reader already open on that folder has not read them.
    ///
    /// ```
    /// assert!(delu_doc::store::Moved::kept("a").copied_logs().is_empty());
    /// ```
    #[must_use]
    pub fn copied_logs(&self) -> &[String] {
        &self.copied
    }

    /// A move of `id` that kept every id and name.
    ///
    /// ```
    /// assert_eq!(delu_doc::store::Moved::kept("a").id(), "a");
    /// ```
    #[must_use]
    pub fn kept(id: &str) -> Self {
        Moved {
            id: id.to_string(),
            ..Default::default()
        }
    }

    /// The id, in the folder it went to, of what was moved.
    ///
    /// ```
    /// assert_eq!(delu_doc::store::Moved::kept("a").id(), "a");
    /// ```
    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }

    /// The id, in the folder it went to, of the entry that was `old`.
    ///
    /// ```
    /// assert_eq!(delu_doc::store::Moved::kept("a").new_id("b"), "b");
    /// ```
    #[must_use]
    pub fn new_id<'a>(&'a self, old: &'a str) -> &'a str {
        self.renamed
            .iter()
            .find(|(was, _)| was == old)
            .map_or(old, |(_, new)| new)
    }

    /// (old, new) of each entry that took another id.
    ///
    /// ```
    /// assert!(delu_doc::store::Moved::kept("a").renamed().is_empty());
    /// ```
    #[must_use]
    pub fn renamed(&self) -> &[(String, String)] {
        &self.renamed
    }

    /// What the move back should give, so that undoing it restores ids and the name.
    ///
    /// ```
    /// let wanted = delu_doc::store::Moved::kept("a").undo();
    /// # let _ = wanted;
    /// ```
    #[must_use]
    pub fn undo(&self) -> Wanted {
        Wanted {
            ids: self
                .renamed
                .iter()
                .map(|(old, new)| (new.clone(), old.clone()))
                .collect(),
            name: self.names.as_ref().map(|n| n.0.clone()),
            back_to: Some(self.from.clone()),
            rewrote: self.rewrote.clone(),
        }
    }

    /// What the same move made again should give.
    ///
    /// ```
    /// let wanted = delu_doc::store::Moved::kept("a").redo();
    /// # let _ = wanted;
    /// ```
    #[must_use]
    pub fn redo(&self) -> Wanted {
        Wanted {
            ids: self.renamed.clone(),
            name: self.names.as_ref().map(|n| n.1.clone()),
            ..Default::default()
        }
    }
}

/// Ids and a name a move should give what it moves, where the target has them free.
#[derive(Clone, Debug, Default)]
pub struct Wanted {
    /// (the id it has, the id it should get).
    ids: Vec<(String, String)>,
    name: Option<String>,
    /// The lines to give back, if what moves lands where it was.
    back_to: Option<String>,
    rewrote: Vec<(PathBuf, String, LineEdits)>,
}

#[cfg(test)]
thread_local! {
    /// Tests: the other-disk path, on one disk.
    static OTHER_DISK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether `e` says the two paths are on different disks (a rename cannot move between them).
fn other_disk(e: &std::io::Error) -> bool {
    #[cfg(unix)]
    if e.raw_os_error() == Some(18) {
        return true;
    }
    #[cfg(windows)]
    if e.raw_os_error() == Some(17) {
        return true;
    }
    e.kind() == std::io::ErrorKind::CrossesDevices
}

/// The SHA-256 of each file of a copy, by its path from what was copied (empty: that file itself).
type Sums = HashMap<PathBuf, [u8; 32]>;

fn sum(p: &Path) -> std::io::Result<[u8; 32]> {
    use sha2::Digest as _;
    use std::io::Read as _;
    let mut file = crate::vfs::File::open(p)?;
    let mut hasher = sha2::Sha256::new();
    let mut buf = vec![0; 64 * 1024];
    loop {
        match file.read(&mut buf)? {
            0 => return Ok(hasher.finalize().into()),
            n => hasher.update(&buf[..n]),
        }
    }
}

/// `from` (a file or a folder) copied to `to`, which is not there yet; each file synced, and the
/// sum of what arrived noted in `sums` under its path `rel`.
fn copy_tree(from: &Path, to: &Path, rel: &Path, sums: &mut Sums) -> Result<()> {
    if from.fs_is_dir() {
        crate::vfs::create_dir_all(to)?;
        for e in crate::vfs::read_dir(from)? {
            let e = e?;
            let name = e.file_name();
            copy_tree(&e.path(), &to.join(&name), &rel.join(&name), sums)?;
        }
    } else {
        copy_file(from, to)
            .and_then(|()| sum(to))
            .map(|s| sums.insert(rel.to_path_buf(), s))
            // A broken link says only that there is no such file.
            .with_context(|| {
                let name = from.file_name().unwrap_or_default().to_string_lossy();
                crate::localized_format!("无法复制“{}”", "Could not copy “{}”", name)
            })?;
    }
    Ok(())
}

fn copy_file(from: &Path, to: &Path) -> std::io::Result<()> {
    crate::vfs::copy(from, to)?;
    // Opened for writing: Windows flushes no file through a read-only handle.
    crate::vfs::OpenOptions::new()
        .write(true)
        .open(to)
        .and_then(|f| crate::store::sync_file(&f, crate::store::Flush::Full))
}

/// What has to be true of a copy before its original goes.
struct Proof<'a> {
    /// The sum of each file as it was copied, by its path from what was copied.
    sums: &'a Sums,
    /// Where the copy is now, and the top folder it is in.
    copy: &'a Path,
    top: &'a Path,
}

/// The one place an original is deleted. First the names of the folders made over `copies` go on
/// disk (`flushed`: those that already are), then `proven` reads back that they hold what the
/// original holds, and the delete follows at once: nothing slow lies between them. `Ok(false)` or
/// an error keeps the original.
fn release(
    original: &Path,
    copies: &[PathBuf],
    top: &Path,
    flushed: &mut HashSet<PathBuf>,
    proven: impl FnOnce() -> std::io::Result<bool>,
) -> std::io::Result<bool> {
    for copy in copies {
        flush_over(copy, top, flushed)?;
    }
    if !proven()? {
        return Ok(false);
    }
    crate::vfs::remove_file(original)?;
    Ok(true)
}

/// `release` for a file whose copy at `copy` was made with the sum `copied`: both still have it.
fn release_copied(
    original: &Path,
    copy: PathBuf,
    copied: &[u8; 32],
    top: &Path,
    flushed: &mut HashSet<PathBuf>,
) -> std::io::Result<bool> {
    let proven = || Ok(sum(&copy)? == *copied && sum(original)? == *copied);
    release(original, std::slice::from_ref(&copy), top, flushed, proven)
}

/// `release` for a comment log: `into` are the logs it went to (`true`: under another id, without
/// its homes). Each is flushed and then has every event of the log as it reads now.
fn release_log(log: &Path, into: &[(&Path, bool)]) -> Result<()> {
    let mut flushed = HashSet::new();
    for (to, _) in into {
        // Opened for writing: Windows flushes no file through a read-only handle.
        let file = crate::vfs::OpenOptions::new().write(true).open(to)?;
        crate::store::sync_file(&file, crate::store::Flush::Full)?;
        // Its own top folder: `.delu/annotations/<id>.jsonl` is three below it.
        if let Some(top) = to.ancestors().nth(3) {
            flush_over(to, top, &mut flushed)?;
        }
    }
    let proven = || {
        let now = crate::vfs::read_to_string(log)?;
        for (to, other_id) in into {
            let landed = raw_event_ids(&crate::vfs::read_to_string(to)?);
            if !raw_event_ids(&carried_log(&now, *other_id)).is_subset(&landed) {
                return Ok(false);
            }
        }
        Ok(true)
    };
    anyhow::ensure!(
        release(log, &[], Path::new(""), &mut flushed, proven)?,
        "not every comment is in the target yet"
    );
    Ok(())
}

/// Puts the names of the folders from `copy`'s own up to `top` on disk (Unix: elsewhere a folder
/// cannot be flushed).
fn flush_over(copy: &Path, top: &Path, flushed: &mut HashSet<PathBuf>) -> std::io::Result<()> {
    if !cfg!(unix) {
        return Ok(());
    }
    for dir in copy.ancestors().skip(1) {
        if !flushed.contains(dir) {
            let f = crate::vfs::File::open(dir)?;
            crate::store::sync_file(&f, crate::store::Flush::Full)?;
            // (second review: the time this flush takes, for a test to act in. A no-op in the app.)
            crate::store::step("flushed");
            flushed.insert(dir.to_path_buf());
        }
        if dir == top {
            break;
        }
    }
    Ok(())
}

/// The last step of a move to another disk: the originals leave every listing in one rename, to
/// `out`, and only a file whose copy is proved is deleted (`release`). What changed, or was made
/// since the copy, or has no good copy, goes back where it was; those paths (from `from`) are
/// returned. What cannot go back stays in `out`, which nothing clears.
fn let_go(
    from: &Path,
    out: &Path,
    proof: &Proof<'_>,
    warnings: &mut Vec<String>,
) -> std::io::Result<Vec<PathBuf>> {
    if let Some(dir) = out.parent() {
        crate::vfs::create_dir_all(dir)?;
    }
    crate::vfs::rename(from, out)?;
    crate::store::step("compare");
    let mut back = vec![];
    let mut flushed = HashSet::new();
    sort_out(
        from,
        out,
        Path::new(""),
        proof,
        &mut flushed,
        &mut back,
        warnings,
    );
    Ok(back)
}

/// The files under `p`, a file or a folder, by their paths from it.
fn files_under(p: &Path, rel: &Path, out: &mut Vec<PathBuf>) {
    let Ok(found) = p.fs_symlink_metadata() else {
        return;
    };
    if !found.is_dir() {
        out.push(rel.to_path_buf());
        return;
    }
    for e in crate::vfs::read_dir(p).into_iter().flatten().flatten() {
        files_under(&e.path(), &rel.join(e.file_name()), out);
    }
}

/// The own number of each file of what is at `from`, by its path from it.
fn numbers_under(from: &Path) -> Vec<(PathBuf, (u64, u64, u64))> {
    let mut files = vec![];
    files_under(from, Path::new(""), &mut files);
    files
        .into_iter()
        .filter_map(|rel| {
            let number = crate::vfs::file_identity(&under(from, &rel)).filter(|n| n.2 != 0)?;
            Some((rel, number))
        })
        .collect()
}

/// `rel` from `top`; `top` itself when `rel` is empty.
fn under(top: &Path, rel: &Path) -> PathBuf {
    if rel.as_os_str().is_empty() {
        top.to_path_buf()
    } else {
        top.join(rel)
    }
}

/// `let_go` for `at`, which was at `from`/`rel`.
fn sort_out(
    from: &Path,
    at: &Path,
    rel: &Path,
    proof: &Proof<'_>,
    flushed: &mut HashSet<PathBuf>,
    back: &mut Vec<PathBuf>,
    warnings: &mut Vec<String>,
) {
    let Ok(found) = at.fs_symlink_metadata() else {
        return;
    };
    if found.is_dir() {
        for e in crate::vfs::read_dir(at).into_iter().flatten().flatten() {
            sort_out(
                from,
                &e.path(),
                &rel.join(e.file_name()),
                proof,
                flushed,
                back,
                warnings,
            );
        }
        // Only when nothing stayed in it.
        let _ = crate::vfs::remove_dir(at);
        return;
    }
    // A link is never followed: what it led to was copied, the link itself holds no words.
    let gone = if found.file_type().is_symlink() {
        let (copies, sums): (Vec<PathBuf>, Vec<&[u8; 32]>) = proof
            .sums
            .iter()
            .filter(|(k, _)| k.starts_with(rel))
            .map(|(k, s)| (under(proof.copy, k), s))
            .unzip();
        let proven = || {
            let mut both = copies.iter().zip(&sums);
            Ok(both.all(|(copy, s)| sum(copy).is_ok_and(|now| now == **s)))
        };
        !copies.is_empty() && release(at, &copies, proof.top, flushed, proven).unwrap_or(false)
    } else {
        proof.sums.get(rel).is_some_and(|s| {
            release_copied(at, under(proof.copy, rel), s, proof.top, flushed).unwrap_or(false)
        })
    };
    if gone {
        return;
    }
    let to = if rel.as_os_str().is_empty() {
        from.to_path_buf()
    } else {
        from.join(rel)
    };
    match put_back(at, &to) {
        Ok(_) => back.push(rel.to_path_buf()),
        Err(e) => warnings.push(format!(
            "Moved to the other folder, but a changed file could not be put back and is in {}: {e}",
            at.display()
        )),
    }
}

/// Removes the folder `p` and those in it, as far as they hold no file.
fn remove_emptied(p: &Path) {
    for e in crate::vfs::read_dir(p).into_iter().flatten().flatten() {
        if e.file_type().is_ok_and(|t| t.is_dir()) {
            remove_emptied(&e.path());
        }
    }
    let _ = crate::vfs::remove_dir(p);
}

/// `at` to `to`, or to a numbered name beside it when another program has made a file there since.
/// Returns where it went.
fn put_back(at: &Path, to: &Path) -> std::io::Result<PathBuf> {
    if let Some(dir) = to.parent() {
        crate::vfs::create_dir_all(dir)?;
    }
    let stem = to.file_stem().unwrap_or_default().to_string_lossy();
    let ext = to
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    let mut dest = to.to_path_buf();
    let mut n = 1;
    loop {
        n += 1;
        match crate::vfs::rename_new(at, &dest) {
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && n < 100 => {
                dest = to.with_file_name(format!("{}{ext}", layout::numbered(&stem, n)));
            }
            r => return r.map(|()| dest),
        }
    }
}

/// `move_across` moved a folder but for what changed while it was going: that is still where it
/// was, and the rest is in the other folder.
#[derive(Debug)]
pub struct MovedExcept {
    id: String,
    went: Vec<String>,
    moved: Moved,
    said: String,
}

impl MovedExcept {
    /// The entry that was moved.
    ///
    /// ```
    /// fn moved(e: &anyhow::Error) -> Option<&str> {
    ///     e.downcast_ref::<delu_doc::store::MovedExcept>().map(|m| m.id())
    /// }
    /// ```
    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }

    /// The ids that went to the other folder.
    ///
    /// ```
    /// fn went(e: &anyhow::Error) -> Option<&[String]> {
    ///     e.downcast_ref::<delu_doc::store::MovedExcept>().map(|m| m.went())
    /// }
    /// ```
    #[must_use]
    pub fn went(&self) -> &[String] {
        &self.went
    }

    /// What the ids that went are named there.
    ///
    /// ```
    /// fn id_there(e: &anyhow::Error) -> Option<&str> {
    ///     let part = e.downcast_ref::<delu_doc::store::MovedExcept>()?;
    ///     Some(part.moved().new_id(part.id()))
    /// }
    /// ```
    #[must_use]
    pub fn moved(&self) -> &Moved {
        &self.moved
    }
}

impl std::fmt::Display for MovedExcept {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.said)
    }
}

impl std::error::Error for MovedExcept {}

/// What `follow_move` needs to know.
struct Follow<'a> {
    journal: &'a MoveJournal,
    /// What stayed at the old place, by its path from what moved.
    back: &'a [PathBuf],
    /// The pages to look at in this library, and in the other.
    staying: Vec<String>,
    toward: Vec<String>,
    /// Finishing at the next open.
    resumed: bool,
    /// The lines an earlier move changed that this one gives back, by id: in the other library,
    /// and in this one.
    ledgered: [HashMap<String, LineEdits>; 2],
}

/// What `follow_move` did.
struct Followed {
    /// This library's entries that went, as they were.
    gone: HashMap<String, Meta>,
    kept: HashSet<String>,
    /// The History files copied over, each with its original (`release_history`).
    versions: Vec<(PathBuf, PathBuf)>,
    /// What the links' following changed: each file's top folder, id and lines.
    rewrote: Vec<(PathBuf, String, LineEdits)>,
}

fn remove_tree(p: &Path) -> std::io::Result<()> {
    if p.fs_is_dir() {
        crate::vfs::remove_dir_all(p)
    } else {
        crate::vfs::remove_file(p)
    }
}

/// One note's `.delu` sidecars in a top-level folder: its annotation log, its pending
/// reads and its check-done mark, all named by the note's `delu-id`.
pub(super) fn sidecar_path(top: &Path, dir: &str, did: &str, ext: &str) -> PathBuf {
    top.join(".delu").join(dir).join(format!("{did}{ext}"))
}

/// One line of a top's `.delu/move-records.jsonl`: appended by a move before
/// its file steps, removed when the source log is cleared (or a move abort
/// takes its lines back out by `token`). Every record has a note id — a
/// note with neither a file id nor a reservation needs no record, so a new
/// note at an old path has nothing to do with the old note. Settle follows
/// these records (`resolve_move_chain`); writers never do. A move never
/// holds or deletes: the source log stays put and settle unions it into
/// the target (logs are append-only, events carry ids, so a union is
/// idempotent in any order).
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct MoveRecord {
    /// The move that wrote this record (its journal's token).
    pub token: String,
    /// The id its comment log has in the top this record lives in (the file's `delu-id`, a
    /// reservation, or a copy's own).
    pub did: String,
    /// The id the log takes in the target, when not `did`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub as_did: Option<String>,
    /// Its path in the top this record lives in.
    pub path: String,
    /// Its path in the target top.
    pub dst_path: String,
    /// The target top-level folder (absolute path as opened).
    pub target: PathBuf,
    /// When the move started, ms (strictly increasing along any chain).
    pub at: i64,
}

/// Serializes records-file appends against whole-file replacements (a
/// failed move's strip, a cleared log's record removal) within the process.
static RECORDS_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn records_lock() -> std::sync::MutexGuard<'static, ()> {
    RECORDS_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

fn records_path(top: &Path) -> PathBuf {
    top.join(".delu").join("move-records.jsonl")
}

/// Every log's recorded home in this top (id → the note's path in its
/// top), read once at open: only `Home` lines are parsed. This is the
/// identity that lives in `.delu` when a note file carries no
/// `delu-id:` line (the line is written only by the person's own
/// action in the note — Constitution, Article 7).
pub fn scan_log_homes(top: &Path) -> (HashMap<String, String>, HashMap<String, Vec<String>>) {
    let mut out = HashMap::new();
    let mut quotes: HashMap<String, Vec<String>> = HashMap::new();
    let Ok(entries) = crate::vfs::read_dir(top.join(".delu/annotations")) else {
        return (out, quotes);
    };
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let Some(did) = name.strip_suffix(".jsonl") else {
            continue;
        };
        if did.is_empty() || did.contains('/') || did.contains('\\') {
            continue;
        }
        #[cfg(test)]
        open_work::log_read();
        let Ok(text) = crate::vfs::read_to_string(e.path()) else {
            continue;
        };
        let mut homes: Vec<delu_annot::Event> = vec![];
        for line in text.lines() {
            if !line.contains("\"home\"") && !line.contains("\"created\"") {
                continue;
            }
            let Ok(ev) = serde_json::from_str::<delu_annot::Event>(line) else {
                continue;
            };
            match &ev {
                delu_annot::Event::Home { .. } => homes.push(ev),
                delu_annot::Event::Created { annotation, .. } => {
                    let exact = &annotation.anchor.exact;
                    let qs = quotes.entry(did.to_owned()).or_default();
                    if qs.len() < 3 && delu_annot::telling_quote(exact) {
                        qs.push(exact.clone());
                    }
                }
                _ => {}
            }
        }
        if let Some(home) = delu_annot::home_path(&homes) {
            out.insert(did.to_owned(), home.to_owned());
        }
    }
    (out, quotes)
}

/// The evidence index a top's bridge recorded at rest
/// (`.delu/identity.jsonl`), empty when absent or unreadable.
pub fn read_evidence_index(top: &Path) -> HashMap<String, delu_annot::EvidenceRecord> {
    crate::vfs::read_to_string(top.join(".delu/identity.jsonl"))
        .map(|t| delu_annot::parse_evidence_index(&t))
        .unwrap_or_default()
}

/// A top's move records, oldest first; unreadable lines are skipped.
pub fn read_move_records(top: &Path) -> Vec<MoveRecord> {
    let Ok(text) = crate::vfs::read_to_string(records_path(top)) else {
        return vec![];
    };
    text.lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}

fn append_move_records(top: &Path, records: &[MoveRecord]) -> Result<()> {
    let _lock = records_lock();
    crate::vfs::create_dir_all(top.join(".delu"))?;
    let mut text = crate::vfs::read_to_string(records_path(top)).unwrap_or_default();
    for r in records {
        text.push_str(&serde_json::to_string(r)?);
        text.push('\n');
    }
    write_atomic(&records_path(top), text.as_bytes())
}

/// Rewrites a top's records file without the lines matching `keep`'s
/// complement: every record NOT matching `drop` stays. Caller holds no lock.
fn rewrite_records_without(top: &Path, drop: impl Fn(&MoveRecord) -> bool) {
    let _lock = records_lock();
    let path = records_path(top);
    let Ok(text) = crate::vfs::read_to_string(&path) else {
        return;
    };
    let keep: Vec<&str> = text
        .lines()
        .filter(|l| serde_json::from_str::<MoveRecord>(l).map_or(true, |r| !drop(&r)))
        .collect();
    if keep.is_empty() {
        let _ = crate::vfs::remove_file(&path);
    } else {
        let _ = write_atomic(&path, (keep.join("\n") + "\n").as_bytes());
    }
}

/// Takes one failed move's records back out (in-process abort only; a crash
/// leaves them, and recovery simply keeps both copies).
fn strip_move_records(top: &Path, token: &str) {
    rewrite_records_without(top, |r| r.token == token);
}

/// Removes only the records a settle plan saw (by token): records of
/// moves that happened while its job ran stay, with the chain they
/// carry. A cleared log's records go with it: a late event after that
/// is an orphan's, under the strict adoption rule.
fn remove_records_for_tokens(top: &Path, did: &str, tokens: &[String]) {
    rewrite_records_without(top, |r| r.did == did && tokens.contains(&r.token));
}

/// Where a note's log lives now and under which id, following `did`'s move records from
/// `start`. Only a record newer than the hop that brought us here is
/// followed (an undo's record is newer than the move it undoes, so
/// A -> B -> A resolves to A from either end); loops and missing tops
/// stop the walk where it is.
pub fn resolve_move_chain(start: &Path, did: &str) -> (PathBuf, String) {
    let mut cache: HashMap<PathBuf, Vec<MoveRecord>> = HashMap::new();
    resolve_with_cache(start, did, &mut cache)
}

/// `resolve_move_chain` over a records cache (one read per top): planning
/// hundreds of jobs resolves every id against a single parse per top.
fn resolve_with_cache(
    start: &Path,
    did: &str,
    cache: &mut HashMap<PathBuf, Vec<MoveRecord>>,
) -> (PathBuf, String) {
    let (mut cur, mut id) = (start.to_path_buf(), did.to_string());
    let mut visited: HashSet<(PathBuf, String)> = HashSet::new();
    let mut last_at: i64 = i64::MIN;
    let mut last_token: String = String::new();
    for _ in 0..32 {
        if !visited.insert((cur.clone(), id.clone())) {
            break;
        }
        let records = cache
            .entry(cur.clone())
            .or_insert_with(|| read_move_records(&cur));
        let rec = records.iter().rev().find(|r| {
            r.did == id
                && (r.at > last_at
                    || (r.at == last_at
                        && r.token != last_token
                        && !visited.iter().any(|(top, _)| *top == r.target)))
        });
        let Some(rec) = rec else { break };
        last_at = rec.at;
        last_token = rec.token.clone();
        cur = rec.target.clone();
        if let Some(as_did) = &rec.as_did {
            id.clone_from(as_did);
        }
    }
    (cur, id)
}

/// Every `"event_id":"..."` in a log's raw text (lines a build cannot parse
/// still count: a union must never lose one).
fn raw_event_ids(text: &str) -> HashSet<String> {
    let mut out = HashSet::new();
    let mut rest = text;
    while let Some(i) = rest.find("\"event_id\":\"") {
        rest = &rest[i + 12..];
        if let Some(j) = rest.find('"') {
            out.insert(rest[..j].to_string());
        }
    }
    out
}

/// The durable record of a move in flight, in the source top's `.delu/`: written before the first
/// step that changes anything, removed when the links have followed. A top opened with one present
/// finishes the move or takes it back (`Store::recover_move_journal`) without ever deleting a
/// person's words. A move between two top folders and a rename inside one write the same record.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct MoveJournal {
    token: String,
    /// The target top-level folder (absolute path as opened).
    target: PathBuf,
    /// `begin`, or `left` once the originals are let go (another disk).
    step: String,
    /// Source and target were on one device when the move started.
    same_disk: bool,
    /// What was moved, in order: id, path before and path after, from each top. More than one only
    /// for a rename that moves twice (a folder's own page).
    #[serde(default)]
    moves: Vec<(String, String, String)>,
    /// Every entry that goes.
    files: Vec<JournalFile>,
    /// The sum of each file copied to another disk, by its path from what was moved.
    #[serde(default)]
    sums: Vec<(PathBuf, [u8; 32])>,
    /// The sum of each moved page that may have links to rewrite, as it arrives: a moved page is
    /// only followed while it still has it, for following it twice would not be safe.
    #[serde(default)]
    pages: HashMap<String, [u8; 32]>,
    /// What changed while it was moving and went back (`left`).
    #[serde(default)]
    back: Vec<PathBuf>,
    /// The History files of what moves, by id and name, as the move began: only these go along.
    /// `None` in beta 5's record.
    #[serde(default)]
    history: Option<Vec<(String, String)>>,
    /// What tells each of `moves` from any other file or folder at its place.
    #[serde(default)]
    marks: Vec<Mark>,
    /// The sum of each page that stays and may link to what moves, and of each such page of the
    /// other folder: where another file has taken an old place, only these are followed.
    #[serde(default)]
    stays: HashMap<String, [u8; 32]>,
    #[serde(default)]
    towards: HashMap<String, [u8; 32]>,
    /// The person has been told that where the note went cannot be told.
    #[serde(default)]
    told: bool,
    /// To another disk: each original's own number, by its path from what moves, noted before the
    /// originals are let go.
    #[serde(default)]
    originals: Vec<(PathBuf, (u64, u64, u64))>,
}

impl JournalFile {
    /// The id the target names it by.
    fn target_id(&self) -> &str {
        self.new_id.as_deref().unwrap_or(&self.id)
    }
}

impl MoveJournal {
    /// The id the target names the entry `id` by.
    fn target_of<'a>(&'a self, id: &'a str) -> &'a str {
        self.files
            .iter()
            .find(|f| f.id == id)
            .map_or(id, JournalFile::target_id)
    }

    /// The id the source named the entry `id` of the target by.
    fn source_of<'a>(&'a self, id: &'a str) -> &'a str {
        self.files
            .iter()
            .find(|f| f.target_id() == id)
            .map_or(id, |f| f.id.as_str())
    }

    /// What move 0 brought is at `at` now: the mark is of that file from here on, for a copy or a
    /// page rewritten has another number and sum.
    fn note_arrived(&mut self, at: &Path) {
        if let Some(mark) = self.marks.first_mut() {
            *mark = Mark::of(at);
        }
    }

    /// Whether what stands at `from` is what move 0 was to take: on one disk by `stands`, and
    /// where it went to another, by the sum it was copied with.
    fn left_there(&self, from: &Path) -> bool {
        if self.same_disk {
            return self.stands(from);
        }
        let copied = self.marks.first().and_then(|m| m.sum);
        from.fs_symlink_metadata().is_ok()
            && copied.is_none_or(|s| sum(from).is_ok_and(|now| now == s))
    }

    /// Whether what move `i` brings is at `path`. (Beta 5's record has no marks: what is there.)
    fn arrived(&self, i: usize, path: &Path) -> bool {
        path.fs_symlink_metadata().is_ok() && self.marks.get(i).is_none_or(|m| m.is(path))
    }

    /// Whether what move 0 was to take still stands at `from`: by its number, and only where it
    /// has none by its bytes. What stands there is the note, whatever is elsewhere.
    fn stands(&self, from: &Path) -> bool {
        from.fs_symlink_metadata().is_ok()
            && self.marks.first().is_none_or(|m| match m.number {
                Some(n) => crate::vfs::file_identity(from) == Some(n),
                None => m.is(from),
            })
    }

    /// The one move of a record between two folders turned out to end at `at`: the note has been
    /// renamed there since.
    fn ends_at(&mut self, at: &str) {
        let Some((_, _, end)) = self.moves.first_mut() else {
            return;
        };
        let was = std::mem::replace(end, at.to_string());
        let inside = format!("{was}/");
        for file in &mut self.files {
            if file.dst_rel == was {
                file.dst_rel = at.to_string();
            } else if let Some(rest) = file.dst_rel.strip_prefix(&inside) {
                file.dst_rel = format!("{at}/{rest}");
            }
            if let Some(m) = &mut file.meta {
                m.rel.clone_from(&file.dst_rel);
            }
        }
    }
}

/// What tells a moved file or folder from any other at its place. A path never does.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
struct Mark {
    /// The file's own number (`vfs::file_identity`), only with its creation time: a number alone
    /// is given out again.
    number: Option<(u64, u64, u64)>,
    /// A file's SHA-256 (a folder has none).
    sum: Option<[u8; 32]>,
}

impl Mark {
    fn of(path: &Path) -> Self {
        Self {
            number: crate::vfs::file_identity(path).filter(|n| n.2 != 0),
            sum: path.fs_is_file().then(|| sum(path).ok()).flatten(),
        }
    }

    /// Whether the file or folder at `path` has that number or that sum. With neither to tell by
    /// (a folder on the web), whatever is there.
    fn is(&self, path: &Path) -> bool {
        if self.number.is_none() && self.sum.is_none() {
            return true;
        }
        self.number
            .is_some_and(|n| crate::vfs::file_identity(path) == Some(n))
            || self
                .sum
                .is_some_and(|s| sum(path).is_ok_and(|now| now == s))
    }
}

/// Where under `top` the one file or folder with the number `n` is: `None` for none, or two.
fn numbered(top: &Path, n: (u64, u64, u64)) -> Option<String> {
    fn walk(dir: &Path, n: (u64, u64, u64), found: &mut Vec<PathBuf>) {
        for e in crate::vfs::read_dir(dir).into_iter().flatten().flatten() {
            if e.file_name() == INTERNAL {
                continue;
            }
            let p = e.path();
            if crate::vfs::file_identity(&p) == Some(n) {
                found.push(p.clone());
            }
            if e.file_type().is_ok_and(|t| t.is_dir()) {
                walk(&p, n, found);
            }
        }
    }
    let mut found = vec![];
    walk(top, n, &mut found);
    let [one] = found.as_slice() else {
        return None;
    };
    Some(one.strip_prefix(top).ok()?.to_str()?.replace('\\', "/"))
}

/// Whether the page `id` of `store` still reads as the record has it.
fn reads_as(store: &Store, sums: &HashMap<String, [u8; 32]>, id: &str) -> bool {
    sums.get(id)
        .is_some_and(|s| sum(&store.path(id)).is_ok_and(|now| now == *s))
}

/// The sum of each of the pages `ids` of `store`.
fn sums_of(store: &Store, ids: &[String]) -> HashMap<String, [u8; 32]> {
    ids.iter()
        .filter_map(|k| Some((k.clone(), sum(&store.path(k)).ok()?)))
        .collect()
}

/// Another file took the place of the entry `m`, which holds what the moved note had: what still
/// equals the record goes, what was set since stays.
fn unsay(m: &mut Meta, moved: &Meta) {
    let blank = Meta::default();
    if m.pinned == moved.pinned && m.pin_order == moved.pin_order {
        (m.pinned, m.pin_order, m.pinned_at) = (false, None, 0);
    }
    if m.opened == moved.opened {
        m.opened = 0;
    }
    if m.width == moved.width {
        m.width = blank.width;
    }
    if m.catalogue_closed == moved.catalogue_closed {
        m.catalogue_closed = blank.catalogue_closed;
    }
    if m.reading == moved.reading {
        m.reading = false;
    }
    if m.info == moved.info {
        m.info = blank.info;
    }
    if m.table_widths == moved.table_widths {
        m.table_widths.clear();
    }
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct JournalFile {
    id: String,
    /// The id the target names it by, when not `id`: a namesake there has that one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    new_id: Option<String>,
    src_rel: String,
    dst_rel: String,
    /// The entry as the target's index names it (its `rel` is already the target's). None for a
    /// rename, which stays in one index.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    meta: Option<Meta>,
    /// The id the target's copy takes if this one has to stay behind.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    stays_as: String,
}

/// The journal of a rename inside one folder, kept with its links still to follow.
#[derive(Debug)]
pub(super) struct Log {
    journal: MoveJournal,
    /// Held from before the journal is written until it goes: whoever else opens the folder
    /// meanwhile leaves it to us.
    lock: Option<crate::vfs::File>,
}

/// (length, mtime) of a file, empty stamp when unreadable: the stamp a
/// settled source log is remembered by.
fn file_stamp(p: &Path) -> (u64, String) {
    match crate::vfs::metadata(p) {
        Ok(m) => (
            m.len(),
            m.modified().map(|t| format!("{t:?}")).unwrap_or_default(),
        ),
        Err(_) => (0, String::new()),
    }
}

/// Every move and rename keeps its record in a file of its own, named by its token, so one that
/// waits is never written over.
fn journal_path(top: &Path, token: &str) -> PathBuf {
    top.join(".delu")
        .join("moves")
        .join(format!("{token}.json"))
}

fn rename_journal_path(top: &Path, token: &str) -> PathBuf {
    top.join(".delu")
        .join("renames")
        .join(format!("{token}.json"))
}

/// The records in `.delu/<kind>`.
fn journals(top: &Path, kind: &str) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = crate::vfs::read_dir(top.join(".delu").join(kind))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .collect();
    found.sort();
    found
}

fn write_journal(path: &Path, j: &MoveJournal) -> Result<()> {
    if let Some(dir) = path.parent() {
        crate::vfs::create_dir_all(dir)?;
    }
    write_atomic(path, &serde_json::to_vec(j)?)
}

/// The record again, now that the files are where they go: from here on what is at an old place
/// is another's. Ordered before what follows, not waited for.
fn write_left(path: &Path, j: &mut MoveJournal) -> Result<()> {
    j.step = "left".to_string();
    crate::store::step("left");
    crate::store::write_atomic_with(
        path,
        &serde_json::to_vec(j)?,
        true,
        crate::store::Flush::Ordered,
        None,
    )
}

/// The page a move brought, at `page`, has been rewritten: another file now. The move's record at
/// `path` learns it at once, or a stop from here on would leave it unsure.
pub(super) fn note_rewritten(path: &Path, page: &Path) {
    let read = crate::vfs::read(path).ok();
    if let Some(mut j) = read.and_then(|b| serde_json::from_slice::<MoveJournal>(&b).ok()) {
        j.note_arrived(page);
        let _ = write_journal(path, &j);
    }
}

fn remove_journal(path: &Path) {
    let _ = crate::vfs::remove_file(path);
}

fn line_event_id(line: &str) -> Option<String> {
    let i = line.find("\"event_id\":\"")?;
    let rest = &line[i + 12..];
    let j = rest.find('"')?;
    Some(rest[..j].to_string())
}

/// Settles `src_text` into the log at `dst`: reads first and appends only
/// the lines the target lacks (by event id) — a log that already has
/// everything is not rewritten. Verifies afterwards that every source
/// event id is in the target. Returns whether anything was appended.
fn settle_union(dst: &Path, src_text: &str) -> Result<bool> {
    let dst_text = crate::vfs::read_to_string(dst).unwrap_or_default();
    let have = raw_event_ids(&dst_text);
    let mut missing = String::new();
    for line in src_text.lines() {
        if line.trim().is_empty() {
            continue;
        }
        let already = match line_event_id(line) {
            Some(id) => have.contains(&id),
            None => dst_text.contains(line),
        };
        if !already {
            missing.push_str(line);
            missing.push('\n');
        }
    }
    if missing.is_empty() {
        return Ok(false);
    }
    if !dst_text.is_empty() && !dst_text.ends_with('\n') {
        missing.insert(0, '\n');
    }
    if let Some(dir) = dst.parent() {
        crate::vfs::create_dir_all(dir)?;
    }
    {
        use std::io::Write as _;
        let mut f = crate::vfs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(dst)?;
        f.write_all(missing.as_bytes())?;
    }
    let landed = crate::vfs::read_to_string(dst)?;
    anyhow::ensure!(
        raw_event_ids(src_text).is_subset(&raw_event_ids(&landed)),
        "the settled comments did not verify"
    );
    Ok(true)
}

/// Copy one small sidecar file when the target has none; `true` when copied.
fn copy_sidecar(
    src_top: &Path,
    dst_top: &Path,
    dir: &str,
    (did, as_did): (&str, &str),
    ext: &str,
) -> Result<bool> {
    let from = sidecar_path(src_top, dir, did, ext);
    if !from.fs_exists() {
        return Ok(false);
    }
    let to = sidecar_path(dst_top, dir, as_did, ext);
    if to.fs_exists() {
        return Ok(false);
    }
    let bytes = crate::vfs::read(&from)?;
    if let Some(parent) = to.parent() {
        crate::vfs::create_dir_all(parent)?;
    }
    write_atomic(&to, &bytes)?;
    Ok(true)
}

/// Half-typed replies go where their note goes. Unlike a log they are not a
/// union: the source has the latest word, so a copy left behind by an earlier
/// move never brings a sent reply back.
fn move_drafts(src_top: &Path, dst_top: &Path, ids: (&str, &str)) -> Result<()> {
    let to = sidecar_path(dst_top, "drafts", ids.1, ".json");
    if to.fs_exists() {
        crate::vfs::remove_file(&to)?;
    }
    copy_sidecar(src_top, dst_top, "drafts", ids, ".json")?;
    Ok(())
}

impl Store {
    fn moving_dir(&self) -> PathBuf {
        self.internal().join("moving")
    }

    /// What an earlier move left in `.delu/library/moving/` (see the top of this file): never needed again.
    fn clear_moving(&self) {
        let Ok(list) = crate::vfs::read_dir(self.moving_dir()) else {
            return;
        };
        for e in list.flatten() {
            let _ = remove_tree(&e.path());
        }
    }

    /// `from`, a file in another library (`src`), as a picture of this one: in its
    /// `.assets/` under the same name, another when that one holds something else.
    pub(super) fn copy_asset(
        &self,
        from: &Path,
        made: &mut HashMap<PathBuf, PathBuf>,
    ) -> Option<PathBuf> {
        if let Some(p) = made.get(from) {
            return Some(p.clone());
        }
        let bytes = crate::vfs::read(from).ok()?;
        let dir = Self::assets_in(&self.top_dir);
        crate::vfs::create_dir_all(&dir).ok()?;
        let name = from.file_name()?.to_string_lossy().into_owned();
        let mut to = dir.join(&name);
        if to.fs_exists() && crate::vfs::read(&to).ok().as_deref() != Some(bytes.as_slice()) {
            let ext = Path::new(&name)
                .extension()
                .map(|e| format!(".{}", e.to_string_lossy()))
                .unwrap_or_default();
            to = dir.join(format!("{}{ext}", uuid::Uuid::new_v4()));
        }
        if !to.fs_exists() {
            write_atomic(&to, &bytes).ok()?;
        }
        made.insert(from.to_path_buf(), to.clone());
        Some(to)
    }

    /// Move `id` (a page, or a folder with all it holds) out of this library into folder
    /// `parent` of `to` (`None`: its top), placed as `place` says. Its name there follows
    /// the rules of a move inside one library (numbered when taken).
    pub fn move_across(
        &mut self,
        to: &mut Store,
        id: &str,
        parent: Option<&str>,
        place: Place,
    ) -> Result<Moved> {
        self.move_across_as(to, id, parent, place, &Wanted::default())
    }

    /// [`Store::move_across`], giving what moves the ids and name `wanted` where they are free
    /// (撤销 and 重做 of a move that had to change them).
    ///
    /// ```
    /// # use delu_doc::store::{Place, Store};
    /// # fn back(there: &mut Store, here: &mut Store, id: &str) -> anyhow::Result<()> {
    /// let moved = here.move_across(there, id, None, Place::Before(None))?;
    /// there.move_across_as(here, moved.id(), None, Place::Before(None), &moved.undo())?;
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// # Errors
    ///
    /// As [`Store::move_across`].
    pub fn move_across_as(
        &mut self,
        to: &mut Store,
        id: &str,
        parent: Option<&str>,
        place: Place,
        wanted: &Wanted,
    ) -> Result<Moved> {
        anyhow::ensure!(
            self.top_dir != to.top_dir,
            crate::model::tr("已在这个文件夹里", "Already in this folder")
        );
        // Two libraries locked in one order on every computer and window, so two moves the other way never wait on each other.
        let _locks = self.begin_write_both(to)?;
        anyhow::ensure!(
            !self.flat && !to.flat,
            crate::model::tr(
                "旧格式的文档库没有真实文件夹",
                "Move the library to real folders first"
            )
        );
        anyhow::ensure!(
            self.index_has(id),
            crate::model::tr(
                "文档或文件夹不存在",
                "This page or folder is no longer here"
            )
        );
        let m = self.index[id].clone();
        anyhow::ensure!(
            !m.local(),
            crate::model::tr(
                "单独打开的文件只能复制进文件夹",
                "A file opened on its own is copied into a folder, not moved"
            )
        );
        to.validate_folder(None, parent)?;
        if let Place::Before(Some(anchor)) = &place {
            anyhow::ensure!(
                to.index
                    .get(anchor)
                    .is_some_and(|m| m.parent.as_deref() == parent)
                    && to.index_has(anchor),
                crate::model::tr("目标位置已改变，请重试", "The folder changed. Try again.")
            );
        }
        // Nested top-level folders (one inside the other) share their files: where it would go
        // can be where it already is (the outer one's view of the inner one), or inside itself.
        let (here, there) = (
            crate::top_folders::plain(
                self.abs(parent_rel(&m.rel))
                    .fs_canonicalize()
                    .unwrap_or_default(),
            ),
            crate::top_folders::plain(
                to.abs(
                    &parent
                        .and_then(|p| to.index.get(p))
                        .map(|p| p.rel.clone())
                        .unwrap_or_default(),
                )
                .fs_canonicalize()
                .unwrap_or_default(),
            ),
        );
        anyhow::ensure!(
            here != there || here.as_os_str().is_empty(),
            crate::model::tr("已在这个文件夹里", "Already in this folder")
        );
        anyhow::ensure!(
            m.folder.is_none() || !there.starts_with(here.join(base_name(&m.rel))),
            crate::model::tr(
                "不能移动到自身或后代文件夹中",
                "A folder can't move into itself or a folder inside it"
            )
        );
        self.clear_moving();
        to.clear_moving();
        // What goes: `id`, and for a folder all that is in it (its files of kinds this build does not know too).
        let prefix = format!("{}/", m.rel);
        let ids: Vec<String> = self
            .index
            .iter()
            .filter(|(k, c)| {
                *k == id || (m.folder.is_some() && !c.local() && c.rel.starts_with(&prefix))
            })
            .map(|(k, _)| k.clone())
            .collect();
        let mut named = m.clone();
        if let Some(name) = &wanted.name {
            named.rel = name.clone();
        }
        let rel = to.rel_for(&named, parent);
        let new_rel: HashMap<String, String> = ids
            .iter()
            .map(|k| {
                let old = &self.index[k].rel;
                (
                    k.clone(),
                    if k == id {
                        rel.clone()
                    } else {
                        format!("{rel}/{}", &old[prefix.len()..])
                    },
                )
            })
            .collect();
        // Its own id, unless the target has it: a namesake there keeps its own.
        let renamed = self.ids_beside(to, &ids, &new_rel, wanted);
        let to_id = |k: &str| renamed.get(k).cloned().unwrap_or_else(|| k.to_string());
        let root = to_id(id);
        // 撤销 back to the very place: the lines the move rewrote come back as they were, each
        // file found by the folder and id it has once this move is made.
        let (mut there, mut here_back) = (HashMap::new(), HashMap::new());
        if wanted.back_to.as_ref() == Some(&rel) {
            for (top, k, e) in &wanted.rewrote {
                if *top == to.top_dir {
                    there.insert(k.clone(), e.clone());
                } else if *top == self.top_dir && ids.contains(k) {
                    there.insert(to_id(k), e.clone());
                } else if *top == self.top_dir {
                    here_back.insert(k.clone(), e.clone());
                }
            }
        }
        let foreign: Vec<(String, Attached)> = self
            .foreign
            .iter()
            .filter(|(k, _)| m.folder.is_some() && k.starts_with(&prefix))
            .map(|(k, a)| (format!("{rel}/{}", &k[prefix.len()..]), a.clone()))
            .collect();
        // From the source's top: where what moved went, in the target (also a file in a moved folder that no entry names).
        let moved = |p: &str| {
            if p == m.rel {
                Some(rel.clone())
            } else if m.folder.is_some() {
                p.strip_prefix(&prefix).map(|r| format!("{rel}/{r}"))
            } else {
                None
            }
        };
        let (src_top, dst_top) = (self.top_dir.clone(), to.top_dir.clone());

        // The annotation sidecars travel with their notes: each moving page's log (merged
        // into any log the target top already holds for that id), its pending reads and
        // its check-done mark are in the target, flushed and verified, before any file
        // moves. A target note that already carries the id keeps its own log untouched:
        // the moving one's goes under a new id (`comment_copies`). A carry that cannot be
        // written stops the move with both libraries as they were.
        // The move journal goes down before the first step that changes anything
        // (the carry merges into the target's logs): a crash from here on is
        // finished or rolled back from it at the next open of this top.
        let token = uuid::Uuid::new_v4().to_string();
        let pages: Vec<(&str, &str)> = ids
            .iter()
            .filter(|k| self.index[*k].folder.is_none())
            .map(|k| (k.as_str(), new_rel[k].as_str()))
            .collect();
        let carries = self.comment_carries(to, &pages);
        // One per log: two copies with no home of their own share one, and one copy of it.
        let mut logs: Vec<&Carry> = vec![];
        for c in ids.iter().filter_map(|k| carries.get(k)) {
            if !logs.iter().any(|l| l.from == c.from) {
                logs.push(c);
            }
        }
        let mut plans: Vec<(&Carry, String)> = vec![];
        for c in logs {
            let src_log = sidecar_path(&src_top, "annotations", &c.from, ".jsonl");
            if src_log.fs_exists() {
                plans.push((c, crate::vfs::read_to_string(&src_log)?));
            } else if c.to != c.from {
                // Nothing to copy yet: what a late check writes must still find the note.
                plans.push((c, String::new()));
            }
        }
        let early_same_disk = match (
            crate::vfs::metadata(self.abs(&m.rel)),
            crate::vfs::metadata(&dst_top),
        ) {
            #[cfg(unix)]
            (Ok(a), Ok(b)) => {
                use std::os::unix::fs::MetadataExt;
                a.dev() == b.dev()
            }
            _ => true,
        } && {
            // Tests force the other-disk path on one device.
            #[cfg(test)]
            {
                !OTHER_DISK.with(|o| o.get())
            }
            #[cfg(not(test))]
            {
                true
            }
        };
        // The pages that stay and mention or link to what moves, and those of the other folder that
        // link into it: from the links as listed, their files read once everything is where it goes.
        // (also by name: a `[[…]]` that may lead to a page that moves)
        let named = relink::Rewrite {
            stems: new_rel
                .keys()
                .filter_map(|k| self.index.get(k))
                .filter(|c| c.folder.is_none())
                .map(|c| stem_of(base_name(&c.rel)).to_lowercase())
                .collect(),
            ..Default::default()
        };
        let staying: Vec<String> = self
            .index
            .iter()
            .filter(|(k, c)| {
                !new_rel.contains_key(*k) && c.folder.is_none() && !c.local() && c.kind.is_doc()
            })
            .filter(|(k, c)| {
                let dir = parent_rel(&c.rel);
                self.parsed_as_on_disk(k).is_none_or(|p| {
                    p.links.iter().any(|l| new_rel.contains_key(&l.target))
                        || p.files
                            .iter()
                            .filter_map(|h| h.strip_prefix("delu-wiki:"))
                            .any(|raw| named.hit(crate::markdown::wiki_parts(raw).0, false))
                        || p.files
                            .iter()
                            .any(|h| layout::link_path(dir, h).is_some_and(|t| moved(&t).is_some()))
                })
            })
            .map(|(k, _)| k.clone())
            .collect();
        let going = self.abs(&m.rel);
        // A mention there of an id it has nothing under is of what now comes (撤销 of such a move).
        let theirs: HashSet<&str> = renamed
            .keys()
            .map(String::as_str)
            .filter(|old| !to.index.contains_key(*old))
            .collect();
        let toward: Vec<String> = to
            .index
            .iter()
            .filter(|(_, c)| c.folder.is_none() && !c.local() && c.kind.is_doc())
            .filter(|(k, c)| {
                let dir = to.abs(parent_rel(&c.rel));
                to.parsed_as_on_disk(k).is_none_or(|p| {
                    p.links.iter().any(|l| theirs.contains(l.target.as_str()))
                        || p.files.iter().any(|h| {
                            layout::link_target(&dir, h).is_some_and(|t| t.starts_with(&going))
                        })
                })
            })
            .map(|(k, _)| k.clone())
            .collect();

        // A file with lines to give back is looked at, whatever its links say now.
        let mut staying = staying;
        let mut toward = toward;
        for k in here_back.keys() {
            if self.index.contains_key(k) && !staying.contains(k) {
                staying.push(k.clone());
            }
        }
        for k in there.keys() {
            if to.index.contains_key(k) && !toward.contains(k) {
                toward.push(k.clone());
            }
        }

        let mut journal = MoveJournal {
            token: token.clone(),
            target: dst_top.clone(),
            step: "begin".to_string(),
            same_disk: early_same_disk,
            moves: vec![(id.to_string(), m.rel.clone(), rel.clone())],
            files: ids
                .iter()
                .map(|k| {
                    let mut meta = self.index[k].clone();
                    meta.rel = new_rel[k].clone();
                    JournalFile {
                        id: k.clone(),
                        new_id: renamed.get(k).cloned(),
                        src_rel: self.index[k].rel.clone(),
                        dst_rel: new_rel[k].clone(),
                        meta: Some(meta),
                        stays_as: uuid::Uuid::new_v4().to_string(),
                    }
                })
                .collect(),
            sums: vec![],
            pages: HashMap::new(),
            back: vec![],
            history: Some(history_files(
                &self.history_base(),
                ids.iter().map(String::as_str),
            )),
            marks: vec![],
            stays: sums_of(self, &staying),
            towards: sums_of(to, &toward),
            told: false,
            originals: vec![],
        };
        if early_same_disk {
            journal.marks = vec![Mark::of(&self.abs(&m.rel))];
        }
        // The pages that move and may have links, each with where it is in what moves: a stop
        // after they arrive follows only those that still read as they arrived.
        let linked: Vec<(String, PathBuf)> = ids
            .iter()
            .filter(|k| {
                let c = &self.index[*k];
                c.folder.is_none()
                    && c.kind.is_doc()
                    && self
                        .parsed_as_on_disk(k)
                        .is_none_or(|p| !p.links.is_empty() || !p.files.is_empty())
            })
            .map(|k| {
                let at = self.index[k].rel.strip_prefix(&prefix).unwrap_or("");
                (k.clone(), PathBuf::from(at))
            })
            .collect();
        if early_same_disk {
            journal.pages = linked
                .iter()
                .filter_map(|(k, _)| Some((k.clone(), sum(&self.path(k)).ok()?)))
                .collect();
        }
        let journal_at = journal_path(&src_top, &token);
        crate::store::step("journal");
        write_journal(&journal_at, &journal)?;
        // The carry is a union: idempotent, harmless if a later step fails
        // (the source log stays put either way; nothing is rolled back).
        let carry = || -> Result<()> {
            for (c, old) in &plans {
                let mut text = carried_log(old, c.to != c.from).into_owned();
                if c.name_home {
                    text = with_home(text, &c.home);
                }
                let log = sidecar_path(&dst_top, "annotations", &c.to, ".jsonl");
                settle_union(&log, &text)?;
                if sidecar_path(&src_top, "annotations", &c.from, ".jsonl").fs_exists() {
                    let ids = (c.from.as_str(), c.to.as_str());
                    copy_sidecar(&src_top, &dst_top, "pending", ids, ".txt")?;
                    copy_sidecar(&src_top, &dst_top, "repairs/front-quotes", ids, "")?;
                    move_drafts(&src_top, &dst_top, ids)?;
                }
            }
            Ok(())
        };
        crate::store::step("comments");
        if let Err(e) = carry() {
            remove_journal(&journal_at);
            return Err(e).context(crate::model::tr(
                "注释无法随笔记一起移动",
                "The note's comments could not move with it",
            ));
        }
        // The move records go down before the first file step: from here on
        // every writer follows them to the target, whatever happens next.
        // Stamped strictly past every record either endpoint top already
        // holds, so a chain A -> B -> C (or an undo B -> A) always resolves
        // the same way from any end, even within one clock tick.
        let mut rec_at = crate::time::now_ms() as i64;
        for top in [&src_top, &dst_top] {
            if let Some(m) = read_move_records(top).iter().map(|r| r.at).max() {
                rec_at = rec_at.max(m + 1);
            }
        }
        // Every record has an id (file or reservation); a note with
        // neither needs no record.
        let mut records: Vec<MoveRecord> = vec![];
        let mut transfers: Vec<(String, String)> = vec![];
        for f in &journal.files {
            if self.index[&f.id].folder.is_some() {
                continue;
            }
            let Some(line) = self.delu_id_of(&f.id) else {
                continue;
            };
            // A copy whose line names another note's log takes none, so nothing follows it.
            let Some(c) = carries.get(&f.id) else {
                transfers.push((f.id.clone(), line));
                continue;
            };
            transfers.push((f.id.clone(), c.to.clone()));
            records.push(MoveRecord {
                token: token.clone(),
                did: c.from.clone(),
                as_did: (c.to != c.from).then(|| c.to.clone()),
                path: f.src_rel.clone(),
                dst_path: f.dst_rel.clone(),
                target: dst_top.clone(),
                at: rec_at,
            });
        }
        crate::store::step("records");
        if !records.is_empty()
            && let Err(e) = append_move_records(&src_top, &records)
        {
            remove_journal(&journal_at);
            return Err(e);
        }

        // The target's index names them from here on (in memory; on disk below).
        let previous = to.index.clone();
        let t = now();
        for k in &ids {
            let mut c = self.index[k].clone();
            c.rel = new_rel[k].clone();
            c.modified = c.modified.max(t);
            to.index.insert(to_id(k), c);
        }
        for (k, a) in &foreign {
            to.foreign.insert(k.clone(), a.clone());
        }
        derive_tree(&mut to.index);
        // Among its new siblings, in the sidebar's order (as `move_in_tree` numbers them).
        let numbers = |s: &Store| -> HashMap<String, (u64, Option<u64>)> {
            s.index
                .iter()
                .filter(|(k, c)| c.parent.as_deref() == parent && **k != root)
                .map(|(k, c)| (k.clone(), (c.order, c.top_order)))
                .collect()
        };
        let was_numbered = numbers(to);
        match &place {
            Place::At(order, top_order) => {
                if let Some(c) = to.index.get_mut(&root) {
                    (c.order, c.top_order) = (*order, *top_order);
                }
                to.make_room(&[&root]);
            }
            Place::Before(before) => {
                let mut siblings: Vec<String> = to
                    .index
                    .iter()
                    .filter(|(k, c)| c.parent.as_deref() == parent && **k != root)
                    .map(|(k, _)| k.clone())
                    .collect();
                siblings.sort_by(|a, b| (to.index[a].place(), a).cmp(&(to.index[b].place(), b)));
                let pos = before
                    .as_ref()
                    .and_then(|b| siblings.iter().position(|x| x == b))
                    .unwrap_or(siblings.len());
                siblings.insert(pos, root.clone());
                for (i, k) in siblings.iter().enumerate() {
                    let Some(c) = to.index.get_mut(k) else {
                        continue;
                    };
                    if parent.is_none() {
                        c.top_order = Some(i as u64 + 1);
                    } else {
                        c.order = i as u64 + 1;
                        c.top_order = None;
                    }
                }
            }
        }
        let undo = |to: &mut Store| {
            to.say_nothing_of(ids.iter().map(|k| renamed.get(k).unwrap_or(k).as_str()));
            to.index = previous.clone();
            for (k, _) in &foreign {
                to.foreign.remove(k);
            }
        };

        // A copy first when the target is on another disk: in its `.delu/library/moving/`, listed nowhere.
        let (from, dest) = (self.abs(&m.rel), to.abs(&rel));
        let staged = to.moving_dir().join(&token).join(base_name(&rel));
        let mut same_disk = early_same_disk;
        let mut sums = Sums::new();
        let taken = || {
            crate::localized_format!(
                "已存在同名文件：{}",
                "A file with this name is already there: {}",
                rel
            )
        };
        let stage = |sums: &mut Sums, staged: &Path| -> Result<()> {
            if let Some(dir) = staged.parent() {
                crate::vfs::create_dir_all(dir)?;
            }
            copy_tree(&from, staged, Path::new(""), sums)
        };
        // What was copied, written down before it arrives.
        let note_copy = |journal: &mut MoveJournal, sums: &Sums| {
            journal.same_disk = false;
            journal.marks = vec![Mark {
                sum: sums.get(Path::new("")).copied(),
                ..Mark::of(&staged)
            }];
            journal.sums = sums
                .iter()
                .filter(|(at, _)| at.to_str().is_some())
                .map(|(at, s)| (at.clone(), *s))
                .collect();
            journal.pages = linked
                .iter()
                .filter_map(|(k, at)| Some((k.clone(), *sums.get(at)?)))
                .collect();
            write_journal(&journal_at, journal)
        };
        let r = (|| -> Result<()> {
            if let Some(p) = dest.parent() {
                crate::vfs::create_dir_all(p)?;
            }
            anyhow::ensure!(dest.fs_symlink_metadata().is_err(), taken());
            if !same_disk {
                crate::store::step("copy");
                stage(&mut sums, &staged)?;
                note_copy(&mut journal, &sums)?;
            }
            crate::store::step("index");
            to.save_index()
        })();
        if let Err(e) = r {
            undo(to);
            strip_move_records(&src_top, &token);
            remove_journal(&journal_at);
            let _ = remove_tree(&to.moving_dir().join(&token));
            return Err(e);
        }
        // The files arrive in one step.
        crate::store::step("arrive");
        let arrive = |at: &Path| {
            crate::vfs::rename_new(at, &dest).map_err(|e| match e.kind() {
                std::io::ErrorKind::AlreadyExists => anyhow::anyhow!(taken()),
                _ => e.into(),
            })
        };
        let arrived = if same_disk {
            match crate::vfs::rename_new(&from, &dest) {
                // Told apart only now (a disk mounted inside another): copied after all.
                Err(e) if other_disk(&e) => {
                    same_disk = false;
                    stage(&mut sums, &staged)
                        .and_then(|()| note_copy(&mut journal, &sums))
                        .and_then(|()| arrive(&staged))
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    Err(anyhow::anyhow!(taken()))
                }
                r => r.map_err(Into::into),
            }
        } else {
            arrive(&staged)
        };
        if let Err(e) = arrived {
            undo(to);
            strip_move_records(&src_top, &token);
            remove_journal(&journal_at);
            let _ = to.save_index();
            let _ = remove_tree(&to.moving_dir().join(&token));
            return Err(super::name_locked(e, &from, &dest));
        }
        let _ = crate::vfs::remove_dir(to.moving_dir().join(&token));
        // Another disk: the originals go, but only those that still are what was copied.
        let mut back = vec![];
        if !same_disk {
            crate::store::step("let go");
            let out = self.internal().join("leaving").join(&token);
            let proof = Proof {
                sums: &sums,
                copy: &dest,
                top: &to.top_dir,
            };
            journal.originals = numbers_under(&from);
            let went = write_journal(&journal_at, &journal)
                .map_err(|e| std::io::Error::other(e.to_string()))
                .and_then(|()| {
                    let_go(
                        &from,
                        &out.join(base_name(&m.rel)),
                        &proof,
                        &mut self.warnings,
                    )
                });
            match went {
                Ok(went_back) => back = went_back,
                Err(e) => self.warnings.push(format!(
                    "Moved to the other folder, but the original file could not be removed ({}): {e}",
                    m.rel
                )),
            }
            back.sort();
            journal.back = back.clone();
        }
        // (until this is written, what is at the target says whether the move has to be finished,
        // and the holding folder that originals are in it)
        journal.note_arrived(&dest);
        if write_left(&journal_at, &mut journal).is_ok() && !same_disk {
            let _ = crate::vfs::remove_dir(self.internal().join("leaving").join(&token));
        }
        let Followed {
            gone,
            kept,
            versions,
            mut rewrote,
        } = self.follow_move(
            to,
            Follow {
                journal: &journal,
                back: &back,
                staying,
                toward,
                resumed: false,
                ledgered: [there, here_back],
            },
        );
        transfers.retain(|(k, _)| !kept.contains(k));
        crate::store::step("done");
        // A version whose copy is not good stays where it was.
        release_history(&versions, &to.top_dir);
        // The move is whole in the target and let go of in the source: its journal goes.
        // The source logs stay where they are (a settle unions them into the
        // target; clearing happens at a later open, never here).
        remove_journal(&journal_at);
        // Reservations travel with their notes (keyed by entry, which the
        // move preserves): the target store records each moved note's id,
        // file line or not, and the source store lets its copy go.
        for (entry_id, did) in &transfers {
            to.reserved_ids.insert(to_id(entry_id), did.clone());
            self.reserved_ids.remove(entry_id);
        }
        for (c, _) in &plans {
            if c.name_home {
                to.log_homes.insert(c.to.clone(), c.home.clone());
            }
            let src_log = sidecar_path(&src_top, "annotations", &c.from, ".jsonl");
            let dst_log = sidecar_path(&dst_top, "annotations", &c.to, ".jsonl");
            let old = crate::vfs::read_to_string(&src_log).ok();
            if let Some(old) = old
                && settle_union(&dst_log, &carried_log(&old, c.to != c.from)).is_err()
            {
                self.warnings.push(
                    "Some comments could not be carried yet; they settle at the next open".into(),
                );
            }
        }
        // The versions kept of the pages rewritten, in either library.
        for q in [self.history_base(), to.history_base()] {
            crate::versions::fit_budget(&q, crate::time::now_ms());
        }
        if kept.is_empty()
            && (self.file_changes.iter().any(|w| w.strong_count() > 0)
                || to.file_changes.iter().any(|w| w.strong_count() > 0))
        {
            // The move as one change of `id`'s place; what is inside a moved folder stays where it is in it.
            let before = gone.get(id).and_then(|g| {
                to.file_state(&root).map(|mut s| {
                    (s.parent, s.order, s.top_order) = (g.parent.clone(), g.order, g.top_order);
                    s
                })
            });
            to.record_arrival(&root, before);
            for (k, _) in numbers(to)
                .into_iter()
                .filter(|(k, n)| was_numbered.get(k) != Some(n))
            {
                let (order, top_order) = was_numbered[&k];
                let before = to.file_state(&k).map(|mut s| {
                    (s.order, s.top_order) = (order, top_order);
                    s
                });
                to.record_file_change(&k, before);
            }
        }
        let names = (base_name(&m.rel), base_name(&rel));
        rewrote.sort_by(|a, b| (&a.0, &a.1).cmp(&(&b.0, &b.1)));
        if !relink::can_keep(rewrote.iter().map(|(_, _, e)| e)) {
            rewrote.clear();
        }
        let mut done = Moved {
            from: m.rel.clone(),
            rewrote,
            names: (names.0 != names.1).then(|| (names.0.to_string(), names.1.to_string())),
            id: root,
            renamed: renamed.into_iter().collect(),
            copied: plans
                .iter()
                .filter(|(c, _)| c.name_home)
                .map(|(c, _)| c.to.clone())
                .collect(),
        };
        done.renamed.sort();
        if let Some(first) = back.first() {
            let at = if first.as_os_str().is_empty() {
                Path::new(&m.rel)
            } else {
                first.as_path()
            };
            let name = at.file_stem().unwrap_or_default().to_string_lossy();
            let here = src_top.file_name().unwrap_or_default().to_string_lossy();
            // Of a folder, the rest may be in the other one: say so, not that nothing moved.
            if gone.values().any(|g| g.folder.is_none()) {
                let said = if back.len() == 1 {
                    crate::localized_format!(
                        "已移动，“{}”除外：它在移动时有改动，仍在“{}”中。",
                        "Moved, except “{}”: it changed while it was moving and is still in {}.",
                        name,
                        here
                    )
                } else {
                    crate::localized_format!(
                        "已移动，有 {} 个文件除外：它们在移动时有改动，仍在“{}”中。",
                        "Moved, except {} files that changed while moving. They are still in {}.",
                        back.len(),
                        here
                    )
                };
                done.renamed.retain(|(old, _)| gone.contains_key(old));
                return Err(MovedExcept {
                    moved: done,
                    id: id.to_string(),
                    went: gone.into_keys().collect(),
                    said,
                }
                .into());
            }
            anyhow::bail!(crate::localized_format!(
                "“{}”在移动时有改动，较新的版本仍在“{}”。",
                "“{}” changed while it was moving. The newer version is still in {}.",
                name,
                here
            ));
        }
        Ok(done)
    }

    /// The ids that must change for `ids` to go into `to` (old to new): an id the target has
    /// stays with what has it there. A new one is what a device finding the file would give it,
    /// unless that is taken too.
    fn ids_beside(
        &self,
        to: &Store,
        ids: &[String],
        new_rel: &HashMap<String, String>,
        wanted: &Wanted,
    ) -> HashMap<String, String> {
        let mut given: HashSet<String> = HashSet::new();
        let mut out = HashMap::new();
        // As for a file found there: a record under another path holds its id while its file is
        // away, and a page in Trash keeps its own.
        let held: HashMap<String, String> = to
            .merged
            .borrow()
            .held_paths()
            .into_iter()
            .map(|(id, path)| (id.into(), path.into()))
            .collect();
        for k in ids {
            let want = wanted
                .ids
                .iter()
                .find(|(now, _)| now == k)
                .map_or(k, |(_, wanted)| wanted);
            let taken = |id: &String, given: &HashSet<String>| {
                to.index.contains_key(id)
                    || given.contains(id)
                    || to.trash.contains_key(id)
                    || held
                        .get(id)
                        .is_some_and(|p| p.trim_end_matches('/') != new_rel[k])
            };
            let id = if !taken(want, &given) {
                want.clone()
            } else {
                let rel = &new_rel[k];
                let found = if self.index[k].folder.is_some() {
                    meta::path_id(&format!("{rel}/"))
                } else {
                    meta::path_id(rel)
                };
                // Versions kept under it are another note's.
                if taken(&found, &given)
                    || self.index.contains_key(&found)
                    || to.history_base().join("history").join(&found).fs_exists()
                {
                    uuid::Uuid::new_v4().to_string()
                } else {
                    found
                }
            };
            given.insert(id.clone());
            if id != *k {
                out.insert(k.clone(), id);
            }
        }
        out
    }

    /// What a move leaves to do once the files are where they go, for one just made and one
    /// finished at the next open: what stayed behind gets another id in the target, the History
    /// goes along, this library lets the rest go, and the links follow, each file read now and
    /// written only over what was read.
    fn follow_move(&mut self, to: &mut Store, f: Follow<'_>) -> Followed {
        let j = f.journal;
        let [there, here] = f.ledgered;
        let (moved, src_rel, dst_rel) = j.moves[0].clone();
        let src_top = self.top_dir.clone();
        let (from, dest) = (self.abs(&src_rel), to.abs(&dst_rel));
        let prefix = format!("{src_rel}/");
        // What went back is still this folder's: its entry and those of the folders over it keep
        // their id and History here, and the copy in the other folder is listed there under a new one.
        let kept: HashSet<String> = j
            .files
            .iter()
            .filter(|file| {
                let at = file.src_rel.strip_prefix(&prefix).unwrap_or("");
                f.back.iter().any(|b| b.starts_with(at))
            })
            .map(|file| file.id.clone())
            .collect();
        let kept_rels: HashSet<&str> = j
            .files
            .iter()
            .filter(|file| kept.contains(&file.id))
            .map(|file| file.src_rel.as_str())
            .collect();
        let stayed: HashSet<String> = f
            .back
            .iter()
            .map(|b| match b.to_string_lossy().replace('\\', "/") {
                b if b.is_empty() => src_rel.clone(),
                b => format!("{prefix}{b}"),
            })
            .chain(kept_rels.iter().map(ToString::to_string))
            .collect();
        // What is at an old place now and did not go back is another's (a program saved the note
        // again, a new one was made there): it keeps its entry, History and the links to it.
        let strangers: HashSet<&str> = j
            .files
            .iter()
            .filter(|file| {
                !kept.contains(&file.id) && self.abs(&file.src_rel).fs_symlink_metadata().is_ok()
            })
            .map(|file| file.id.as_str())
            .collect();
        // The moved entries by their ids in the other folder, and those ids' own here.
        let mut arrivals: HashMap<String, PathBuf> = HashMap::new();
        let mut was_id: HashMap<String, String> = HashMap::new();
        for file in &j.files {
            let id = if kept.contains(&file.id) {
                if let Some(copy) = to.index.remove(file.target_id()) {
                    to.index.insert(file.stays_as.clone(), copy);
                }
                file.stays_as.as_str()
            } else {
                file.target_id()
            };
            arrivals.insert(id.to_string(), self.abs(&file.src_rel));
            was_id.insert(id.to_string(), file.id.clone());
        }
        if !kept.is_empty() {
            derive_tree(&mut to.index);
            if let Err(e) = to.save_index() {
                to.warnings.push(format!(
                    "The other folder's index could not be updated: {e}"
                ));
            }
            // Comments written to what stayed are not to follow it.
            rewrite_records_without(&src_top, |r| {
                r.token == j.token && kept_rels.contains(r.path.as_str())
            });
        }
        // 版本历史 goes along, by id: the files listed when the move began.
        crate::store::step("history");
        let listed = j.history.clone().unwrap_or_else(|| {
            history_files(&self.history_base(), j.files.iter().map(|f| f.id.as_str()))
        });
        let versions = carry_history(
            &self.history_base(),
            &to.history_base(),
            listed.iter().filter(|(id, _)| !kept.contains(id)),
            |id| j.target_of(id),
            j.same_disk,
        );

        // Where each page of this folder was, for the mentions written before the move.
        let mut mentionable: HashMap<PathBuf, String> = j
            .files
            .iter()
            .filter(|file| file.meta.as_ref().is_some_and(|m| m.folder.is_none()))
            .map(|file| (self.abs(&file.src_rel), file.id.clone()))
            .collect();
        for (k, c) in &self.index {
            if c.folder.is_none() && !c.local() {
                mentionable.insert(self.abs(&c.rel), k.clone());
            }
        }
        // This folder's pages as they were, by name, for the `[[…]]` links the move carries across.
        let here_pages = self
            .index
            .values()
            .filter(|c| c.folder.is_none() && !c.local() && !c.rel.is_empty())
            .map(|c| c.rel.as_str());
        let went_pages = j
            .files
            .iter()
            .filter(|file| file.meta.as_ref().is_some_and(|m| m.folder.is_none()))
            .map(|file| file.src_rel.as_str());
        let crossing = std::sync::Arc::new(relink::Crossing {
            top: src_top.clone(),
            names: relink::Names::new(here_pages.chain(went_pages)),
        });
        let parent = self.index.get(&moved).and_then(|m| m.parent.clone());
        let folder = self.index.get(&moved).is_none_or(|m| m.folder.is_some());
        // The source lets go: its entries go (written as a deletion is).
        let gone: HashMap<String, Meta> = j
            .files
            .iter()
            .filter(|file| !kept.contains(&file.id) && !strangers.contains(file.id.as_str()))
            .filter_map(|file| Some((file.id.clone(), self.index.remove(&file.id)?)))
            .collect();
        for file in j.files.iter().filter(|f| strangers.contains(f.id.as_str())) {
            if let (Some(m), Some(moved)) = (self.index.get_mut(&file.id), &file.meta) {
                unsay(m, moved);
            }
        }
        self.foreign
            .retain(|k, _| !folder || !k.starts_with(&prefix) || stayed.contains(k));
        derive_tree(&mut self.index);
        self.keep_emptied(parent);
        for file in &j.files {
            self.parsed.remove(&file.id);
        }
        for k in gone.keys() {
            self.loaded.borrow_mut().remove(k);
        }
        // The links: in the pages that arrived and those of the other folder that led here, then
        // in the pages that stay.
        let went = vec![relink::Shift {
            files: HashMap::new(),
            dirs: vec![(from.clone(), dest.clone())],
        }];
        let stayed: HashSet<PathBuf> = stayed.iter().map(|rel| self.abs(rel)).collect();
        let renamed: HashMap<String, String> = j
            .files
            .iter()
            .filter(|file| !kept.contains(&file.id))
            .filter_map(|file| Some((file.id.clone(), file.new_id.clone()?)))
            .collect();
        let cand = |k: &String| relink::Cand::new(k, (true, true, false), String::new());
        let arrived = arrivals
            .keys()
            .filter(|k| {
                to.index
                    .get(*k)
                    .is_some_and(|c| c.folder.is_none() && c.kind.is_doc())
            })
            .filter(|k| {
                !f.resumed
                    || j.pages
                        .get(&was_id[*k])
                        .is_some_and(|s| sum(&to.path(k.as_str())).is_ok_and(|now| now == *s))
            })
            .chain(
                f.toward
                    .iter()
                    .filter(|k| strangers.is_empty() || reads_as(to, &j.towards, k)),
            )
            .map(cand)
            .collect();
        // (a file that stayed and has no copy there is still where it was)
        let uncopied = stayed
            .iter()
            .filter(|p| {
                p.strip_prefix(&from)
                    .is_ok_and(|rest| under(&dest, rest).fs_symlink_metadata().is_err())
            })
            .cloned()
            .collect();
        let theirs = to.relink_files(
            relink::Rewrite {
                ledgered: there,
                cands: arrived,
                shifts: went.clone(),
                was_at: arrivals,
                stays: uncopied,
                mentionable: mentionable.clone(),
                renamed: renamed.clone(),
                copy_from: Some(src_top.clone()),
                noted: Some((journal_path(&src_top, &j.token), dest.clone())),
                crossing: Some(crossing.clone()),
                ..Default::default()
            },
            true,
        );
        let left_behind = f
            .staying
            .iter()
            .filter(|k| strangers.is_empty() || reads_as(self, &j.stays, k))
            .chain(&kept)
            .map(cand)
            .collect();
        let ours = self.relink_files(
            relink::Rewrite {
                ledgered: here,
                cands: left_behind,
                shifts: went,
                stays: stayed,
                mentionable,
                renamed,
                crossing: Some(crossing),
                ..Default::default()
            },
            true,
        );
        crate::store::step("leave");
        // The page is in the target already: an index not written here only lists it until the next `list` finds its file gone.
        if let Err(e) = self.save_index() {
            self.warnings.push(format!(
                "Moved to the other folder, but the original folder's index could not be updated: {e}"
            ));
        }
        let at = |top: &Path, files: Vec<(String, LineEdits)>| {
            let top = top.to_path_buf();
            files.into_iter().map(move |(id, e)| (top.clone(), id, e))
        };
        let rewrote = at(&to.top_dir, theirs)
            .chain(at(&self.top_dir, ours))
            .collect();
        Followed {
            gone,
            kept,
            versions,
            rewrote,
        }
    }

    /// Reserves `did` for the entry `entry_id` in this top (an id minted in
    /// memory by an open check or comment, not yet in the file): a move
    /// records it, so settle follows the note by id from the start. Keyed
    /// by entry, so renames in this top need no rekeying.
    pub fn reserve_note_id(&mut self, entry_id: &str, did: &str) {
        self.reserved_ids
            .insert(entry_id.to_string(), did.to_string());
    }

    /// The note's `delu-id:` frontmatter value: from the parsed cache, else one read
    /// of its file (a move touches few notes, and identity must not be guessed).
    pub(super) fn delu_id_of(&self, id: &str) -> Option<String> {
        let reserved = self.reserved_ids.get(id).cloned();
        match self.cached_note_id(id) {
            Some(v) => v.or(reserved),
            None => crate::vfs::read_to_string(self.path(id))
                .ok()
                .and_then(|t| delu_md::identity_note_id(&t))
                .or(reserved),
        }
    }

    /// The open editor's baseline of `id` (`load_for_edit`), handed to the library it moved to.
    pub fn take_loaded(&self, id: &str) -> Option<String> {
        self.loaded.borrow_mut().remove(id)
    }
    /// `take_loaded`'s other end: `text`, or (`None`) what its file holds now.
    pub fn give_loaded(&self, id: &str, text: Option<String>) {
        if let Some(t) = text.or_else(|| self.read_doc_text(id).ok()) {
            self.loaded.borrow_mut().insert(id.to_string(), t);
        }
    }

    /// Where `m` (an entry of this library or another's) would go in folder `parent`: its name
    /// there, numbered when taken.
    pub(super) fn rel_for(&self, m: &Meta, parent: Option<&str>) -> String {
        let dir = parent
            .and_then(|p| self.index.get(p))
            .map(|p| p.rel.clone())
            .unwrap_or_default();
        let name = base_name(&m.rel);
        let ext = m.folder.is_none().then(|| ext_of(m));
        let stem = if ext.is_some() { stem_of(name) } else { name };
        // A folder's or Markdown file's name is its title: 「报告 (2).md」 stays that.
        let base = if m.folder.is_some() || m.named_by_file() {
            stem
        } else {
            layout::unnumbered(stem)
        };
        join_rel(&dir, &self.free_name(&dir, base, ext, None))
    }
}

/// The 版本历史 files of `ids` (`.delu/library/history/<id>/`), each with its id.
fn history_files<'a>(base: &Path, ids: impl Iterator<Item = &'a str>) -> Vec<(String, String)> {
    let mut found = vec![];
    for id in ids {
        for e in crate::vfs::read_dir(base.join("history").join(id))
            .into_iter()
            .flatten()
            .flatten()
        {
            if let Some(name) = e.file_name().to_str() {
                found.push((id.to_string(), name.to_string()));
            }
        }
    }
    found
}

/// Takes the versions `files` into another library's History, beside what is there: on one disk a
/// rename, else a copy. Returns each copy with its original, which `release_history` lets go of.
fn carry_history<'a>(
    from: &Path,
    to: &Path,
    files: impl Iterator<Item = &'a (String, String)>,
    as_id: impl Fn(&'a str) -> &'a str,
    same_disk: bool,
) -> Vec<(PathBuf, PathBuf)> {
    let mut copies = vec![];
    for (id, name) in files {
        let original = from.join("history").join(id).join(name);
        let dir = to.join("history").join(as_id(id));
        let copy = dir.join(name);
        if !original.fs_exists() || crate::vfs::create_dir_all(&dir).is_err() {
            continue;
        }
        if same_disk && crate::vfs::rename_new(&original, &copy).is_ok() {
            continue;
        }
        let Ok(bytes) = crate::vfs::read(&original) else {
            continue;
        };
        // A copy cut short holds the start of the version and no more.
        let cut = crate::vfs::read(&copy)
            .map(|there| there.len() < bytes.len() && bytes.starts_with(&there))
            .unwrap_or(true);
        if cut && write_atomic(&copy, &bytes).is_err() {
            continue;
        }
        copies.push((original, copy));
    }
    copies
}

/// Deletes the originals of the versions copied, each only when its copy is proved (`release`).
fn release_history(copies: &[(PathBuf, PathBuf)], top: &Path) {
    let mut flushed = HashSet::new();
    for (original, copy) in copies {
        if let Ok(s) = sum(original) {
            let _ = release_copied(original, copy.clone(), &s, top, &mut flushed);
        }
    }
    for (original, _) in copies {
        if let Some(dir) = original.parent() {
            let _ = crate::vfs::remove_dir(dir);
        }
    }
}

impl Store {
    /// Finishes, or takes back, a move or rename that a stop cut short, from the records in this
    /// top's `.delu/`. No file a person wrote is deleted, save an original whose copy has the same
    /// bytes in the target.
    ///
    /// ```
    /// # fn open(store: &mut delu_doc::store::Store) {
    /// store.recover_move_journal();
    /// # }
    /// ```
    pub fn recover_move_journal(&mut self) {
        for path in journals(&self.top_dir, "renames") {
            self.recover_rename(&path);
        }
        // Beta 5 kept its one record here.
        let old = self.top_dir.join(".delu").join("move-journal.json");
        for path in std::iter::once(old).chain(journals(&self.top_dir, "moves")) {
            self.recover_move(&path);
        }
    }

    /// The record at `path`, when one is there and can be read.
    fn read_journal(&mut self, path: &Path) -> Option<MoveJournal> {
        let bytes = crate::vfs::read(path).ok()?;
        if let Ok(mut j) = serde_json::from_slice::<MoveJournal>(&bytes) {
            // Beta 5 wrote no `moves`: what moved is the entry the others are inside.
            if j.moves.is_empty()
                && let Some(top) = j.files.iter().min_by_key(|f| f.src_rel.len())
            {
                j.moves = vec![(top.id.clone(), top.src_rel.clone(), top.dst_rel.clone())];
            }
            if !j.moves.is_empty() {
                return Some(j);
            }
        }
        self.warnings.push(
            "A move record in this folder could not be read; the move it describes was left alone"
                .into(),
        );
        None
    }

    fn recover_move(&mut self, path: &Path) {
        if !path.fs_exists() {
            return;
        }
        let Some(target) = self.read_journal(path).map(|j| j.target) else {
            return;
        };
        // Its folder is not reachable: the record waits, and nothing is left set aside.
        let to = target.fs_is_dir().then(|| {
            Self::open_with(
                target.clone(),
                &library_key(&target),
                self.me.clone(),
                false,
            )
        });
        let Some(Ok(mut to)) = to else {
            self.bring_back(path);
            return;
        };
        let Ok(_locks) = self.begin_write_both(&mut to) else {
            return;
        };
        // (a move still running held them: its record is gone now)
        let Some(mut j) = self.read_journal(path) else {
            return;
        };
        let (moved, src_rel, dst_rel) = j.moves[0].clone();
        let from = self.abs(&src_rel);
        let out = self.internal().join("leaving").join(&j.token);
        // Never went in: on one disk the source is still there, from another the copy.
        let staged = to.moving_dir().join(&j.token);
        let never_went = if j.same_disk {
            from.fs_symlink_metadata().is_ok()
        } else {
            staged
                .join(base_name(&dst_rel))
                .fs_symlink_metadata()
                .is_ok()
        };
        let sums: Sums = j.sums.iter().cloned().collect();
        // The originals were being compared.
        let letting_go = !j.same_disk && out.fs_exists();
        let left = j.step == "left";
        // On one disk, the original still at its old place is the note, whatever is at the other.
        let stands = j.same_disk && j.stands(&from);
        // To another disk, a copy still staged never arrived, whatever is at the name it picked.
        let waiting = !j.same_disk && never_went;
        // Where it is in the other folder now: where that folder lists it (renamed there since),
        // or where it was going. Only its number or sum says so, never a file being there, however
        // the record reads. Else renamed there outside the app: told by its number alone, and only
        // where one file has it.
        let (mut now_at, mut renamed) = (None, false);
        if !stands && !waiting {
            let listed = to.index.get(j.target_of(&moved)).map(|m| m.rel.clone());
            now_at = listed
                .into_iter()
                .chain([dst_rel.clone()])
                .find(|rel| j.arrived(0, &to.abs(rel)));
            if now_at.is_none() {
                let number = j.marks.first().and_then(|m| m.number);
                now_at = number.and_then(|n| numbered(&to.top_dir, n));
                renamed = now_at.is_some();
            }
        }
        // The copy is nowhere in the other folder: what was set aside goes back.
        if letting_go && now_at.is_none() {
            let proof = Proof {
                sums: &sums,
                copy: &to.abs(&dst_rel),
                top: &to.top_dir,
            };
            let aside = out.join(base_name(&src_rel));
            sort_out(
                &from,
                &aside,
                Path::new(""),
                &proof,
                &mut HashSet::new(),
                &mut vec![],
                &mut self.warnings,
            );
            remove_emptied(&out);
        }
        // The note is at its old place though its History had gone over: it comes back.
        if stands && left {
            let gone_over: Vec<(String, String)> = j
                .history
                .iter()
                .flatten()
                .map(|(id, name)| (j.target_of(id).to_string(), name.clone()))
                .collect();
            let came = carry_history(
                &to.history_base(),
                &self.history_base(),
                gone_over.iter(),
                |id| j.source_of(id),
                j.same_disk,
            );
            release_history(&came, &self.top_dir);
            let over = to.history_base().join("history");
            if gone_over
                .iter()
                .any(|(id, name)| over.join(id).join(name).fs_exists())
            {
                self.not_told(path, j);
                return;
            }
        }
        // Nothing went: the note is where it was and nothing of it is in the other folder.
        let never = stands
            || waiting
            || now_at.is_none()
                && (letting_go && from.fs_symlink_metadata().is_ok()
                    || !left && j.left_there(&from));
        if never {
            // The other folder's index lets go of what this move named. Where a file is, it is
            // another's: if the note never went in, its entry loses only what the move wrote
            // there, and if it went in and was changed, all of it stays.
            let mut changed = false;
            for file in &j.files {
                for id in [file.target_id(), &file.stays_as] {
                    let Some(m) = to.index.get(id) else {
                        continue;
                    };
                    if to.abs(&m.rel).fs_symlink_metadata().is_err() {
                        // (said first: an id can come from a path, and what is found at that
                        // name later has it)
                        to.say_nothing_of(std::iter::once(id));
                        to.index.remove(id);
                        changed = true;
                    } else if never_went
                        && let Some(m) = to.index.get_mut(id)
                        && let Some(moved) = &file.meta
                    {
                        unsay(m, moved);
                        changed = true;
                    }
                }
            }
            if changed {
                derive_tree(&mut to.index);
                let _ = to.save_index();
            }
            let _ = remove_tree(&staged);
            remove_journal(path);
            self.warnings
                .push("A move to another folder was interrupted; nothing was removed".into());
            return;
        }
        let _ = remove_tree(&staged);
        let Some(at) = now_at else {
            self.not_told(path, j);
            return;
        };
        j.ends_at(&at);
        let dest = to.abs(&j.moves[0].2);
        let base = base_name(&src_rel);
        let mut back = j.back.clone();
        if j.step != "left" && !j.same_disk {
            let proof = Proof {
                sums: &sums,
                copy: &dest,
                top: &to.top_dir,
            };
            if letting_go {
                sort_out(
                    &from,
                    &out.join(base),
                    Path::new(""),
                    &proof,
                    &mut HashSet::new(),
                    &mut vec![],
                    &mut self.warnings,
                );
            } else if from.fs_symlink_metadata().is_ok() {
                j.originals = numbers_under(&from);
                let went = write_journal(path, &j)
                    .map_err(|e| std::io::Error::other(e.to_string()))
                    .and_then(|()| let_go(&from, &out.join(base), &proof, &mut self.warnings));
                if let Err(e) = went {
                    self.warnings.push(format!(
                        "Moved to the other folder, but the original file could not be removed ({src_rel}): {e}"
                    ));
                }
            }
            // What is at the old place now stayed behind, if it is an original: a file made there
            // since is another's.
            let mut there = vec![];
            files_under(&from, Path::new(""), &mut there);
            back.extend(there.into_iter().filter(|rel| {
                match j.originals.iter().find(|(at, _)| at == rel) {
                    Some((_, n)) => crate::vfs::file_identity(&under(&from, rel)) == Some(*n),
                    // (no numbers to tell by)
                    None => j.originals.is_empty(),
                }
            }));
        }
        for file in &j.files {
            let Some(meta) = &file.meta else {
                continue;
            };
            let id = file.target_id();
            if renamed {
                // The other folder may have found it at its new name already, as a new file.
                let others: Vec<String> = to
                    .index
                    .iter()
                    .filter(|(k, m)| m.rel == meta.rel && k.as_str() != id)
                    .map(|(k, _)| k.clone())
                    .collect();
                to.say_nothing_of(others.iter().map(String::as_str));
                to.index.retain(|k, _| !others.contains(k));
            }
            let listed = to
                .index
                .entry(id.to_string())
                .or_insert_with(|| meta.clone());
            if renamed {
                listed.rel.clone_from(&meta.rel);
            }
        }
        derive_tree(&mut to.index);
        let _ = to.save_index();
        // Said before anything is followed: a followed page no longer has its mark, and a stop
        // from here on would have it taken for another's.
        j.back.clone_from(&back);
        if !left {
            j.note_arrived(&dest);
            let _ = write_left(path, &mut j);
        }
        let going: HashSet<&str> = j.files.iter().map(|file| file.id.as_str()).collect();
        let came: HashSet<&str> = j.files.iter().map(JournalFile::target_id).collect();
        let pages = |s: &Store, going: &HashSet<&str>| -> Vec<String> {
            s.index
                .iter()
                .filter(|(k, c)| {
                    !going.contains(k.as_str())
                        && c.folder.is_none()
                        && !c.local()
                        && c.kind.is_doc()
                })
                .map(|(k, _)| k.clone())
                .collect()
        };
        let (staying, toward) = (pages(self, &going), pages(&to, &came));
        let done = self.follow_move(
            &mut to,
            Follow {
                journal: &j,
                back: &back,
                staying,
                toward,
                resumed: true,
                ledgered: Default::default(),
            },
        );
        release_history(&done.versions, &to.top_dir);
        let _ = crate::vfs::remove_dir(&out);
        remove_journal(path);
        for q in [self.history_base(), to.history_base()] {
            crate::versions::fit_budget(&q, crate::time::now_ms());
        }
        self.warnings
            .push("Finished a move to another folder that was interrupted".into());
    }

    /// Where the note of the move recorded at `path` went cannot be told: nothing is deleted, no
    /// History moves and no link turns. The record stays, for the file may be found again, and
    /// the person is told once.
    fn not_told(&mut self, path: &Path, mut j: MoveJournal) {
        if j.told {
            return;
        }
        let name = stem_of(base_name(&j.moves[0].1));
        // Which folder has its History: this one, unless all of it had gone over.
        let kept = self.history_base().join("history");
        let still_here = j.history.iter().flatten().next().is_none()
            || j.history
                .iter()
                .flatten()
                .any(|(id, version)| kept.join(id).join(version).fs_exists());
        let folder = if still_here { &self.top_dir } else { &j.target };
        let folder = folder.file_name().unwrap_or_default().to_string_lossy();
        self.warnings.push(crate::localized_format!(
            "移动中断后无法确定“{}”去了哪里。它的历史版本仍保存在“{}”。",
            "Delupad cannot tell where “{}” went when a move was interrupted. Its earlier versions are kept in {}.",
            name,
            folder
        ));
        j.told = true;
        let _ = write_journal(path, &j);
    }

    /// The other folder of the move recorded at `path` cannot be reached: what was set aside to be
    /// let go goes back where it was, numbered beside a file made there since.
    fn bring_back(&mut self, path: &Path) {
        // (a move still running holds this: its record is gone by the time it lets go)
        let Ok(_write) = self.begin_write() else {
            return;
        };
        let Some(j) = self.read_journal(path) else {
            return;
        };
        let src_rel = &j.moves[0].1;
        let out = self.internal().join("leaving").join(&j.token);
        let aside = out.join(base_name(src_rel));
        let from = self.abs(src_rel);
        let mut files = vec![];
        files_under(&aside, Path::new(""), &mut files);
        let mut back = None;
        for rel in &files {
            match put_back(&under(&aside, rel), &under(&from, rel)) {
                Ok(at) => {
                    back.get_or_insert(at);
                }
                Err(e) => self.warnings.push(format!(
                    "A file set aside by a move could not be put back ({src_rel}): {e}"
                )),
            }
        }
        remove_emptied(&out);
        let Some(at) = back else {
            return;
        };
        // A note by the name it has now, a folder by its own.
        let note = files.iter().any(|rel| rel.as_os_str().is_empty());
        let name = if note {
            at.file_stem()
        } else {
            from.file_name()
        };
        let name = name.unwrap_or_default().to_string_lossy();
        let here = self
            .top_dir
            .file_name()
            .unwrap_or_default()
            .to_string_lossy();
        let said = crate::localized_format!(
            "要移到的文件夹现在打不开，“{}”已放回“{}”。",
            "“{}” is back in {}: the folder it was moving to cannot be opened.",
            name,
            here
        );
        self.warnings.push(said);
    }

    /// `recover_move` for a rename or move inside this folder, whose links were still to follow.
    fn recover_rename(&mut self, path: &Path) {
        if !path.fs_exists() {
            return;
        }
        // Held by whoever is following those links right now.
        let Some(_held) = self.try_hold_rename() else {
            return;
        };
        let Ok(_write) = self.begin_write() else {
            return;
        };
        let Some(mut j) = self.read_journal(path) else {
            return;
        };
        // The moves whose files are where they were going, each entry once, where the last left it.
        let mut moves: Vec<(String, String)> = vec![];
        let mut taken = false;
        for (i, (id, from, to)) in j.moves.iter().enumerate() {
            // Where the index lists it (renamed again since), or where it was going.
            let listed = self
                .index
                .get(id)
                .map(|m| &m.rel)
                .filter(|rel| *rel != from);
            let Some(now_at) = listed.into_iter().chain([to]).find(|rel| {
                let at = self.abs(rel);
                if j.step == "left" {
                    at.fs_symlink_metadata().is_ok()
                } else {
                    j.arrived(i, &at)
                }
            }) else {
                continue;
            };
            // Another file at the old name (one that differs in case only is the same file).
            let old = self.abs(from);
            taken |= old.fs_symlink_metadata().is_ok()
                && crate::vfs::file_identity(&old) != crate::vfs::file_identity(&self.abs(now_at));
            match moves.iter_mut().find(|(k, _)| k == id) {
                Some(m) => m.1.clone_from(now_at),
                None => moves.push((id.clone(), now_at.clone())),
            }
        }
        // Said before anything is followed (as `recover_move` does), of the moves that were made.
        if j.step != "left" && !moves.is_empty() {
            j.moves = moves
                .iter()
                .filter_map(|(id, now_at)| {
                    let was = j.files.iter().find(|f| f.id == *id)?;
                    Some((id.clone(), was.src_rel.clone(), now_at.clone()))
                })
                .collect();
            j.marks.clear();
            let _ = write_left(path, &mut j);
        }
        // The index as it was before them, and the moves made again in it alone.
        for file in &j.files {
            if let Some(m) = self.index.get_mut(&file.id) {
                m.rel.clone_from(&file.src_rel);
            }
        }
        derive_tree(&mut self.index);
        moves.retain(|(id, to)| self.index.get(id).is_some_and(|m| m.rel != *to));
        if !moves.is_empty() {
            match self.plan_relocate(&moves, &[]) {
                Ok(mut plan) => {
                    // A moved page is followed only while it reads as it did before the move.
                    self.keep_unfollowed(&mut plan, &j.pages);
                    if taken {
                        // Only the pages that read as when they were written down meant the
                        // note by the old name.
                        let new_rel = &plan.new_rel;
                        plan.job
                            .retain(|k| new_rel.contains_key(k) || reads_as(self, &j.stays, k));
                    }
                    if let Err(e) = self.land_relocate(plan) {
                        self.warnings
                            .push(format!("An interrupted rename could not be saved: {e}"));
                    }
                    self.warnings
                        .push("Finished a rename that was interrupted".into());
                }
                Err(e) => self
                    .warnings
                    .push(format!("An interrupted rename could not be finished: {e}")),
            }
        }
        let _ = crate::vfs::remove_file(path);
    }

    /// Drops from `plan` the moved pages that no longer read as they did before the move: their
    /// links have been followed, or another program wrote to them.
    fn keep_unfollowed(&self, plan: &mut super::Moving, pages: &HashMap<String, [u8; 32]>) {
        let new_rel = &plan.new_rel;
        plan.job.retain(|k| {
            new_rel.get(k).is_none_or(|rel| {
                pages
                    .get(k)
                    .is_some_and(|s| sum(&self.abs(rel)).is_ok_and(|now| now == *s))
            })
        });
    }

    /// The lock of the rename record, if no one holds it.
    fn try_hold_rename(&self) -> Option<crate::vfs::File> {
        let path = super::lock_path_at(&self.top_dir).with_extension("rename");
        crate::vfs::create_dir_all(path.parent()?).ok()?;
        let f = crate::vfs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(path)
            .ok()?;
        f.try_lock().ok()?;
        Some(f)
    }

    /// Adds `moves`, about to be made (`new_rel`: where every entry goes), to the record of this
    /// gesture, and writes it down when links will have to follow (`cands`: the pages with some).
    pub(super) fn journal_rename(
        &mut self,
        earlier: Option<Log>,
        moves: &[(String, String)],
        new_rel: &HashMap<String, String>,
        cands: &[String],
    ) -> Result<Log> {
        let mut log = earlier.unwrap_or_else(|| Log {
            journal: MoveJournal {
                token: uuid::Uuid::new_v4().to_string(),
                target: self.top_dir.clone(),
                step: "begin".to_string(),
                same_disk: true,
                moves: vec![],
                files: vec![],
                sums: vec![],
                pages: HashMap::new(),
                back: vec![],
                history: None,
                marks: vec![],
                stays: HashMap::new(),
                towards: HashMap::new(),
                told: false,
                originals: vec![],
            },
            lock: None,
        });
        let j = &mut log.journal;
        j.step = "begin".to_string();
        for (id, to) in moves {
            if let Some(m) = self.index.get(id) {
                j.moves.push((id.clone(), m.rel.clone(), to.clone()));
                // (read only when a record will be written)
                j.marks.push(if cands.is_empty() {
                    Mark::default()
                } else {
                    Mark::of(&self.abs(&m.rel))
                });
            }
        }
        let known: HashMap<String, usize> = j
            .files
            .iter()
            .enumerate()
            .map(|(i, f)| (f.id.clone(), i))
            .collect();
        for (k, to) in new_rel {
            match known.get(k).and_then(|i| j.files.get_mut(*i)) {
                Some(file) => file.dst_rel.clone_from(to),
                None => {
                    if let Some(m) = self.index.get(k) {
                        j.files.push(JournalFile {
                            id: k.clone(),
                            src_rel: m.rel.clone(),
                            dst_rel: to.clone(),
                            meta: None,
                            stays_as: String::new(),
                            new_id: None,
                        });
                    }
                }
            }
        }
        if cands.is_empty() {
            return Ok(log);
        }
        let moved: HashSet<&str> = j.files.iter().map(|f| f.id.as_str()).collect();
        for k in cands {
            let sums = if moved.contains(k.as_str()) {
                &mut j.pages
            } else {
                &mut j.stays
            };
            if !sums.contains_key(k)
                && let Ok(s) = sum(&self.path(k))
            {
                sums.insert(k.clone(), s);
            }
        }
        if log.lock.is_none() {
            log.lock = self.try_hold_rename();
        }
        // (another process is renaming here and holds what keeps a record from being finished
        // while its rename runs: this one goes without)
        if log.lock.is_some() {
            crate::store::step("journal");
            let at = rename_journal_path(&self.top_dir, &log.journal.token);
            write_journal(&at, &log.journal)?;
        }
        Ok(log)
    }

    /// The files of the record `log` are where they were going.
    pub(super) fn journal_renamed(&self, log: &mut Log) {
        if log.lock.is_some() {
            let at = rename_journal_path(&self.top_dir, &log.journal.token);
            // Best effort: without it recovery tells the files by their marks.
            let _ = write_left(&at, &mut log.journal);
        }
    }

    /// The links a gesture left to follow have been: its record goes.
    pub(super) fn drop_rename_journal(&self, log: Log) {
        if log.lock.is_some() {
            crate::store::step("done");
            remove_journal(&rename_journal_path(&self.top_dir, &log.journal.token));
        }
    }

    /// Before the entries `ids`, named here for a move that did not happen, are taken out again:
    /// writes that nothing is said of them. An id can come from a path, so a file found at one of
    /// those names later has it, and must not take the note's pin and place.
    fn say_nothing_of<'a>(&mut self, ids: impl Iterator<Item = &'a str>) {
        let mut said = false;
        for id in ids {
            if let Some(m) = self.index.get_mut(id) {
                *m = Meta {
                    folder: m.folder.clone(),
                    created: m.created,
                    modified: m.modified,
                    parent: m.parent.clone(),
                    markdown: m.markdown,
                    name: m.name.clone(),
                    rel: m.rel.clone(),
                    kind: m.kind,
                    ..Meta::default()
                };
                said = true;
            }
        }
        if said && let Err(e) = self.save_index() {
            self.warnings.push(format!(
                "The other folder's index could not be updated: {e}"
            ));
        }
    }

    /// Both libraries' write locks, in the one order every move takes them.
    fn begin_write_both(&mut self, to: &mut Store) -> Result<(WriteLock, WriteLock)> {
        Ok(if self.top_dir < to.top_dir {
            let a = self.begin_write()?;
            (a, to.begin_write()?)
        } else {
            let b = to.begin_write()?;
            (self.begin_write()?, b)
        })
    }

    /// Decides this top's settle jobs (at most `limit`), the shown note's
    /// id first when `priority` names one. Reads records, stamps and the
    /// carrier set only — no log contents. An unchanged (end, stamp) with
    /// a carrier here needs no job; with no carrier it still needs the
    /// clearing job. Set-aside logs from interrupted clearings lead.
    /// Whether the file at a log's recorded home is still that log's
    /// note, by evidence: a telling quote of the log's cards survives
    /// in its text, or the recorded file identity or text fingerprint
    /// still matches. With no evidence record at all (a library from
    /// before records existed) the home counts — conservative, toward
    /// never clearing under a living note; a record that fails counts
    /// not at all.
    fn home_evidence_ok(&self, did: &str, p: &crate::store::Parsed, file: &Path) -> bool {
        if let Some(qs) = self.log_quotes.get(did)
            && qs.iter().any(|q| p.body.contains(q.as_str()))
        {
            return true;
        }
        let Some(rec) = self.evidence.get(did) else {
            return true;
        };
        if let Some(fid) = rec.file_identity()
            && crate::vfs::file_identity(file) == Some(fid)
        {
            return true;
        }
        !rec.fingerprint.is_empty() && rec.fingerprint == p.fingerprint
    }

    pub fn plan_settle(
        &self,
        priority: Option<&str>,
        limit: usize,
        exclude: &HashSet<String>,
    ) -> Vec<SettleJob> {
        let mut jobs: Vec<SettleJob> = vec![];
        // Carriers of every id (one pass over the parsed cache only — no
        // file reads on the window thread; an unparsed page counts as a
        // possible carrier, so clearing waits for a later pass).
        let mut carriers: HashSet<String> = HashSet::new();
        let mut unknown = false;
        let mut rels: HashMap<&str, &String> = HashMap::new();
        for k in self.index.keys() {
            if self.index[k].folder.is_some() {
                continue;
            }
            rels.insert(self.index[k].rel.as_str(), k);
            match self.parsed_as_on_disk(k) {
                Some(p) => {
                    if let Some(d) = &p.delu_id {
                        carriers.insert(d.clone());
                    }
                }
                None => unknown = true,
            }
        }
        // A note whose file carries no `delu-id:` line (written only by
        // the person's own action) still carries its log here through
        // the log's recorded home (Article 7) — but only with evidence
        // the file there is still that note (same file, same text, or a
        // telling quote surviving). A path alone never proves it, so a
        // reused path does not block clearing the old log.
        for (did, home) in &self.log_homes {
            let norm = home.replace('\\', "/");
            let Some(k) = rels.get(home.as_str()).or_else(|| rels.get(norm.as_str())) else {
                continue;
            };
            let Some(p) = self.parsed_as_on_disk(k) else {
                continue;
            };
            if self.home_evidence_ok(did, p, &self.top_dir.join(home)) {
                carriers.insert(did.clone());
            }
        }
        let clearable = |did: &str| !unknown && !carriers.contains(did) && self.trash.is_empty();
        // This top's records once, up front: tokens and the resolve cache
        // both read this snapshot.
        let records = read_move_records(&self.top_dir);
        let tokens_of = |did: &str| -> Vec<String> {
            records
                .iter()
                .filter(|r| r.did == did)
                .map(|r| r.token.clone())
                .collect()
        };
        let mut rec_cache: HashMap<PathBuf, Vec<MoveRecord>> = HashMap::new();
        rec_cache.insert(self.top_dir.clone(), records.clone());
        // Set-aside logs first (interrupted clearings).
        let ann_dir = self.top_dir.join(".delu/annotations");
        if let Ok(entries) = crate::vfs::read_dir(&ann_dir) {
            for e in entries.flatten() {
                if jobs.len() >= limit {
                    return jobs;
                }
                let name = e.file_name().to_string_lossy().into_owned();
                let Some(did) = name.split(".jsonl.move-aside-").next() else {
                    continue;
                };
                if did.is_empty() || did.contains('/') || exclude.contains(did) {
                    continue;
                }
                let (end, as_did) = resolve_with_cache(&self.top_dir, did, &mut rec_cache);
                if end == self.top_dir || !end.fs_is_dir() {
                    continue;
                }
                let clear = clearable(did);
                jobs.push(SettleJob {
                    did: did.to_string(),
                    src: ann_dir.join(&name),
                    dst: sidecar_path(&end, "annotations", &as_did, ".jsonl"),
                    aside: None,
                    main: (!clear)
                        .then(|| sidecar_path(&self.top_dir, "annotations", did, ".jsonl")),
                    aside_source: true,
                    clear,
                    union_first: true,
                    stamp: (end, 0, String::new()),
                    tokens: tokens_of(did),
                });
            }
        }
        let mut dids: Vec<String> = vec![];
        for r in &records {
            if !dids.contains(&r.did) {
                dids.push(r.did.clone());
            }
        }
        if let Some(p) = priority
            && let Some(pos) = dids.iter().position(|d| d == p)
        {
            dids.swap(0, pos);
        }
        for did in dids {
            if jobs.len() >= limit {
                break;
            }
            if exclude.contains(&did) {
                continue;
            }
            let (end, as_did) = resolve_with_cache(&self.top_dir, &did, &mut rec_cache);
            if end == self.top_dir || !end.fs_is_dir() {
                continue;
            }
            let src_log = sidecar_path(&self.top_dir, "annotations", &did, ".jsonl");
            let stamp = file_stamp(&src_log);
            let settled =
                self.settled_lens.get(&did) == Some(&(end.clone(), stamp.0, stamp.1.clone()));
            // A move whose record is still there may not have happened: its log stays.
            let open = records
                .iter()
                .any(|r| r.did == did && journal_path(&self.top_dir, &r.token).fs_exists());
            let clear = !open && clearable(&did) && src_log.fs_exists();
            if settled && !clear {
                continue;
            }
            let aside = clear.then(|| {
                let token = records
                    .iter()
                    .rev()
                    .find(|r| r.did == did)
                    .map(|r| r.token.clone())
                    .unwrap_or_default();
                sidecar_path(
                    &self.top_dir,
                    "annotations",
                    &did,
                    &format!(".jsonl.move-aside-{token}"),
                )
            });
            jobs.push(SettleJob {
                did: did.clone(),
                src: src_log,
                dst: sidecar_path(&end, "annotations", &as_did, ".jsonl"),
                aside,
                main: None,
                aside_source: false,
                clear,
                union_first: !settled,
                stamp: (end.clone(), stamp.0, stamp.1.clone()),
                tokens: tokens_of(&did),
            });
        }
        jobs
    }

    /// Books one executed job: remembers its stamp, or (when the source
    /// log was cleared) drops the stamp and the id's records.
    pub fn apply_settled(&mut self, job: &SettleJob, ok: bool) {
        if !ok {
            self.warnings.push(format!(
                "Comments of a moved note ({}) could not settle yet; they are retried at the next open",
                job.did
            ));
            return;
        }
        if job.clear {
            self.settled_lens.remove(&job.did);
            // Only the records the plan saw, and only when the source log
            // was not recreated while the job ran (a late writer there
            // makes this clearing stale; the next plan settles it again).
            if !job.src.fs_exists() {
                remove_records_for_tokens(&self.top_dir, &job.did, &job.tokens);
            }
        } else if job.aside.is_none() && job.main.is_none() {
            self.settled_lens.insert(job.did.clone(), job.stamp.clone());
        }
    }

    /// Unions this top's old logs into where their notes live now (the end
    /// of their move-record chains), then — only when no carrier of the id
    /// remains here — clears the old log: renamed aside, read again,
    /// unioned, verified event-for-event in the target, and only then
    /// removed (with its records). Any failure leaves the log where it
    /// was. Executed here in one go for tests and the unlimited sweep;
    /// the app plans, executes on the background executor and applies.
    pub fn settle_move_records(&mut self) {
        self.settle_inner(usize::MAX);
    }

    /// Settles at most `limit` ids (asides included) needing work;
    /// already-settled ids are skipped by their stamp and cost a stat
    /// each. Repeating calls walk the whole backlog in slices.
    pub fn settle_move_records_limited(&mut self, limit: usize) {
        self.settle_inner(limit);
    }

    fn settle_inner(&mut self, limit: usize) {
        let jobs = self.plan_settle(None, limit, &HashSet::new());
        for job in &jobs {
            #[cfg(test)]
            settle_work::job();
            let ok = settle_job_file(job).is_ok();
            self.apply_settled(job, ok);
        }
    }
}

/// One settle unit of file work, decided by `Store::plan_settle` (records,
/// carriers, stamps — the window thread's only share) and executed by
/// `settle_job_file` (file reads/unions/verifies only, no store), then
/// booked by `Store::apply_settled`.
#[derive(Debug, Clone)]
pub struct SettleJob {
    pub did: String,
    /// The source log (or the set-aside file, for an aside job).
    pub src: PathBuf,
    /// The chain end's log.
    pub dst: PathBuf,
    /// Main-kind clearing: rename `src` here first, then union.
    pub aside: Option<PathBuf>,
    /// Aside-kind with a carrier here: also union back into this log.
    pub main: Option<PathBuf>,
    /// `src` already is a set-aside file (an interrupted clearing).
    pub aside_source: bool,
    /// The id's records end with this job (source log cleared).
    pub clear: bool,
    /// Union `src` into `dst` before any clearing (stamp mismatch).
    pub union_first: bool,
    /// `(end top, source length, source mtime)` to remember on apply.
    pub stamp: (PathBuf, u64, String),
    /// Tokens of this id's records the plan saw (from this job's top):
    /// only these are removed when a clearing lands.
    pub tokens: Vec<String>,
}

/// Counts one settle write for tests; empty and inlined away in a release build.
#[inline]
fn counted_write() {
    #[cfg(test)]
    settle_work::write();
}

/// Counts the log files the open scan reads, for tests: "open stays linear in the logs" is
/// asserted as "each log is read once", which machine load does not change.
#[cfg(test)]
mod open_work {
    use std::cell::Cell;
    thread_local! {
        static LOG_READS: Cell<u64> = const { Cell::new(0) };
    }
    pub(super) fn reset() {
        LOG_READS.with(|c| c.set(0));
    }
    pub(super) fn log_reads() -> u64 {
        LOG_READS.with(Cell::get)
    }
    pub(super) fn log_read() {
        LOG_READS.with(|c| c.set(c.get() + 1));
    }
}

/// Counts settle work for tests. Elapsed milliseconds multiply with
/// machine load; these counts do not, so "the second settle is cheap" is
/// asserted as "no job, no source read, no write" whatever the machine.
#[cfg(test)]
mod settle_work {
    use std::cell::Cell;
    thread_local! {
        static JOBS: Cell<u64> = const { Cell::new(0) };
        static SOURCE_READS: Cell<u64> = const { Cell::new(0) };
        static WRITES: Cell<u64> = const { Cell::new(0) };
    }
    pub(super) fn reset() {
        JOBS.with(|c| c.set(0));
        SOURCE_READS.with(|c| c.set(0));
        WRITES.with(|c| c.set(0));
    }
    pub(super) fn snapshot() -> (u64, u64, u64) {
        (
            JOBS.with(Cell::get),
            SOURCE_READS.with(Cell::get),
            WRITES.with(Cell::get),
        )
    }
    pub(super) fn job() {
        JOBS.with(|c| c.set(c.get() + 1));
    }
    pub(super) fn source_read() {
        SOURCE_READS.with(|c| c.set(c.get() + 1));
    }
    pub(super) fn write() {
        WRITES.with(|c| c.set(c.get() + 1));
    }
}

/// Executes one settle job: file reads, unions and verifies only — no
/// store is touched, so it runs on the background executor while the
/// window thread goes about its business. The source log is never
/// shortened: clearing renames it aside, unions, verifies every event
/// id in the target, and only then removes the aside.
pub fn settle_job_file(job: &SettleJob) -> Result<()> {
    let other_id = job.dst.file_stem().is_none_or(|s| s != job.did.as_str());
    let sent = |text: &str| carried_log(text, other_id).into_owned();
    if job.aside_source {
        // The source is itself a set-aside file from an interrupted clearing.
        #[cfg(test)]
        settle_work::source_read();
        let text = crate::vfs::read_to_string(&job.src)?;
        if settle_union(&job.dst, &sent(&text))? {
            counted_write();
        }
        let mut into = vec![(job.dst.as_path(), other_id)];
        if !job.clear
            && let Some(main) = &job.main
        {
            settle_union(main, &text)?;
            into.push((main.as_path(), false));
        }
        return release_log(&job.src, &into);
    }
    if job.union_first {
        #[cfg(test)]
        settle_work::source_read();
        let text = crate::vfs::read_to_string(&job.src)?;
        if settle_union(&job.dst, &sent(&text))? {
            counted_write();
        }
    }
    if job.clear
        && let Some(aside) = &job.aside
    {
        crate::vfs::rename(&job.src, aside)?;
        #[cfg(test)]
        settle_work::source_read();
        let aside_text = crate::vfs::read_to_string(aside)?;
        if settle_union(&job.dst, &sent(&aside_text))? {
            counted_write();
        }
        release_log(aside, &[(&job.dst, other_id)])?;
    }
    Ok(())
}

/// Bring an orphaned log to the one note that carries its id: a note moved
/// between top-level folders while the app was closed (or before the carry in
/// `move_across` existed) left its log behind in the old top. The old cases
/// have no journal, so the bar is global and strict: exactly one note in ALL
/// of `tops` carries the id, no top has an unparsed page (any doubt stops
/// everything), and that note's top has no log for it yet. Then the log is
/// copied there and verified, its pending reads and check-done mark come
/// when the target has none, and the old log stays behind as a backup under
/// `.delu/orphaned/` (never loaded, searched or shown) — nothing is removed.
/// Returns the (receiving top's index in `tops`, note id) pairs that came over.
pub fn carry_orphaned_logs(tops: &[&Store]) -> Result<Vec<(usize, String)>> {
    // Every carrier of every id, across all tops; an unparsed page anywhere
    // could carry any id, so any unknown identity stops the sweep.
    let mut carriers: HashMap<String, (usize, usize)> = HashMap::new();
    let mut per_top: Vec<std::collections::HashSet<String>> = vec![];
    for (ti, top) in tops.iter().enumerate() {
        let mut mine = std::collections::HashSet::new();
        let mut rels: std::collections::HashMap<String, String> = std::collections::HashMap::new();
        for k in top.index.keys() {
            if top.index[k].folder.is_none() {
                rels.insert(top.index[k].rel.clone(), k.clone());
            }
            match top.cached_note_id(k) {
                Some(Some(d)) => {
                    mine.insert(d.clone());
                    let e = carriers.entry(d).or_insert((0, ti));
                    e.0 += 1;
                }
                Some(None) => {}
                None => return Ok(vec![]),
            }
        }
        // A carrier through its log's recorded home (the note file may
        // carry no `delu-id:` line — Article 7), only with evidence the
        // file there is still that note: counted once per top.
        for (did, home) in &top.log_homes {
            if mine.contains(did) {
                continue;
            }
            let norm = home.replace('\\', "/");
            let Some(k) = rels.get(home).or_else(|| rels.get(&norm)) else {
                continue;
            };
            let Some(p) = top.parsed_as_on_disk(k) else {
                continue;
            };
            if top.home_evidence_ok(did, p, &top.top_dir.join(home)) {
                mine.insert(did.clone());
                let e = carriers.entry(did.clone()).or_insert((0, ti));
                e.0 += 1;
            }
        }
        per_top.push(mine);
    }
    let mut carried = vec![];
    for (si, src) in tops.iter().enumerate() {
        let Ok(entries) = crate::vfs::read_dir(src.top_dir.join(".delu/annotations")) else {
            continue;
        };
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let Some(did) = name.strip_suffix(".jsonl") else {
                continue;
            };
            if per_top[si].contains(did)
                || did.is_empty()
                || !did
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
            {
                continue;
            }
            let Some(&(count, ti)) = carriers.get(did) else {
                continue;
            };
            if count != 1 || ti == si {
                continue;
            }
            let dst = tops[ti];
            let dst_log = sidecar_path(&dst.top_dir, "annotations", did, ".jsonl");
            if dst_log.fs_exists() {
                continue;
            }
            let src_log = sidecar_path(&src.top_dir, "annotations", did, ".jsonl");
            let Ok(old) = crate::vfs::read_to_string(&src_log) else {
                continue;
            };
            if delu_annot::parse_jsonl(&old).events.is_empty() {
                continue;
            }
            if settle_union(&dst_log, &old).is_err() {
                let _ = crate::vfs::remove_file(&dst_log);
                continue;
            }
            // The old log stays as a backup: `.delu/orphaned/` is loaded,
            // searched and shown by nothing.
            let backup = src
                .top_dir
                .join(".delu/orphaned")
                .join(format!("{did}.jsonl"));
            if let Some(dir) = backup.parent() {
                let _ = crate::vfs::create_dir_all(dir);
            }
            let _ = write_atomic(&backup, old.as_bytes());
            let ids = (did, did);
            let _ = copy_sidecar(&src.top_dir, &dst.top_dir, "pending", ids, ".txt");
            let _ = copy_sidecar(&src.top_dir, &dst.top_dir, "repairs/front-quotes", ids, "");
            let _ = copy_sidecar(&src.top_dir, &dst.top_dir, "drafts", ids, ".json");
            carried.push((ti, did.to_string()));
        }
    }
    Ok(carried)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Block, BlockKind, InlineDocLink, InlineKind, Marks, RichText};

    /// A library in a fresh temporary folder, removed on drop.
    struct Lib(PathBuf);
    impl Lib {
        fn new(name: &str) -> Self {
            // one level down: a test may put things beside the library
            Lib(crate::test_dir::test_dir(&format!("fdl-across-{name}")).join("lib"))
        }
        fn open(&self) -> Store {
            Store::open_at(self.0.clone()).unwrap()
        }
        fn read(&self, rel: &str) -> String {
            crate::vfs::read_to_string(self.0.join(rel)).unwrap()
        }
    }
    impl Drop for Lib {
        fn drop(&mut self) {
            let _ = crate::vfs::remove_dir_all(&self.0);
            let _ =
                crate::vfs::remove_file(super::parsed_cache_path(&self.0, &library_key(&self.0)));
        }
    }

    fn doc(title: &str) -> Document {
        Document {
            title: RichText::plain(title),
            ..Default::default()
        }
    }
    fn mention(d: &mut Document, id: &str, title: &str) {
        let mut b = Block::text("");
        b.text = RichText::plain("见 ");
        b.text.push(
            "\u{fffc}",
            Marks {
                inline: Some(docxml::to_inline(InlineKind::DocLink(InlineDocLink {
                    id: id.into(),
                    title: title.into(),
                }))),
                ..Default::default()
            },
        );
        d.blocks.push(b);
    }
    fn picture(d: &mut Document, src: &Path) {
        d.blocks.push(Block::new(
            BlockKind::Image {
                src_kind: "src".into(),
                src: src.to_string_lossy().into_owned(),
                width: None,
                height: None,
                caption: None,
                crop: None,
            },
            Default::default(),
        ));
    }
    fn entry(s: &mut Store, id: &str) -> Option<Entry> {
        s.list().into_iter().find(|e| e.id == id)
    }
    fn moving_left(l: &Lib) -> usize {
        crate::vfs::read_dir(l.0.join(".delu/library/moving"))
            .map(|d| d.count())
            .unwrap_or(0)
    }

    const CARRY_ID: &str = "01M9XPQR080009Q59WX2PSCK49";

    fn carry_line_for(did: &str, ev: &str, exact: &str) -> String {
        format!(
            "{{\"type\":\"created\",\"event_id\":\"{ev}\",\"at\":1797354342308,\"annotation\":{{\"id\":\"{ev}Q\",\"note_id\":\"{did}\",\"kind\":\"assumption\",\"by\":\"ai\",\"model\":\"m\",\"anchor\":{{\"exact\":\"{exact}\",\"prefix\":\"\",\"suffix\":\"\",\"start\":0,\"end\":{},\"block_hash\":\"fnv1a:4e0c307c8bdce1b2\"}},\"title\":\"t\",\"body\":\"b\",\"confidence\":\"high\",\"severity\":\"low\",\"question_for_author\":\"q\",\"at\":1797354342308}}}}",
            exact.len()
        )
    }

    fn carry_line(ev: &str, exact: &str) -> String {
        format!(
            "{{\"type\":\"created\",\"event_id\":\"{ev}\",\"at\":1797354342308,\"annotation\":{{\"id\":\"{ev}Q\",\"note_id\":\"{CARRY_ID}\",\"kind\":\"assumption\",\"by\":\"ai\",\"model\":\"m\",\"anchor\":{{\"exact\":\"{exact}\",\"prefix\":\"\",\"suffix\":\"\",\"start\":0,\"end\":{},\"block_hash\":\"fnv1a:4e0c307c8bdce1b2\"}},\"title\":\"t\",\"body\":\"b\",\"confidence\":\"high\",\"severity\":\"low\",\"question_for_author\":\"q\",\"at\":1797354342308}}}}",
            exact.len()
        )
    }

    fn put_file(lib: &Lib, rel: &str, text: &str) {
        let p = lib.0.join(rel);
        crate::vfs::create_dir_all(p.parent().unwrap()).unwrap();
        crate::vfs::write(&p, text).unwrap();
    }

    fn note_with_id(title: &str, body: &str) -> String {
        format!("---\ndelu-id: {CARRY_ID}\n---\n{title}\n\n{body}\n")
    }

    /// Another program at work in the middle of a move (`store::step`): `act` is told each step
    /// as the move reaches it, however fast or slow the machine is. Ends with the guard.
    struct Meanwhile;

    impl Meanwhile {
        fn new(act: impl FnMut(&str) + 'static) -> Self {
            crate::store::STEP.with(|h| *h.borrow_mut() = Some(Box::new(act)));
            Self
        }

        /// `act` once, the first time the move reaches `at`.
        fn at(at: &'static str, act: impl FnOnce() + 'static) -> Self {
            let mut act = Some(act);
            Self::new(move |step| {
                if step == at
                    && let Some(f) = act.take()
                {
                    f();
                }
            })
        }
    }

    impl Drop for Meanwhile {
        fn drop(&mut self) {
            crate::store::STEP.with(|h| h.borrow_mut().take());
        }
    }

    /// Another program adds `text` to the file at `p`, when there is one.
    fn append(p: &Path, text: &str) -> bool {
        use std::io::Write as _;
        std::fs::OpenOptions::new()
            .append(true)
            .open(p)
            .and_then(|mut f| f.write_all(text.as_bytes()))
            .is_ok()
    }

    /// Another program makes a file at `p`, when nothing is there and its folder is.
    fn make(p: &Path, text: &str) -> bool {
        use std::io::Write as _;
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(p)
            .and_then(|mut f| f.write_all(text.as_bytes()))
            .is_ok()
    }

    /// Some file a person can see in `dir` (not a move's holding folders) says `text`.
    fn says(dir: &Path, text: &str) -> bool {
        crate::vfs::read_dir(dir).is_ok_and(|list| {
            list.flatten().any(|e| {
                let p = e.path();
                if p.fs_is_dir() {
                    !matches!(e.file_name().to_str(), Some("moving" | "leaving")) && says(&p, text)
                } else {
                    crate::vfs::read_to_string(&p).is_ok_and(|t| t.contains(text))
                }
            })
        })
    }

    /// Moves `id` of `a` to the top of `b`, between disks as `other` says.
    fn over(a: &mut Store, b: &mut Store, id: &str, other: bool) -> Result<()> {
        OTHER_DISK.with(|o| o.set(other));
        let moved = a.move_across(b, id, None, Place::Before(None));
        OTHER_DISK.with(|o| o.set(false));
        moved.map(drop)
    }

    /// Another program makes the file at the name the move picked, after the move looked and
    /// before the files arrive: its file is not written over, and nothing moves.
    #[test]
    fn a_file_made_at_the_target_during_a_move_is_not_written_over() {
        for other in [false, true] {
            let (la, lb) = (Lib::new("made-a"), Lib::new("made-b"));
            put_file(&la, "甲.md", "from a\n");
            let (mut a, mut b) = (la.open(), lb.open());
            let pinned = entry_at(&mut a, "甲.md");
            a.set_pinned(&pinned, true).unwrap();
            let was = entry_at(&mut a, "甲.md");
            let _ = b.list();
            let target = lb.0.join("甲.md");
            let _meanwhile = Meanwhile::at("arrive", move || assert!(make(&target, "theirs\n")));
            let why = over(&mut a, &mut b, &was, other).unwrap_err().to_string();
            assert!(
                why.contains("A file with this name is already there"),
                "{why}"
            );
            assert_eq!(lb.read("甲.md"), "theirs\n");
            assert_eq!(la.read("甲.md"), "from a\n");
            assert_eq!(entry_at(&mut a, "甲.md"), was);
            // Its file does not get the pin that was written for the note on its way.
            let mut fresh = lb.open();
            let theirs = entry_at(&mut fresh, "甲.md");
            assert!(!entry(&mut fresh, &theirs).unwrap().meta.pinned, "{other}");
        }
    }

    /// Both folders have the note, or the moved folder holds one the other has too: both are kept.
    #[test]
    fn a_namesake_in_the_other_folder_is_kept_beside_what_moves() {
        for (rel, moved, at) in [
            ("Note.md", "Note.md", "Note (2).md"),
            ("Sub/Note.md", "Sub", "Sub (2)/Note.md"),
        ] {
            let (la, lb) = (Lib::new("name-a"), Lib::new("name-b"));
            put_file(&la, rel, "from a\n");
            put_file(&lb, rel, "from b\n");
            let (mut a, mut b) = (la.open(), lb.open());
            let id = entry_at(&mut a, moved);
            let _ = b.list();
            over(&mut a, &mut b, &id, false).unwrap();
            assert_eq!(lb.read(rel), "from b\n");
            assert_eq!(lb.read(at), "from a\n");
            assert!(!la.0.join(rel).fs_exists());
        }
    }

    /// Another program writes into the note after it was copied to another disk: the note stays
    /// where it was with its words and id, the other folder has the copy, and the move says so.
    #[test]
    fn an_edit_made_while_a_move_copies_is_not_lost() {
        let (la, lb) = (Lib::new("edited-a"), Lib::new("edited-b"));
        put_file(&la, "甲.md", "from a\n");
        let (mut a, mut b) = (la.open(), lb.open());
        let was = entry_at(&mut a, "甲.md");
        let _ = b.list();
        let source = la.0.join("甲.md");
        let _meanwhile = Meanwhile::at("arrive", move || {
            assert!(append(&source, "typed elsewhere\n"));
        });
        let why = over(&mut a, &mut b, &was, true).unwrap_err().to_string();
        assert!(
            why.contains("甲") && why.contains("changed while it was moving"),
            "{why}"
        );
        assert_eq!(la.read("甲.md"), "from a\ntyped elsewhere\n");
        assert_eq!(entry_at(&mut a, "甲.md"), was);
        assert_eq!(lb.read("甲.md"), "from a\n");
        assert_ne!(entry_at(&mut b, "甲.md"), was);
        assert_eq!(moving_left(&la) + moving_left(&lb), 0);
    }

    /// A file another program makes at the old place while the originals are compared stays
    /// there, and the newer version goes back beside it.
    #[test]
    fn a_newer_version_goes_back_beside_a_file_made_at_the_old_place() {
        let (la, lb) = (Lib::new("back-a"), Lib::new("back-b"));
        put_file(&la, "甲.md", "from a\n");
        let (mut a, mut b) = (la.open(), lb.open());
        let was = entry_at(&mut a, "甲.md");
        let _ = b.list();
        let source = la.0.join("甲.md");
        let _meanwhile = Meanwhile::new(move |step| match step {
            "arrive" => assert!(append(&source, "typed elsewhere\n")),
            "compare" => assert!(make(&source, "made after\n")),
            _ => {}
        });
        assert!(over(&mut a, &mut b, &was, true).is_err());
        assert_eq!(la.read("甲.md"), "made after\n");
        assert_eq!(la.read("甲 (2).md"), "from a\ntyped elsewhere\n");
    }

    /// Another program adds a file to a folder after it was copied to another disk: the file and
    /// its folder stay where they were; what was copied whole has moved.
    #[test]
    fn a_file_added_to_a_folder_while_it_is_copied_is_not_lost() {
        let (la, lb) = (Lib::new("added-a"), Lib::new("added-b"));
        put_file(&la, "日/00.md", "x\n");
        put_file(&la, "日/内/01.md", "y\n");
        let (mut a, mut b) = (la.open(), lb.open());
        let folder = entry_at(&mut a, "日");
        let late = la.0.join("日/late.md");
        let _meanwhile = Meanwhile::at("arrive", move || {
            assert!(make(&late, "made meanwhile\n"));
        });
        let why = over(&mut a, &mut b, &folder, true).unwrap_err().to_string();
        assert!(why.contains("late"), "{why}");
        assert_eq!(la.read("日/late.md"), "made meanwhile\n");
        assert_eq!(entry_at(&mut a, "日"), folder);
        assert!(!la.0.join("日/00.md").exists() && !la.0.join("日/内").exists());
        assert_eq!(lb.read("日/00.md"), "x\n");
        assert_eq!(lb.read("日/内/01.md"), "y\n");
        assert_ne!(entry_at(&mut b, "日"), folder);
    }

    /// Another program writes into a note that moves, and into one that stays and links to it,
    /// before their links are rewritten: the words stay, and both links still follow.
    #[test]
    fn an_edit_made_before_the_links_are_rewritten_is_not_lost() {
        for other in [false, true] {
            let (la, lb) = (Lib::new("relink-a"), Lib::new("relink-b"));
            put_file(&la, "甲.md", "[留](留.md)\n");
            put_file(&la, "留.md", "[甲](甲.md)\n");
            let (mut a, mut b) = (la.open(), lb.open());
            let was = entry_at(&mut a, "甲.md");
            let _ = b.list();
            let (moving, staying) = (la.0.join("甲.md"), la.0.join("留.md"));
            let _meanwhile = Meanwhile::at("arrive", move || {
                assert!(append(&moving, "typed in the moved one\n"));
                assert!(append(&staying, "typed in the other\n"));
            });
            // (to another disk the newer note also stays where it was)
            let _ = over(&mut a, &mut b, &was, other);
            assert!(says(&la.0, "typed in the other"), "other disk {other}");
            assert!(
                says(&la.0, "typed in the moved one") || says(&lb.0, "typed in the moved one"),
                "other disk {other}"
            );
            if !other {
                let back = written(&la.0.join("留.md"), &lb.0);
                assert_eq!(
                    lb.read("甲.md"),
                    format!("[留]({back})\ntyped in the moved one\n")
                );
            }
        }
    }

    /// A page of the other folder that led to a note there before it arrived follows it.
    #[test]
    fn a_link_from_the_other_folder_follows_a_note_that_moves_to_it() {
        let (la, lb) = (Lib::new("toward-a"), Lib::new("toward-b"));
        put_file(&la, "内/甲.md", "words\n");
        put_file(
            &lb,
            "看.md",
            &format!("[甲]({})\n", written(&la.0.join("内/甲.md"), &lb.0)),
        );
        let (mut a, mut b) = (la.open(), lb.open());
        let was = entry_at(&mut a, "内/甲.md");
        let _ = b.list();
        over(&mut a, &mut b, &was, false).unwrap();
        assert_eq!(lb.read("看.md"), "[甲](甲.md)\n");
    }

    /// What a moved page already led to outside its own folder is still found from its new place.
    #[test]
    fn a_link_that_led_out_of_both_folders_still_does_after_a_move() {
        let (la, lb) = (Lib::new("outside-a"), Lib::new("outside-b"));
        let beside = la.0.parent().unwrap().join("shared.md");
        std::fs::write(&beside, "shared\n").unwrap();
        put_file(&la, "内/甲.md", "[s](../../shared.md)\n");
        let (mut a, mut b) = (la.open(), lb.open());
        let was = entry_at(&mut a, "内/甲.md");
        let _ = b.list();
        over(&mut a, &mut b, &was, false).unwrap();
        assert_eq!(
            lb.read("甲.md"),
            format!("[s]({})\n", written(&beside, &lb.0))
        );
    }

    /// A moved page's picture from its library's images is its own, though the other folder has
    /// another by that name.
    #[test]
    fn a_moved_page_keeps_its_picture_beside_a_namesake_in_the_other_folder() {
        let (la, lb) = (Lib::new("twin-a"), Lib::new("twin-b"));
        put_file(&la, ".assets/x.png", "mine");
        put_file(&lb, ".assets/x.png", "theirs");
        put_file(&la, "内/甲.md", "![p](.assets/x.png)\n");
        let (mut a, mut b) = (la.open(), lb.open());
        let was = entry_at(&mut a, "内/甲.md");
        let _ = b.list();
        over(&mut a, &mut b, &was, false).unwrap();
        let page = lb.read("甲.md");
        let (_, at) = page.trim_end().split_once("](").unwrap();
        assert_eq!(lb.read(at.strip_suffix(')').unwrap()), "mine", "{page}");
        assert_eq!(lb.read(".assets/x.png"), "theirs");
    }

    /// An `![[picture]]` is found where the page was, and goes along.
    #[test]
    fn a_moved_page_takes_the_picture_its_embed_names() {
        let (la, lb) = (Lib::new("embed-a"), Lib::new("embed-b"));
        put_file(&la, "内/图/pic.png", "png");
        put_file(&la, "内/页/甲.md", "![[pic.png]]\n");
        let (mut a, mut b) = (la.open(), lb.open());
        let was = entry_at(&mut a, "内/页/甲.md");
        let _ = b.list();
        over(&mut a, &mut b, &was, false).unwrap();
        assert_eq!(lb.read(".assets/pic.png"), "png", "{}", lb.read("甲.md"));
    }

    /// A page that stays behind because it changed leads to the pages that went.
    #[test]
    fn a_page_that_stayed_behind_leads_to_what_moved() {
        let (la, lb) = (Lib::new("left-a"), Lib::new("left-b"));
        put_file(&la, "日/甲.md", "[乙](乙.md)\n");
        put_file(&la, "日/乙.md", "b\n");
        let (mut a, mut b) = (la.open(), lb.open());
        let was = entry_at(&mut a, "日");
        let _ = b.list();
        let page = la.0.join("日/甲.md");
        let _meanwhile = Meanwhile::at("compare", {
            let token = la.0.join(".delu/library/leaving");
            move || {
                let token = std::fs::read_dir(&token).unwrap().next().unwrap().unwrap();
                assert!(append(&token.path().join("日/甲.md"), "typed\n"));
            }
        });
        assert!(over(&mut a, &mut b, &was, true).is_err());
        let to = written(&lb.0.join("日/乙.md"), page.parent().unwrap());
        assert_eq!(la.read("日/甲.md"), format!("[乙]({to})\ntyped\n"));
    }

    /// A folder that went but for one file that changed says so, not that nothing moved.
    #[test]
    fn a_folder_that_moved_but_for_one_file_says_which_stayed() {
        for also in [false, true] {
            let (la, lb) = (Lib::new("part-a"), Lib::new("part-b"));
            put_file(&la, "日/甲.md", "a\n");
            put_file(&la, "日/乙.md", "b\n");
            put_file(&la, "日/丙.md", "c\n");
            let (mut a, mut b) = (la.open(), lb.open());
            let was = entry_at(&mut a, "日");
            let _ = b.list();
            let out = la.0.join(".delu/library/leaving");
            let _meanwhile = Meanwhile::at("compare", move || {
                let token = std::fs::read_dir(&out).unwrap().next().unwrap().unwrap();
                assert!(append(&token.path().join("日/甲.md"), "typed\n"));
                if also {
                    assert!(append(&token.path().join("日/乙.md"), "typed\n"));
                }
            });
            let e = over(&mut a, &mut b, &was, true).unwrap_err();
            // What went is what the other folder lists under the id it had here.
            let went = e.downcast_ref::<MovedExcept>().unwrap().went();
            assert_eq!(went.len(), if also { 1 } else { 2 });
            let _ = b.list();
            assert!(went.iter().all(|k| b.path(k).fs_exists()));
            let said = e.to_string();
            let top = la.0.file_name().unwrap().to_string_lossy();
            let expected = if also {
                format!("Moved, except 2 files that changed while moving. They are still in {top}.")
            } else {
                format!("Moved, except “甲”: it changed while it was moving and is still in {top}.")
            };
            assert_eq!(said, expected);
        }
    }

    /// Runs `run` up to the `n`th step it takes (from 0), where the process dies. False: it got
    /// through every step.
    fn dies_at(n: usize, run: impl FnOnce()) -> bool {
        let mut at = 0;
        let _stop = Meanwhile::new(move |step| {
            assert!(at != n, "stopped before {step}");
            at += 1;
        });
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(run)).is_err()
    }

    #[test]
    fn a_move_beta_5_left_is_finished_after_the_update() {
        for same_disk in [true, false] {
            let (la, lb) = (Lib::new("update-a"), Lib::new("update-b"));
            put_file(&la, "甲.md", "mine\n");
            let (mut a, b) = (la.open(), lb.open());
            let p = entry_at(&mut a, "甲.md");
            a.keep_version(&p, "earlier words\n", true, true);
            a.set_pinned(&p, true).unwrap();
            let meta = entry(&mut a, &p).unwrap().meta;
            let target = b.top_dir.clone();
            drop((a, b));
            // Beta 5 wrote this and died: the file is over, nothing else is.
            crate::vfs::rename(la.0.join("甲.md"), lb.0.join("甲.md")).unwrap();
            let record = serde_json::json!({
                "token": "t", "target": target, "step": "arrived", "same_disk": same_disk,
                "files": [{ "id": p, "src_rel": "甲.md", "dst_rel": "甲.md", "meta": meta }],
            });
            put_file(&la, ".delu/move-journal.json", &record.to_string());
            let a = la.open();
            assert!(
                !a.warnings.iter().any(|w| w.contains("could not")),
                "{:?}",
                a.warnings
            );
            let mut b = lb.open();
            assert!(entry(&mut b, &p).unwrap().meta.pinned, "{same_disk}");
            assert_eq!(b.versions(&p).len(), 1, "{same_disk}");
            assert_eq!(records(&la), Vec::<PathBuf>::new());
        }
    }

    #[test]
    fn beta_5_leaves_a_move_record_alone() {
        let (la, lb) = (Lib::new("older-a"), Lib::new("older-b"));
        put_file(&la, "甲.md", "mine\n");
        let (mut a, mut b) = (la.open(), lb.open());
        let p = entry_at(&mut a, "甲.md");
        stopped_at("arrive", || {
            let _ = a.move_across(&mut b, &p, None, Place::Before(None));
        });
        // It looks only at `move-journal.json`. Its rules would finish this move and leave what is
        // under `leaving` there for good.
        assert!(!la.0.join(".delu/move-journal.json").fs_exists());
        assert_eq!(records(&la).len(), 1);
    }

    /// Every move and rename record `lib` holds, beta 5's included.
    fn records(lib: &Lib) -> Vec<PathBuf> {
        let mut found: Vec<PathBuf> = ["moves", "renames"]
            .iter()
            .flat_map(|d| {
                crate::vfs::read_dir(lib.0.join(".delu").join(d))
                    .into_iter()
                    .flatten()
            })
            .flatten()
            .map(|e| e.path())
            .collect();
        found.extend(Some(lib.0.join(".delu/move-journal.json")).filter(|p| p.fs_exists()));
        found
    }

    #[test]
    fn a_record_that_waits_is_never_written_over() {
        for other in [true, false] {
            let (la, lb, lc) = (
                Lib::new("waits-a"),
                Lib::new("waits-b"),
                Lib::new("waits-c"),
            );
            put_file(&la, "甲.md", "mine\n");
            put_file(&la, "乙.md", "also mine\n");
            let (mut a, mut b) = (la.open(), lb.open());
            let (p, q) = (entry_at(&mut a, "甲.md"), entry_at(&mut a, "乙.md"));
            a.keep_version(&p, "earlier words\n", true, true);
            a.set_pinned(&p, true).unwrap();
            let _ = b.list();
            // Stopped part way: on another disk with the originals set aside and not yet sorted.
            stopped_at(if other { "compare" } else { "history" }, || {
                let _ = over(&mut a, &mut b, &p, other);
            });
            OTHER_DISK.with(|o| o.set(false));
            drop((a, b));
            if other {
                // Another program had written to the original after it was copied.
                let aside = crate::vfs::read_dir(la.0.join(".delu/library/leaving"))
                    .unwrap()
                    .flatten()
                    .next()
                    .unwrap()
                    .path()
                    .join("甲.md");
                crate::vfs::write(&aside, "mine\nadded\n").unwrap();
            }
            // The disk goes, and a second note is moved meanwhile.
            let gone = lb.0.with_extension("gone");
            crate::vfs::rename(&lb.0, &gone).unwrap();
            let (mut a, mut c) = (la.open(), lc.open());
            over(&mut a, &mut c, &q, other).unwrap();
            drop((a, c));
            crate::vfs::rename(&gone, &lb.0).unwrap();
            let a = la.open();
            let mut b = lb.open();
            assert_eq!(lb.read("甲.md"), "mine\n", "{other}");
            let there = entry_at(&mut b, "甲.md");
            assert!(entry(&mut b, &there).unwrap().meta.pinned, "{other}");
            if other {
                // Changed after the copy: the words are back, with the note's id and History.
                assert_eq!(la.read("甲.md"), "mine\nadded\n");
                assert_eq!(a.versions(&p).len(), 1);
            } else {
                assert_eq!(there, p);
                assert_eq!(b.versions(&p).len(), 1);
                assert!(!la.0.join("甲.md").fs_exists());
            }
            assert_eq!(lc.read("乙.md"), "also mine\n");
            assert_eq!(records(&la), Vec::<PathBuf>::new(), "{other}");
        }
    }

    #[test]
    fn the_next_rename_does_not_write_over_one_that_was_stopped() {
        let la = Lib::new("two-renames");
        put_file(&la, "甲.md", "one\n");
        put_file(&la, "乙.md", "two\n");
        put_file(&la, "页.md", "[甲](甲.md) [乙](乙.md)\n");
        // Two windows; the one renaming dies before the links have followed.
        let (mut a, mut b) = (la.open(), la.open());
        let q = entry_at(&mut a, "乙.md");
        let p = entry_at(&mut b, "甲.md");
        stopped_at("relink", || {
            let _ = b.rename(&p, "丙");
        });
        drop(b);
        a.list();
        a.rename(&q, "丁").unwrap();
        drop(a);
        let _a = la.open();
        assert_eq!(dead_links(&la.0), Vec::<String>::new());
    }

    /// Runs `run` with the process dying before the step `at`.
    fn stopped_at(at: &'static str, run: impl FnOnce()) {
        let _stop = Meanwhile::at(at, || panic!("stopped"));
        assert!(
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(run)).is_err(),
            "no step {at}"
        );
    }

    fn kept(s: &Store, id: &str) -> Vec<String> {
        s.versions(id)
            .iter()
            .map(|v| s.version_text(id, &v.name).unwrap())
            .collect()
    }

    /// A move beside a namesake keeps both files: the one moved takes a free name and a new id,
    /// and its versions and the links to it follow. 撤销 gives the name and the id back.
    fn a_note_moves_beside_its_namesake(other_disk: bool) {
        OTHER_DISK.with(|o| o.set(other_disk));
        let (la, lb) = (Lib::new("beside-a"), Lib::new("beside-b"));
        put_file(&la, "甲.md", "from a\n");
        put_file(&la, "链.md", "see [甲](甲.md)\n");
        put_file(&lb, "甲.md", "from b\n");
        let (mut a, mut b) = (la.open(), lb.open());
        let was = entry_at(&mut a, "甲.md");
        assert_eq!(was, entry_at(&mut b, "甲.md"), "two folders, one id");
        let mut mentioning = doc("提到");
        mention(&mut mentioning, &was, "甲");
        let linking = a.create_from(&mentioning).unwrap();
        a.keep_version(&was, "a before\n", true, false);
        b.keep_version(&was, "b before\n", true, false);

        let moved = a
            .move_across(&mut b, &was, None, Place::Before(None))
            .unwrap();
        assert_ne!(moved.id(), was);
        assert_eq!(lb.read("甲.md"), "from b\n");
        assert_eq!(lb.read("甲 (2).md"), "from a\n");
        assert!(!la.0.join("甲.md").fs_exists());
        let mut fresh = lb.open();
        assert_eq!(entry_at(&mut fresh, "甲.md"), was);
        assert_eq!(entry_at(&mut fresh, "甲 (2).md"), moved.id());
        assert_eq!(kept(&fresh, moved.id()), ["a before\n"]);
        assert_eq!(kept(&fresh, &was), ["b before\n"]);
        assert_eq!(a.load(&linking).unwrap().doc_links()[0].target, moved.id());
        // The plain link is a path: it names the file where it is now.
        assert!(la.read("链.md").contains("甲%20"), "{}", la.read("链.md"));

        let back = b
            .move_across_as(&mut a, moved.id(), None, Place::Before(None), &moved.undo())
            .unwrap();
        assert_eq!(back.id(), was);
        assert_eq!(la.read("甲.md"), "from a\n");
        assert_eq!(lb.read("甲.md"), "from b\n");
        assert!(!lb.0.join("甲 (2).md").fs_exists());
        assert_eq!(entry_at(&mut la.open(), "甲.md"), was);
        assert_eq!(kept(&a, &was), ["a before\n"]);
        assert_eq!(kept(&b, &was), ["b before\n"]);
        assert_eq!(a.load(&linking).unwrap().doc_links()[0].target, was);

        let again = a
            .move_across_as(&mut b, &was, None, Place::Before(None), &moved.redo())
            .unwrap();
        assert_eq!(again, moved);
        OTHER_DISK.with(|o| o.set(false));
    }

    #[test]
    fn a_note_moves_beside_its_namesake_on_one_disk() {
        a_note_moves_beside_its_namesake(false);
    }

    #[test]
    fn a_note_moves_beside_its_namesake_on_another_disk() {
        a_note_moves_beside_its_namesake(true);
    }

    /// A folder beside its namesake: it and what has a namesake inside take new ids.
    #[test]
    fn a_folder_moves_beside_its_namesake() {
        let (la, lb) = (Lib::new("folders-a"), Lib::new("folders-b"));
        put_file(&la, "日/甲.md", "from a\n");
        put_file(&lb, "日/甲.md", "from b\n");
        let (mut a, mut b) = (la.open(), lb.open());
        let (folder, one) = (entry_at(&mut a, "日"), entry_at(&mut a, "日/甲.md"));
        let mut mentioning = doc("乙");
        mention(&mut mentioning, &one, "甲");
        let two = a.create_from_in(&mentioning, Some(&folder)).unwrap();
        let two_rel = a.list().into_iter().find(|e| e.id == two).unwrap().meta.rel;
        let theirs = entry_at(&mut b, "日/甲.md");
        let moved = a
            .move_across(&mut b, &folder, None, Place::Before(None))
            .unwrap();
        assert_eq!(lb.read("日/甲.md"), "from b\n");
        assert_eq!(lb.read("日 (2)/甲.md"), "from a\n");
        assert_eq!(moved.new_id(&two), two, "no namesake, so it keeps its id");
        let mut fresh = lb.open();
        assert_eq!(entry_at(&mut fresh, "日/甲.md"), theirs);
        assert_eq!(entry_at(&mut fresh, "日 (2)"), moved.id());
        assert_eq!(entry_at(&mut fresh, "日 (2)/甲.md"), moved.new_id(&one));
        let inside = fresh
            .list()
            .into_iter()
            .find(|e| e.meta.rel == "日 (2)/甲.md")
            .unwrap();
        assert_eq!(inside.meta.parent.as_deref(), Some(moved.id()));
        assert_eq!(
            fresh.load(&two).unwrap().doc_links()[0].target,
            moved.new_id(&one)
        );
        b.move_across_as(&mut a, moved.id(), None, Place::Before(None), &moved.undo())
            .unwrap();
        let mut back = la.open();
        assert_eq!(
            (
                entry_at(&mut back, "日"),
                entry_at(&mut back, "日/甲.md"),
                entry_at(&mut back, &two_rel)
            ),
            (folder, one.clone(), two.clone())
        );
        assert_eq!(back.load(&two).unwrap().doc_links()[0].target, one);
    }

    /// A stop at any step of a move beside a namesake leaves the note and its versions
    /// together, and the namesake as it was.
    #[test]
    fn a_move_beside_a_namesake_cut_short_keeps_both() {
        for other in [false, true] {
            for n in 0.. {
                let case = format!("other disk {other}, step {n}");
                let (la, lb) = (Lib::new("cut-a"), Lib::new("cut-b"));
                put_file(&la, "甲.md", "from a\n");
                put_file(&lb, "甲.md", "from b\n");
                let (mut a, mut b) = (la.open(), lb.open());
                let was = entry_at(&mut a, "甲.md");
                assert_eq!(was, entry_at(&mut b, "甲.md"));
                a.keep_version(&was, "a before\n", true, false);
                b.keep_version(&was, "b before\n", true, false);
                let died = dies_at(n, || {
                    let _ = over(&mut a, &mut b, &was, other);
                });
                OTHER_DISK.with(|o| o.set(false));
                if !died {
                    break;
                }
                drop((a, b));
                for _ in 0..2 {
                    let (mut a, mut b) = (la.open(), lb.open());
                    let _ = (a.list(), b.list());
                    assert_eq!(lb.read("甲.md"), "from b\n", "{case}");
                    assert_eq!(entry_at(&mut b, "甲.md"), was, "{case}");
                    assert_eq!(kept(&b, &was), ["b before\n"], "{case}");
                    if la.0.join("甲.md").fs_exists() {
                        assert_eq!(la.read("甲.md"), "from a\n", "{case}");
                        assert_eq!(entry_at(&mut a, "甲.md"), was, "{case}");
                        assert_eq!(kept(&a, &was), ["a before\n"], "{case}");
                        assert!(!lb.0.join("甲 (2).md").fs_exists(), "{case}");
                    } else {
                        assert_eq!(lb.read("甲 (2).md"), "from a\n", "{case}");
                        assert!(entry(&mut a, &was).is_none(), "{case}");
                        let new = entry_at(&mut b, "甲 (2).md");
                        assert_eq!(kept(&b, &new), ["a before\n"], "{case}");
                    }
                }
            }
        }
    }

    /// 撤销 of a move puts the links of the pages that stayed back as they were: with no
    /// namesake, and beside one.
    fn undo_puts_a_link_back(beside: bool) {
        let (la, lb) = (Lib::new("back-a"), Lib::new("back-b"));
        let linking = "see [甲](甲.md)\n";
        put_file(&la, "甲.md", "from a\n");
        put_file(&la, "链.md", linking);
        if beside {
            put_file(&lb, "甲.md", "from b\n");
        }
        let (mut a, mut b) = (la.open(), lb.open());
        let was = entry_at(&mut a, "甲.md");
        let _ = (a.list(), b.list());
        let moved = a
            .move_across(&mut b, &was, None, Place::Before(None))
            .unwrap();
        b.move_across_as(&mut a, moved.id(), None, Place::Before(None), &moved.undo())
            .unwrap();
        assert_eq!(la.read("链.md"), linking);
    }

    #[test]
    fn undo_of_a_move_puts_a_link_back() {
        undo_puts_a_link_back(false);
    }

    #[test]
    fn undo_of_a_move_beside_a_namesake_puts_a_link_back() {
        undo_puts_a_link_back(true);
    }

    /// 撤销 of a move gives back every byte of the moved page: its own links, and its picture
    /// when the other folder has another of the same name.
    fn undo_gives_back_the_page(page: &str, clash: bool) {
        let (la, lb) = (Lib::new("bytes-a"), Lib::new("bytes-b"));
        put_file(&la, "f.pdf", "pdf");
        put_file(&la, ".assets/p.png", "mine");
        put_file(&la, "甲.md", page);
        put_file(&lb, "甲.md", "from b\n");
        if clash {
            put_file(&lb, ".assets/p.png", "theirs");
        }
        let (mut a, mut b) = (la.open(), lb.open());
        let was = entry_at(&mut a, "甲.md");
        let _ = b.list();
        let moved = a
            .move_across(&mut b, &was, None, Place::Before(None))
            .unwrap();
        b.move_across_as(&mut a, moved.id(), None, Place::Before(None), &moved.undo())
            .unwrap();
        assert_eq!(la.read("甲.md"), page);
        // Nothing is copied back: the old folder has its own picture still.
        assert_eq!(std::fs::read_dir(la.0.join(".assets")).unwrap().count(), 1);
    }

    #[test]
    fn undo_of_a_move_keeps_how_a_link_was_written() {
        undo_gives_back_the_page("see [f](./f.pdf)\n", false);
    }

    #[test]
    fn undo_of_a_move_gives_the_picture_its_name_back() {
        undo_gives_back_the_page("![p](.assets/p.png)\n", true);
    }

    /// `[[…]]` links a move to another folder carries across are written as paths, in the pages
    /// that stay and in the page that moved, and only those; 撤销 gives them back.
    #[test]
    fn wiki_links_that_cross_are_written_as_paths_and_undo_gives_them_back() {
        let (la, lb) = (Lib::new("wiki-a"), Lib::new("wiki-b"));
        let linking = "[[Plan]], [[Plan|my words]], [[Plan#Next steps]], [[Nowhere]], ![[Plan]]\n\n\
                       | a |\n| - |\n| [[Plan\\|in a cell]] |\n\n`[[Plan]]`\n";
        let moved_page = "back to [[Notes]], and [[Plan]] itself\n";
        put_file(&la, "Plan.md", moved_page);
        put_file(&la, "Notes.md", linking);
        // Its `[[Plan]]` opens the Plan beside it, which stays.
        put_file(&la, "sub/Plan.md", "another\n");
        put_file(&la, "sub/Other.md", "[[Plan]]\n");
        let (mut a, mut b) = (la.open(), lb.open());
        let was = entry_at(&mut a, "Plan.md");
        let notes = entry_at(&mut a, "Notes.md");
        let mut held = a.load_for_edit(&notes, false).unwrap();
        let _ = b.list();
        let moved = a
            .move_across(&mut b, &was, None, Place::Before(None))
            .unwrap();
        let to_plan = crate::paths::portable(&lb.0.join("Plan.md"), &la.0).unwrap();
        let to_notes = crate::paths::portable(&la.0.join("Notes.md"), &lb.0).unwrap();
        assert_eq!(
            la.read("Notes.md"),
            linking
                .replacen("[[Plan]]", &format!("[Plan]({to_plan})"), 1)
                .replace("[[Plan|my words]]", &format!("[my words]({to_plan})"))
                .replace(
                    "[[Plan#Next steps]]",
                    &format!("[Plan#Next steps]({to_plan}#Next%20steps)")
                )
                .replace("[[Plan\\|in a cell]]", &format!("[in a cell]({to_plan})"))
        );
        assert_eq!(
            lb.read("Plan.md"),
            format!("back to [Notes]({to_notes}), and [[Plan]] itself\n")
        );
        assert_eq!(la.read("sub/Other.md"), "[[Plan]]\n");
        // An open editor holds the old links, follows them and saves the file as it is.
        let written = la.read("Notes.md");
        let open = a.follow_relinks(&notes).expect("nothing to follow");
        assert_eq!(open.url("delu-wiki:Plan|my words"), Some(to_plan));
        open.apply(&mut held);
        a.save_editor(&notes, &held).unwrap();
        assert_eq!(la.read("Notes.md"), written);
        b.move_across_as(&mut a, moved.id(), None, Place::Before(None), &moved.undo())
            .unwrap();
        assert_eq!(la.read("Notes.md"), linking);
        assert_eq!(la.read("Plan.md"), moved_page);
        // And follows them back.
        let open = a.follow_relinks(&notes).expect("nothing to follow back");
        open.apply(&mut held);
        a.save_editor(&notes, &held).unwrap();
        assert_eq!(la.read("Notes.md"), linking);
    }

    /// Once a move has written a `[[…]]` as an address, the page is still one that links there.
    #[test]
    fn a_link_a_move_wrote_as_an_address_still_counts_as_linking() {
        let (la, lb) = (Lib::new("linked-a"), Lib::new("linked-b"));
        put_file(&la, "Plan.md", "words\n");
        put_file(&la, "Notes.md", "see [[Plan]]\n");
        let (mut a, mut b) = (la.open(), lb.open());
        let was = entry_at(&mut a, "Plan.md");
        let notes = entry_at(&mut a, "Notes.md");
        let _ = b.list();
        over(&mut a, &mut b, &was, false).unwrap();
        let _ = a.list();
        assert_eq!(
            a.linking_pages("Plan", &lb.0.join("Plan.md")),
            [notes.as_str()]
        );
        assert!(a.linking_pages("Plan", &lb.0.join("Other.md")).is_empty());
    }

    /// A vault set not to update links keeps its `[[…]]` links when a note leaves the folder.
    #[test]
    fn a_vault_set_not_to_update_links_keeps_its_wiki_links() {
        let (la, lb) = (Lib::new("kept-a"), Lib::new("kept-b"));
        put_file(&la, ".obsidian/app.json", r#"{"alwaysUpdateLinks": false}"#);
        put_file(&la, "Plan.md", "words\n");
        put_file(&la, "Notes.md", "[[Plan]]\n");
        let (mut a, mut b) = (la.open(), lb.open());
        let was = entry_at(&mut a, "Plan.md");
        let _ = b.list();
        over(&mut a, &mut b, &was, false).unwrap();
        assert_eq!(la.read("Notes.md"), "[[Plan]]\n");
    }

    /// What has no ordinary link that does the same stays as written, byte for byte, after a move
    /// to another folder and after its Undo: `page` stays while the folder it names moves.
    fn a_move_leaves_as_written(page: &str) {
        let (la, lb) = (Lib::new("written-a"), Lib::new("written-b"));
        put_file(&la, "Dir/Plan.md", "words\n");
        put_file(&la, "Dir/pic.png", "picture");
        put_file(&la, "Dir/file.pdf", "pdf");
        put_file(&la, "Notes.md", page);
        let (mut a, mut b) = (la.open(), lb.open());
        let was = entry_at(&mut a, "Dir");
        let _ = b.list();
        let moved = a
            .move_across(&mut b, &was, None, Place::Before(None))
            .unwrap();
        assert_eq!(la.read("Notes.md"), page);
        b.move_across_as(&mut a, moved.id(), None, Place::Before(None), &moved.undo())
            .unwrap();
        assert_eq!(la.read("Notes.md"), page);
    }

    #[test]
    fn a_move_leaves_embeds_as_written() {
        a_move_leaves_as_written("![[Plan]]\n\n![[Plan#Part]] and ![[pic.png]]\n");
    }

    #[test]
    fn a_move_leaves_links_to_other_files_as_written() {
        a_move_leaves_as_written("[[file.pdf]] and [[pic.png|the picture]]\n");
    }

    #[test]
    fn a_move_leaves_front_matter_links_as_written() {
        a_move_leaves_as_written("---\nrelated: \"[[Plan]]\"\n---\n\nwords\n");
    }

    /// Links of a page that moves, as a person or another program writes them.
    const MOVED_LINKS: &[&str] = &[
        "see [f](./f.pdf)",
        "see [f](f.pdf)",
        "![p](.assets/p.png)",
        "a ![p](.assets/p.png) in a line",
        "![[p.png]]",
        "[留](<留.md>)",
        "[留](留.md \"titled\")",
        "[here](甲.md)",
        "[r][ref]\n\n[ref]: 留.md",
        "[[留]]",
        "[[留|that one]] and [[留#Part]]",
    ];

    /// Links of a page that stays.
    const STAYING_LINKS: &[&str] = &[
        "[甲](甲.md)",
        "[甲](./甲.md)",
        "[甲](%E7%94%B2.md)",
        "[甲](<甲.md>)",
        "[a][n]\n\n[n]: 甲.md",
        "[[甲]]",
        "[[甲|that one]] and [[甲#Part]]",
    ];

    proptest::proptest! {
        #![proptest_config(proptest::prelude::ProptestConfig::with_cases(48))]

        /// A move and its 撤销 leave every page its first bytes, whatever its links look like;
        /// words written in between stay, and every link then leads somewhere.
        #[test]
        fn a_move_and_its_undo_give_every_byte_back(
            moved_links in proptest::sample::subsequence(MOVED_LINKS.to_vec(), 1..=4),
            staying_links in proptest::sample::subsequence(STAYING_LINKS.to_vec(), 1..=3),
            other in proptest::prelude::any::<bool>(),
            namesake in proptest::prelude::any::<bool>(),
            clash in proptest::prelude::any::<bool>(),
            // None, a paragraph after or before the links of the page that stays, after the moved one's.
            edit in 0..4u8,
        ) {
            let (la, lb) = (Lib::new("prop-a"), Lib::new("prop-b"));
            let page = format!("{}\n", moved_links.join("\n\n"));
            let linking = format!("{}\n", staying_links.join("\n\n"));
            put_file(&la, "f.pdf", "pdf");
            put_file(&la, ".assets/p.png", "mine");
            put_file(&la, "留.md", "stays\n");
            put_file(&la, "甲.md", &page);
            put_file(&la, "链.md", &linking);
            put_file(&lb, "看.md", "nothing\n");
            if namesake {
                put_file(&lb, "甲.md", "from b\n");
            }
            if clash {
                put_file(&lb, ".assets/p.png", "theirs");
            }
            let (mut a, mut b) = (la.open(), lb.open());
            let was = entry_at(&mut a, "甲.md");
            let _ = (a.list(), b.list());
            OTHER_DISK.with(|o| o.set(other));
            let moved = a
                .move_across(&mut b, &was, None, Place::Before(None))
                .unwrap();
            let there = if namesake { "甲 (2).md" } else { "甲.md" };
            let append = |p: &Path| {
                let text = std::fs::read_to_string(p).unwrap();
                std::fs::write(p, format!("{text}\nmore words\n")).unwrap();
            };
            match edit {
                1 => append(&la.0.join("链.md")),
                2 => {
                    let p = la.0.join("链.md");
                    let text = std::fs::read_to_string(&p).unwrap();
                    std::fs::write(&p, format!("more words\n\n{text}")).unwrap();
                }
                3 => append(&lb.0.join(there)),
                _ => {}
            }
            b.move_across_as(&mut a, moved.id(), None, Place::Before(None), &moved.undo())
                .unwrap();
            OTHER_DISK.with(|o| o.set(false));
            let (page_now, linking_now) = (la.read("甲.md"), la.read("链.md"));
            match edit {
                1 => proptest::prop_assert_eq!(linking_now, format!("{linking}\nmore words\n")),
                2 => proptest::prop_assert!(linking_now.starts_with("more words\n"), "{}", linking_now),
                _ => proptest::prop_assert_eq!(linking_now, linking),
            }
            if edit == 3 {
                proptest::prop_assert_eq!(page_now, format!("{page}\nmore words\n"));
            } else {
                proptest::prop_assert_eq!(page_now, page);
            }
            proptest::prop_assert_eq!(dead_links(&la.0), Vec::<String>::new());
            proptest::prop_assert_eq!(std::fs::read_dir(la.0.join(".assets")).unwrap().count(), 1);
            if namesake {
                proptest::prop_assert_eq!(lb.read("甲.md"), "from b\n");
            }
        }
    }

    /// A folder copied whole has two notes of one `delu-id`, each with its own comments. A move
    /// of one beside the other and its 撤销 leave each log as it was.
    #[test]
    fn undo_beside_a_copy_gives_the_note_only_its_own_comments() {
        let (la, lb) = (Lib::new("copy-a"), Lib::new("copy-b"));
        let log = format!(".delu/annotations/{CARRY_ID}.jsonl");
        let mine = format!(
            "{}\n",
            carry_line("01M9XPQR080009Q59WX2PSCK4A", "hello world line")
        );
        let theirs = format!(
            "{}\n",
            carry_line("01M9XPQR080009Q59WX2PSCK4B", "hello world line")
        );
        for (l, events) in [(&la, &mine), (&lb, &theirs)] {
            put_file(l, "甲.md", &note_with_id("# 甲", "hello world line"));
            put_file(l, &log, events);
        }
        let (mut a, mut b) = (la.open(), lb.open());
        let was = entry_at(&mut a, "甲.md");
        let _ = b.list();
        let moved = a
            .move_across(&mut b, &was, None, Place::Before(None))
            .unwrap();
        b.move_across_as(&mut a, moved.id(), None, Place::Before(None), &moved.undo())
            .unwrap();
        assert_eq!(crate::vfs::read_to_string(log_path(&la)).unwrap(), mine);
        assert_eq!(crate::vfs::read_to_string(log_path(&lb)).unwrap(), theirs);
    }

    /// Two copies of one note have one `delu-id`: moved beside each other, their comments are
    /// not poured into one log when the old folder settles.
    #[test]
    fn a_settle_after_a_move_beside_a_copy_keeps_the_comments_apart() {
        let (la, lb) = (Lib::new("copys-a"), Lib::new("copys-b"));
        let log = format!(".delu/annotations/{CARRY_ID}.jsonl");
        let mine = format!(
            "{}\n",
            carry_line("01M9XPQR080009Q59WX2PSCK4A", "hello world line")
        );
        let theirs = format!(
            "{}\n",
            carry_line("01M9XPQR080009Q59WX2PSCK4B", "hello world line")
        );
        for (l, events) in [(&la, &mine), (&lb, &theirs)] {
            put_file(l, "甲.md", &note_with_id("# 甲", "hello world line"));
            put_file(l, &log, events);
        }
        let (mut a, mut b) = (la.open(), lb.open());
        let was = entry_at(&mut a, "甲.md");
        let _ = b.list();
        a.move_across(&mut b, &was, None, Place::Before(None))
            .unwrap();
        drop((a, b));
        let (mut a, b) = (la.open(), lb.open());
        let _ = a.list();
        a.settle_move_records();
        drop(b);
        assert_eq!(crate::vfs::read_to_string(log_path(&lb)).unwrap(), theirs);
    }

    /// The comments a library has of the note at `rel`, as its own log's event ids.
    fn comments_at(lib: &Lib, rel: &str) -> std::collections::BTreeSet<String> {
        let (homes, _) = scan_log_homes(&lib.0);
        let line = delu_md::identity_note_id(&lib.read(rel)).unwrap();
        let did = homes
            .iter()
            .find(|(_, h)| *h == rel)
            .map_or(line, |(did, _)| did.clone());
        let log = lib.0.join(format!(".delu/annotations/{did}.jsonl"));
        std::fs::read_to_string(log)
            .unwrap_or_default()
            .lines()
            .filter(|l| l.contains("\"created\""))
            .flat_map(raw_event_ids)
            .collect()
    }

    fn home_line(path: &str) -> String {
        format!(
            "{{\"v\":1,\"type\":\"home\",\"event_id\":\"HM{path}\",\"at\":1,\"path\":\"{path}\"}}\n"
        )
    }

    /// A copy moved beside another keeps its comments when it moves on to a free place, and
    /// every file keeps its bytes.
    #[test]
    fn a_copy_takes_its_own_comments_on() {
        let (la, lb, lc) = (Lib::new("on-a"), Lib::new("on-b"), Lib::new("on-c"));
        let text = note_with_id("# 甲", "hello world line");
        let log = format!(".delu/annotations/{CARRY_ID}.jsonl");
        for (l, ev) in [
            (&la, "01M9XPQR080009Q59WX2PSCK4A"),
            (&lb, "01M9XPQR080009Q59WX2PSCK4B"),
        ] {
            put_file(l, "甲.md", &text);
            put_file(
                l,
                &log,
                &format!("{}\n", carry_line(ev, "hello world line")),
            );
        }
        let (mut a, mut b, mut c) = (la.open(), lb.open(), lc.open());
        let was = entry_at(&mut a, "甲.md");
        let _ = (b.list(), c.list());
        let moved = a
            .move_across(&mut b, &was, None, Place::Before(None))
            .unwrap();
        assert_eq!(lb.read("甲 (2).md"), text, "no byte of the note changes");
        assert_eq!(
            comments_at(&lb, "甲 (2).md"),
            ["01M9XPQR080009Q59WX2PSCK4A".to_string()].into()
        );
        assert_eq!(
            comments_at(&lb, "甲.md"),
            ["01M9XPQR080009Q59WX2PSCK4B".to_string()].into()
        );
        b.move_across(&mut c, moved.id(), None, Place::Before(None))
            .unwrap();
        assert_eq!(
            comments_at(&lc, "甲 (2).md"),
            ["01M9XPQR080009Q59WX2PSCK4A".to_string()].into()
        );
    }

    /// Of two copies in one folder, the log's recorded home takes it along; the other moves
    /// without it.
    #[test]
    fn only_the_copy_at_the_logs_home_takes_it_along() {
        for at_home in [false, true] {
            let (la, lb) = (Lib::new("home-a"), Lib::new("home-b"));
            let log = format!(".delu/annotations/{CARRY_ID}.jsonl");
            put_file(&la, "甲.md", &note_with_id("# 甲", "hello world line"));
            put_file(&la, "乙.md", &note_with_id("# 甲", "hello world line"));
            let events = format!(
                "{}\n{}",
                carry_line("01M9XPQR080009Q59WX2PSCK4A", "hello world line"),
                home_line("甲.md")
            );
            put_file(&la, &log, &events);
            let (mut a, mut b) = (la.open(), lb.open());
            let rel = if at_home { "甲.md" } else { "乙.md" };
            let was = entry_at(&mut a, rel);
            let _ = b.list();
            a.move_across(&mut b, &was, None, Place::Before(None))
                .unwrap();
            assert_eq!(lb.0.join(&log).fs_exists(), at_home);
            assert_eq!(crate::vfs::read_to_string(log_path(&la)).unwrap(), events);
        }
    }

    /// A comment written in the old folder after the move reaches the copy's own log.
    #[test]
    fn a_late_comment_on_a_moved_copy_stays_off_the_others_log() {
        let (la, lb) = (Lib::new("late-a"), Lib::new("late-b"));
        let text = note_with_id("# 甲", "hello world line");
        let log = format!(".delu/annotations/{CARRY_ID}.jsonl");
        for (l, ev) in [
            (&la, "01M9XPQR080009Q59WX2PSCK4A"),
            (&lb, "01M9XPQR080009Q59WX2PSCK4B"),
        ] {
            put_file(l, "甲.md", &text);
            put_file(
                l,
                &log,
                &format!("{}\n", carry_line(ev, "hello world line")),
            );
        }
        let (mut a, mut b) = (la.open(), lb.open());
        let was = entry_at(&mut a, "甲.md");
        let _ = b.list();
        a.move_across(&mut b, &was, None, Place::Before(None))
            .unwrap();
        let theirs = crate::vfs::read_to_string(log_path(&lb)).unwrap();
        let late = carry_line("01M9XPQR080009Q59WX2PSCK4C", "hello world line");
        let old = crate::vfs::read_to_string(log_path(&la)).unwrap();
        std::fs::write(log_path(&la), format!("{old}{late}\n")).unwrap();
        a.settle_move_records();
        assert_eq!(crate::vfs::read_to_string(log_path(&lb)).unwrap(), theirs);
        assert_eq!(
            comments_at(&lb, "甲 (2).md"),
            [
                "01M9XPQR080009Q59WX2PSCK4A".to_string(),
                "01M9XPQR080009Q59WX2PSCK4C".to_string()
            ]
            .into()
        );
    }

    /// The first step after the files arrived.
    fn after_arrival(other: bool) -> &'static str {
        if other { "let go" } else { "history" }
    }

    /// Every file a person can see in `dir`, by path, with its text.
    fn seen(dir: &Path) -> std::collections::BTreeMap<PathBuf, String> {
        let mut out = std::collections::BTreeMap::new();
        for e in crate::vfs::read_dir(dir).into_iter().flatten().flatten() {
            if e.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            if e.path().fs_is_dir() {
                out.extend(seen(&e.path()));
            } else {
                out.insert(e.path(), crate::vfs::read_to_string(e.path()).unwrap());
            }
        }
        out
    }

    /// The plain links of the pages in `dir` that lead to no file.
    fn dead_links(dir: &Path) -> Vec<String> {
        let mut dead = vec![];
        for (page, text) in seen(dir) {
            for a in delu_md::addresses(&text) {
                let at = layout::link_target(page.parent().unwrap(), &a.url);
                if at.is_some_and(|p| !p.fs_exists()) {
                    dead.push(format!("{}: {}", page.display(), a.url));
                }
            }
        }
        dead
    }

    /// Recovery takes another program's file at the name the move picked for the note that never
    /// got there.
    #[test]
    fn a_stranger_at_the_free_name_never_takes_the_versions() {
        for other in [false, true] {
            let (la, lb) = (Lib::new("stranger-a"), Lib::new("stranger-b"));
            put_file(&la, "甲.md", "mine\n");
            let (mut a, mut b) = (la.open(), lb.open());
            let p = entry_at(&mut a, "甲.md");
            a.keep_version(&p, "earlier words\n", true, true);
            a.set_pinned(&p, true).unwrap();
            let _ = b.list();
            {
                let _stop = Meanwhile::at("arrive", || panic!("stopped"));
                let died = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    over(&mut a, &mut b, &p, other)
                }));
                OTHER_DISK.with(|o| o.set(false));
                assert!(died.is_err());
            }
            drop((a, b));
            put_file(&lb, "甲.md", "a stranger\n");
            for _ in 0..2 {
                let (mut a, mut b) = (la.open(), lb.open());
                assert_eq!(la.read("甲.md"), "mine\n", "other disk {other}");
                assert_eq!(lb.read("甲.md"), "a stranger\n", "other disk {other}");
                // The stranger does not take the note's pin or History (its id may be the same:
                // ids of files found on disk come from their paths).
                let theirs = entry_at(&mut b, "甲.md");
                let theirs = entry(&mut b, &theirs).unwrap();
                assert!(!theirs.meta.pinned, "other disk {other}: {theirs:?}");
                assert!(b.versions(&theirs.id).is_empty(), "other disk {other}");
                let mine = entry_at(&mut a, "甲.md");
                let mine = entry(&mut a, &mine).unwrap();
                assert!(mine.id == p && mine.meta.pinned, "other disk {other}");
                assert_eq!(a.versions(&p).len(), 1, "other disk {other}");
            }
        }
    }

    /// The process dies before any step of a move between folders: opened again, the note is whole
    /// in one of them with its History, no link is dead, and opening once more changes nothing.
    #[test]
    fn a_move_stopped_at_any_step_is_finished_or_taken_back() {
        for (other, folder) in [(false, false), (false, true), (true, false), (true, true)] {
            for n in 0.. {
                let case = format!("other disk {other}, folder {folder}, step {n}");
                let (la, lb) = (Lib::new("stop-a"), Lib::new("stop-b"));
                let rel = if folder { "日/甲.md" } else { "甲.md" };
                let up = if folder { "../" } else { "" };
                let text = format!("words of 甲\n\n[留]({up}留.md)\n");
                put_file(&la, rel, &text);
                put_file(&la, "留.md", &format!("[甲]({rel})\n"));
                put_file(
                    &lb,
                    "看.md",
                    &format!("[甲]({})\n", written(&la.0.join(rel), &lb.0)),
                );
                let (mut a, mut b) = (la.open(), lb.open());
                let note = entry_at(&mut a, rel);
                a.keep_version(&note, "earlier words\n", true, true);
                let was = entry_at(&mut a, if folder { "日" } else { rel });
                let _ = b.list();
                let died = dies_at(n, || {
                    let _ = over(&mut a, &mut b, &was, other);
                });
                OTHER_DISK.with(|o| o.set(false));
                if !died {
                    assert!(n > 6, "the move names its steps: {n}");
                    break;
                }
                drop((a, b));
                let mut first = None;
                for _ in 0..2 {
                    let (mut a, mut b) = (la.open(), lb.open());
                    let went = lb.0.join(rel).fs_exists() && !la.0.join(rel).fs_exists();
                    let (lib, store) = if went { (&lb, &mut b) } else { (&la, &mut a) };
                    assert!(lib.read(rel).starts_with("words of 甲\n"), "{case}");
                    let note = entry_at(store, rel);
                    assert!(!store.versions(&note).is_empty(), "{case}: History");
                    let _ = (a.list(), b.list());
                    assert_eq!(dead_links(&la.0), Vec::<String>::new(), "{case}");
                    assert_eq!(dead_links(&lb.0), Vec::<String>::new(), "{case}");
                    let now = (seen(&la.0), seen(&lb.0));
                    assert_eq!(*first.get_or_insert_with(|| now.clone()), now, "{case}");
                }
            }
        }
    }

    /// The same for a rename inside a folder: a note, a folder, and a folder's own page, which
    /// moves twice. What is linked stays linked.
    #[test]
    fn a_rename_stopped_at_any_step_is_finished_or_taken_back() {
        for what in ["note", "folder", "folder page"] {
            for n in 0.. {
                let case = format!("{what}, step {n}");
                let lib = Lib::new("stop-rename");
                crate::vfs::create_dir_all(&lib.0).unwrap();
                let mut s = lib.open();
                let id = match what {
                    "note" => {
                        put_file(&lib, "Plan.md", "words\n\n[out](Out.md)\n");
                        put_file(&lib, "Out.md", "[plan](Plan.md)\n");
                        entry_at(&mut s, "Plan.md")
                    }
                    "folder" => {
                        put_file(&lib, "Plan/Child.md", "words\n\n[out](../Out.md)\n");
                        put_file(&lib, "Out.md", "[c](Plan/Child.md)\n");
                        entry_at(&mut s, "Plan")
                    }
                    _ => {
                        let plan = s.create_from(&doc("Plan")).unwrap();
                        s.create_child(&plan, &doc("Child"), true).unwrap();
                        put_file(&lib, "Plan/Child.md", "words\n\n[out](../Out.md)\n");
                        put_file(&lib, "Out.md", "[c](Plan/Child.md) [p](Plan/Plan.xml)\n");
                        let _ = s.list();
                        plan
                    }
                };
                let _ = s.list();
                let died = dies_at(n, || {
                    s.rename(&id, "Road").unwrap();
                });
                if !died {
                    assert!(n > 2, "the rename names its steps: {n}");
                    break;
                }
                drop(s);
                let mut first = None;
                for _ in 0..2 {
                    let mut s = lib.open();
                    let _ = s.list();
                    assert!(says(&lib.0, "words"), "{case}");
                    assert_eq!(dead_links(&lib.0), Vec::<String>::new(), "{case}");
                    let now = seen(&lib.0);
                    assert_eq!(*first.get_or_insert_with(|| now.clone()), now, "{case}");
                }
            }
        }
    }

    /// `path` as a file in folder `from` writes it.
    fn written(path: &Path, from: &Path) -> String {
        crate::paths::portable(path, from).unwrap()
    }

    /// At every step of a move, another program adds to the note and to its folder: the words are
    /// in one of the two folders afterwards.
    #[test]
    fn another_program_at_any_step_of_a_move_across_loses_no_words() {
        for (other, folder) in [(false, false), (false, true), (true, false), (true, true)] {
            let mut n = 0;
            loop {
                let (la, lb) = (Lib::new("steps-a"), Lib::new("steps-b"));
                let rel = if folder { "日/甲.md" } else { "甲.md" };
                let up = if folder { "../" } else { "" };
                put_file(&la, rel, &format!("from a\n\n[留]({up}留.md)\n"));
                put_file(&la, "留.md", &format!("[甲]({rel})\n"));
                let linking = la.0.join("留.md");
                let (mut a, mut b) = (la.open(), lb.open());
                let was = entry_at(&mut a, if folder { "日" } else { rel });
                let _ = b.list();
                let (source, late) = (la.0.join(rel), la.0.join("日/late.md"));
                let wrote = std::rc::Rc::new(std::cell::Cell::new(None));
                let seen = wrote.clone();
                let mut at = 0;
                let _meanwhile = Meanwhile::new(move |_| {
                    if at == n {
                        let edited = append(&source, "typed elsewhere\n");
                        let added = folder && make(&late, "made meanwhile\n");
                        let linked = append(&linking, "typed beside\n");
                        seen.set(Some((edited, added, linked)));
                    }
                    at += 1;
                });
                let moved = over(&mut a, &mut b, &was, other);
                let Some((edited, added, linked)) = wrote.get() else {
                    break;
                };
                for (wrote, text) in [
                    (edited, "typed elsewhere"),
                    (added, "made meanwhile"),
                    (linked, "typed beside"),
                ] {
                    assert!(
                        !wrote || says(&la.0, text) || says(&lb.0, text),
                        "other disk {other}, folder {folder}, step {n}: {text}; {moved:?}"
                    );
                }
                assert!(says(&la.0, "from a") || says(&lb.0, "from a"));
                n += 1;
            }
            assert!(n >= 6, "the hook stopped at {n} steps");
        }
    }

    /// The folder a page moved out of to another top-level folder, left empty, still shows.
    #[test]
    fn the_folder_left_empty_stays() {
        let (la, lb) = (Lib::new("left-a"), Lib::new("left-b"));
        let (mut a, mut b) = (la.open(), lb.open());
        crate::vfs::create_dir_all(la.0.join("夹")).unwrap();
        crate::vfs::write(la.0.join("夹/甲.md"), "# 甲\n").unwrap();
        let p = a
            .list()
            .into_iter()
            .find(|e| e.meta.rel == "夹/甲.md")
            .unwrap()
            .id;
        a.move_across(&mut b, &p, None, Place::Before(None))
            .unwrap();
        assert!(
            la.open()
                .list()
                .iter()
                .any(|e| e.meta.rel == "夹" && e.meta.folder.is_some())
        );
    }

    /// A folder with a page and a folder in it, from one top-level folder to the top of
    /// another: the files go, the ids and what the index says stay, pictures come along,
    /// and mentions across the edge keep finding their pages (by id).
    fn a_folder_moves(other_disk: bool) {
        OTHER_DISK.with(|o| o.set(other_disk));
        let (la, lb) = (Lib::new("a"), Lib::new("b"));
        let (mut a, mut b) = (la.open(), lb.open());
        let stay = a.create_from(&doc("留下")).unwrap();
        let f = a.create_folder("项目", None).unwrap();
        let g = a.create_folder("子", Some(&f)).unwrap();
        let pic = Store::assets_in(a.top_dir()).join("pic.png");
        crate::vfs::create_dir_all(pic.parent().unwrap()).unwrap();
        crate::vfs::write(&pic, b"png").unwrap();
        let mut d1 = doc("甲");
        picture(&mut d1, &pic);
        let p1 = a.create_from_in(&d1, Some(&f)).unwrap();
        let mut d2 = doc("乙");
        mention(&mut d2, &p1, "甲");
        mention(&mut d2, &stay, "留下");
        let p2 = a.create_from_in(&d2, Some(&g)).unwrap();
        let mut s = doc("留下");
        mention(&mut s, &p1, "甲");
        a.save(&stay, &s).unwrap();
        a.set_pinned(&p1, true).unwrap();
        a.set_width(&p2, PageWidth::Wide).unwrap();
        crate::versions::snapshot(&a.history_base(), &p1, "xml", "old", 1, 10, false).unwrap();
        let created = entry(&mut a, &p1).unwrap().meta.created;
        a.list();
        b.list();

        a.move_across(&mut b, &f, None, Place::Before(None))
            .unwrap();
        assert!(lb.0.join("项目/甲.xml").fs_is_file() && lb.0.join("项目/子/乙.xml").fs_is_file());
        assert!(!la.0.join("项目").fs_exists());
        assert_eq!(moving_left(&la) + moving_left(&lb), 0);
        // Read again from the disk: each library as the move left it.
        let (mut a, mut b) = (la.open(), lb.open());
        assert!(
            entry(&mut a, &p1).is_none()
                && entry(&mut a, &f).is_none()
                && entry(&mut a, &p2).is_none()
        );
        let e1 = entry(&mut b, &p1).unwrap();
        assert!(
            e1.meta.pinned && e1.meta.created == created,
            "the index's fields come along"
        );
        assert!(entry(&mut b, &p2).unwrap().meta.width == PageWidth::Wide);
        assert_eq!(
            entry(&mut b, &p2).unwrap().meta.parent.as_deref(),
            Some(g.as_str())
        );
        // The picture is the target's own now; the source keeps its copy (other pages may use it).
        assert!(lb.read("项目/甲.xml").contains("src=\".assets/pic.png\""));
        assert!(lb.0.join(".assets/pic.png").fs_is_file() && pic.fs_is_file());
        // Mentions inside the moved folder stay paths; across top-level folders they are ids.
        let t2 = lb.read("项目/子/乙.xml");
        assert!(
            t2.contains("href=\"../甲.xml\"") && t2.contains(&format!("doc-id=\"{stay}\"")),
            "{t2}"
        );
        assert!(la.read("留下.xml").contains(&format!("doc-id=\"{p1}\"")));
        let links: Vec<String> = entry(&mut b, &p2)
            .unwrap()
            .links
            .iter()
            .map(|l| l.target.clone())
            .collect();
        assert!(links.contains(&p1) && links.contains(&stay));
        assert_eq!(b.load(&p2).unwrap().doc_links().len(), 2);
        // 版本历史 follows by id.
        assert_eq!(b.versions(&p1).len(), 1);
        assert!(a.versions(&p1).is_empty());
        OTHER_DISK.with(|o| o.set(false));
    }

    #[test]
    fn a_folder_moves_with_all_it_holds() {
        a_folder_moves(false)
    }

    #[test]
    fn on_another_disk_it_is_copied_then_removed() {
        a_folder_moves(true)
    }

    #[test]
    fn a_taken_name_is_numbered_and_the_place_is_kept() {
        let (la, lb) = (Lib::new("a"), Lib::new("b"));
        let (mut a, mut b) = (la.open(), lb.open());
        let f = a.create_folder("资料", None).unwrap();
        let p = a.create_from(&doc("笔记")).unwrap();
        let into = b.create_folder("收件", None).unwrap();
        b.create_folder("资料", Some(&into)).unwrap();
        let first = b.create_from_in(&doc("笔记"), Some(&into)).unwrap();
        let last = b.create_from_in(&doc("别的"), Some(&into)).unwrap();
        a.move_across(&mut b, &f, Some(&into), Place::Before(None))
            .unwrap();
        a.move_across(&mut b, &p, Some(&into), Place::Before(Some(last.clone())))
            .unwrap();
        assert!(
            lb.0.join("收件/资料 (2)").fs_is_dir() && lb.0.join("收件/笔记 (2).xml").fs_is_file()
        );
        let mut b = lb.open();
        let list = b.list();
        let mut kids: Vec<&Entry> = list
            .iter()
            .filter(|e| e.meta.parent.as_deref() == Some(into.as_str()))
            .collect();
        kids.sort_by_key(|e| e.meta.place());
        let order: Vec<&str> = kids.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(
            order.iter().position(|k| *k == p).unwrap() + 1,
            order.iter().position(|k| *k == last).unwrap(),
            "before the anchor: {order:?}"
        );
        assert!(order.contains(&first.as_str()));
        // Into itself is the target's business: only folders of the target are folders there.
        assert!(
            a.move_across(&mut b, &f, Some(&f), Place::Before(None))
                .is_err()
        );
    }

    /// 撤销: the move back, to the folder and numbers it had.
    #[test]
    fn moving_back_restores_the_place() {
        let (la, lb) = (Lib::new("a"), Lib::new("b"));
        let (mut a, mut b) = (la.open(), lb.open());
        let f = a.create_folder("夹", None).unwrap();
        let p = a.create_from_in(&doc("页"), Some(&f)).unwrap();
        a.create_from_in(&doc("另一页"), Some(&f)).unwrap();
        let was = entry(&mut a, &p).unwrap().meta;
        let journal = b.track_file_changes();
        a.move_across(&mut b, &p, None, Place::Before(None))
            .unwrap();
        let changes = journal.take();
        assert_eq!(changes.len(), 1);
        assert_eq!(
            changes[0].before.as_ref().unwrap().parent.as_deref(),
            Some(f.as_str())
        );
        b.move_across(&mut a, &p, Some(&f), Place::At(was.order, was.top_order))
            .unwrap();
        let back = entry(&mut la.open(), &p).unwrap().meta;
        assert_eq!(
            (back.parent, back.order, back.top_order, back.created),
            (was.parent, was.order, was.top_order, was.created)
        );
        assert!(la.0.join("夹/页.xml").fs_is_file() && !lb.0.join("页.xml").fs_exists());
        assert!(entry(&mut lb.open(), &p).is_none());
    }

    /// A page with the same place number in both folders has still moved: without a record of it
    /// there would be nothing to undo.
    #[test]
    fn a_move_to_the_same_place_number_is_recorded() {
        let (la, lb) = (Lib::new("a"), Lib::new("b"));
        put_file(&la, "One.md", "one\n");
        let (mut a, mut b) = (la.open(), lb.open());
        let one = entry_at(&mut a, "One.md");
        a.move_in_tree(&one, None, None).unwrap();
        let journal = b.track_file_changes();
        a.move_across(&mut b, &one, None, Place::Before(None))
            .unwrap();
        let changes = journal.take();
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].id, one);
        assert_eq!(changes[0].before, changes[0].after, "the same number");
    }

    /// A step that fails leaves both libraries as they were.
    #[test]
    fn a_failed_move_changes_nothing() {
        let (la, lb) = (Lib::new("a"), Lib::new("b"));
        let (mut a, mut b) = (la.open(), lb.open());
        let f = a.create_folder("夹", None).unwrap();
        let p = a.create_from_in(&doc("页"), Some(&f)).unwrap();
        a.set_pinned(&p, true).unwrap();
        for other in [false, true] {
            OTHER_DISK.with(|o| o.set(other));
            {
                // Another program takes the name just before the files arrive.
                let taken = lb.0.join("夹");
                let _meanwhile = Meanwhile::at("arrive", move || assert!(make(&taken, "taken")));
                assert!(
                    a.move_across(&mut b, &f, None, Place::Before(None))
                        .is_err()
                );
            }
            OTHER_DISK.with(|o| o.set(false));
            assert_eq!(lb.read("夹"), "taken");
            crate::vfs::remove_file(lb.0.join("夹")).unwrap();
            assert!(la.0.join("夹/页.xml").fs_is_file());
            assert_eq!(moving_left(&lb), 0);
            assert!(entry(&mut la.open(), &p).unwrap().meta.pinned);
            assert!(entry(&mut lb.open(), &p).is_none() && entry(&mut b, &p).is_none());
            assert!(entry(&mut a, &p).is_some());
        }
        // And it goes the next time.
        a.move_across(&mut b, &f, None, Place::Before(None))
            .unwrap();
        assert!(entry(&mut lb.open(), &p).unwrap().meta.pinned);
    }

    /// The process dies midway: opened again, the page is in one library or the other,
    /// whole, and what the move left in `.delu/library/moving/` goes with the next one.
    #[test]
    fn a_move_cut_short_leaves_both_libraries_whole() {
        for (step, other) in [
            (1, false),
            (1, true),
            (2, false),
            (2, true),
            (3, false),
            (3, true),
        ] {
            let (la, lb) = (Lib::new("a"), Lib::new("b"));
            let (mut a, mut b) = (la.open(), lb.open());
            let f = a.create_folder("夹", None).unwrap();
            let p = a.create_from_in(&doc("页"), Some(&f)).unwrap();
            a.set_pinned(&p, true).unwrap();
            OTHER_DISK.with(|o| o.set(other));
            let at = match step {
                1 => "arrive",
                2 => after_arrival(other),
                _ => "done",
            };
            stopped_at(at, || {
                let _ = a.move_across(&mut b, &f, None, Place::Before(None));
            });
            OTHER_DISK.with(|o| o.set(false));
            drop((a, b));
            let (mut a, mut b) = (la.open(), lb.open());
            let (in_a, in_b) = (entry(&mut a, &p), entry(&mut b, &p));
            match step {
                // Before the files arrived: still where it was, and nowhere else.
                1 => {
                    assert!(in_a.unwrap().meta.pinned && in_b.is_none());
                    assert!(!lb.0.join("夹").fs_exists());
                }
                // After arrival the journal finishes the move at the next
                // open, on either disk: in the target only, nowhere else.
                _ => {
                    assert!(in_b.unwrap().meta.pinned);
                    assert!(in_a.is_none(), "the journal finished it: source entry gone");
                }
            }
            assert!(lb.0.join("夹/页.xml").fs_is_file() == (step >= 2));
            assert_eq!(records(&la), Vec::<PathBuf>::new());
            // The next move clears what this one left.
            let q = a.create_from(&doc("又一页")).unwrap();
            a.move_across(&mut b, &q, None, Place::Before(None))
                .unwrap();
            assert_eq!(moving_left(&la) + moving_left(&lb), 0);
        }
    }

    /// A Markdown page links to files by path from itself: those that leave the moved
    /// folder are written as paths from where it is now.
    #[test]
    fn markdown_links_out_of_the_folder_follow() {
        let (la, lb) = (Lib::new("a"), Lib::new("b"));
        crate::vfs::create_dir_all(la.0.join("夹")).unwrap();
        crate::vfs::write(la.0.join("别处.md"), "# 别处\n").unwrap();
        crate::vfs::write(
            la.0.join("夹/页.md"),
            "# 页\n\n[别处](../别处.md) 和 [旁边](旁边.md) 和 [另一个](../另%20一个.md#尾)\n",
        )
        .unwrap();
        crate::vfs::write(la.0.join("另 一个.md"), "# 另一个\n").unwrap();
        crate::vfs::write(la.0.join("夹/旁边.md"), "# 旁边\n").unwrap();
        let (mut a, mut b) = (la.open(), lb.open());
        let f = a
            .list()
            .into_iter()
            .find(|e| e.meta.folder.is_some())
            .unwrap()
            .id;
        a.move_across(&mut b, &f, None, Place::Before(None))
            .unwrap();
        let text = lb.read("夹/页.md");
        let back = crate::paths::resolve(
            text.split("[别处](")
                .nth(1)
                .unwrap()
                .split(')')
                .next()
                .unwrap(),
            &lb.0.join("夹"),
        );
        assert_eq!(
            back.fs_canonicalize().unwrap(),
            la.0.join("别处.md").fs_canonicalize().unwrap(),
            "{text}"
        );
        assert!(text.contains("[旁边](旁边.md)"));
        let other = text
            .split("[另一个](")
            .nth(1)
            .unwrap()
            .split(')')
            .next()
            .unwrap();
        assert!(
            other.ends_with("/%E5%8F%A6%20%E4%B8%80%E4%B8%AA.md#尾")
                || other.ends_with("/另%20一个.md#尾"),
            "{text}"
        );
    }

    fn entry_at(s: &mut Store, rel: &str) -> String {
        s.list()
            .into_iter()
            .find(|e| e.meta.rel == rel)
            .unwrap_or_else(|| panic!("no entry at {rel}"))
            .id
    }

    fn log_path(lib: &Lib) -> PathBuf {
        lib.0
            .join(".delu/annotations")
            .join(format!("{CARRY_ID}.jsonl"))
    }

    /// A note with comments moved to another top-level folder keeps its log, its
    /// pending reads and its check-done mark; the old top's copies go only after
    /// the move landed and no other carrier keeps the id there.
    #[test]
    fn move_across_carries_annotations_pending_and_marks() {
        let (la, lb) = (Lib::new("carry-a"), Lib::new("carry-b"));
        let (mut a, mut b) = (la.open(), lb.open());
        put_file(&la, "甲.md", &note_with_id("# 甲", "hello world line"));
        put_file(
            &la,
            &format!(".delu/annotations/{CARRY_ID}.jsonl"),
            &format!(
                "{}\n",
                carry_line("01M9XPQR080009Q59WX2PSCK4A", "hello world line")
            ),
        );
        put_file(&la, &format!(".delu/pending/{CARRY_ID}.txt"), "read1\n");
        put_file(&la, &format!(".delu/repairs/front-quotes/{CARRY_ID}"), "1");
        let p = entry_at(&mut a, "甲.md");
        a.move_across(&mut b, &p, None, Place::Before(None))
            .unwrap();
        let moved_log = crate::vfs::read_to_string(log_path(&lb)).unwrap();
        assert!(
            moved_log.contains("01M9XPQR080009Q59WX2PSCK4A"),
            "{moved_log}"
        );
        assert_eq!(
            crate::vfs::read_to_string(lb.0.join(format!(".delu/pending/{CARRY_ID}.txt"))).unwrap(),
            "read1\n"
        );
        assert!(
            lb.0.join(format!(".delu/repairs/front-quotes/{CARRY_ID}"))
                .fs_exists()
        );
        assert!(lb.read("甲.md").contains(&format!("delu-id: {CARRY_ID}")));
        // The move never deletes: the source log stays until a later open
        // settles and clears it.
        assert!(log_path(&la).fs_exists(), "source log stays after the move");
        drop((a, b));
        let mut a = la.open();
        a.settle_move_records();
        assert!(!log_path(&la).fs_exists(), "cleared at the next settle");
    }

    /// Half-typed replies go where their note goes, and the latest word wins:
    /// a copy left behind by the first move never brings a sent reply back.
    #[test]
    fn move_across_takes_the_reply_drafts_and_never_brings_an_old_one_back() {
        let (la, lb) = (Lib::new("carryd-a"), Lib::new("carryd-b"));
        let (mut a, mut b) = (la.open(), lb.open());
        put_file(&la, "甲.md", &note_with_id("# 甲", "hello world line"));
        put_file(
            &la,
            &format!(".delu/annotations/{CARRY_ID}.jsonl"),
            &format!(
                "{}\n",
                carry_line("01M9XPQR080009Q59WX2PSCK4A", "hello world line")
            ),
        );
        let rel = format!(".delu/drafts/{CARRY_ID}.json");
        put_file(&la, &rel, r#"{"c":"half typed"}"#);
        let p = entry_at(&mut a, "甲.md");
        a.move_across(&mut b, &p, None, Place::Before(None))
            .unwrap();
        assert_eq!(
            crate::vfs::read_to_string(lb.0.join(&rel)).unwrap(),
            r#"{"c":"half typed"}"#
        );
        // Sent over there, so its file is gone; then the note comes home.
        crate::vfs::remove_file(lb.0.join(&rel)).unwrap();
        let p = entry_at(&mut b, "甲.md");
        b.move_across(&mut a, &p, None, Place::Before(None))
            .unwrap();
        assert!(!la.0.join(&rel).fs_exists(), "the sent reply stays sent");
    }

    /// A folder move carries each annotated page inside it.
    #[test]
    fn move_across_folder_carries_child_logs() {
        let (la, lb) = (Lib::new("carryf-a"), Lib::new("carryf-b"));
        let (mut a, mut b) = (la.open(), lb.open());
        put_file(&la, "夹/甲.md", &note_with_id("# 甲", "hello world line"));
        put_file(
            &la,
            &format!(".delu/annotations/{CARRY_ID}.jsonl"),
            &format!(
                "{}\n",
                carry_line("01M9XPQR080009Q59WX2PSCK4A", "hello world line")
            ),
        );
        let f = entry_at(&mut a, "夹");
        a.move_across(&mut b, &f, None, Place::Before(None))
            .unwrap();
        assert!(
            crate::vfs::read_to_string(log_path(&lb))
                .unwrap()
                .contains("01M9XPQR080009Q59WX2PSCK4A")
        );
        assert!(log_path(&la).fs_exists(), "the source log stays");
        drop((a, b));
        let mut a = la.open();
        a.settle_move_records();
        assert!(!log_path(&la).fs_exists(), "and clears at the next settle");
    }

    /// The id already lives in the new top on another note: that note and its log
    /// are untouched, and the source log stays (the home rule settles it later).
    #[test]
    fn move_across_id_in_target_leaves_target_untouched() {
        let (la, lb) = (Lib::new("carryc-a"), Lib::new("carryc-b"));
        let (mut a, mut b) = (la.open(), lb.open());
        put_file(&la, "甲.md", &note_with_id("# 甲", "hello world line"));
        put_file(
            &la,
            &format!(".delu/annotations/{CARRY_ID}.jsonl"),
            &format!(
                "{}\n",
                carry_line("01M9XPQR080009Q59WX2PSCK4A", "hello world line")
            ),
        );
        put_file(&lb, "乙.md", &note_with_id("# 乙", "other text here"));
        let theirs = format!(
            "{}\n",
            carry_line("01M9XPQR080009Q59WX2PSCK4B", "other text here")
        );
        put_file(&lb, &format!(".delu/annotations/{CARRY_ID}.jsonl"), &theirs);
        let _ = a.list();
        let _ = b.list();
        let p = entry_at(&mut a, "甲.md");
        a.move_across(&mut b, &p, None, Place::Before(None))
            .unwrap();
        assert_eq!(crate::vfs::read_to_string(log_path(&lb)).unwrap(), theirs);
        assert!(lb.read("乙.md").contains("other text here"));
        assert!(
            log_path(&la).fs_exists(),
            "source log stays when the target kept its own"
        );
    }

    /// The carry cannot be written (what stands at the log's path is a folder):
    /// the move stops with the note and both tops unchanged.
    #[test]
    fn move_across_carry_failure_stops_the_move() {
        let (la, lb) = (Lib::new("carryx-a"), Lib::new("carryx-b"));
        let (mut a, mut b) = (la.open(), lb.open());
        put_file(&la, "甲.md", &note_with_id("# 甲", "hello world line"));
        put_file(
            &la,
            &format!(".delu/annotations/{CARRY_ID}.jsonl"),
            &format!(
                "{}\n",
                carry_line("01M9XPQR080009Q59WX2PSCK4A", "hello world line")
            ),
        );
        crate::vfs::create_dir_all(log_path(&lb)).unwrap();
        let p = entry_at(&mut a, "甲.md");
        let r = a.move_across(&mut b, &p, None, Place::Before(None));
        assert!(
            r.is_err(),
            "move must stop when the comments cannot be carried"
        );
        assert!(la.0.join("甲.md").fs_exists(), "note still in the source");
        assert!(log_path(&la).fs_exists(), "source log intact");
        assert!(
            !lb.0.join("甲.md").fs_exists(),
            "nothing arrived in the target"
        );
        assert!(!entry_at(&mut a, "甲.md").is_empty());
    }

    /// A note in a locked folder is refused by that folder's name, and both tops are unchanged.
    #[cfg(unix)]
    #[test]
    fn move_across_out_of_a_locked_folder_names_it() {
        use std::os::unix::fs::PermissionsExt;
        let (la, lb) = (Lib::new("locked-a"), Lib::new("locked-b"));
        let (mut a, mut b) = (la.open(), lb.open());
        put_file(&la, "Held/甲.md", "# 甲\n");
        let _ = a.list();
        let p = entry_at(&mut a, "Held/甲.md");
        let dir = la.0.join("Held");
        let mode = |m| std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(m)).unwrap();
        mode(0o555);
        let r = a.move_across(&mut b, &p, None, Place::Before(None));
        mode(0o755);
        assert_eq!(
            r.unwrap_err().to_string(),
            "The folder Held can't be changed."
        );
        assert_eq!(la.read("Held/甲.md"), "# 甲\n");
        assert!(!lb.0.join("甲.md").fs_exists(), "nothing arrived");
    }

    /// Undo side: moving back across carries the log home again.
    #[test]
    fn move_across_and_back_keeps_comments() {
        let (la, lb) = (Lib::new("carryu-a"), Lib::new("carryu-b"));
        let (mut a, mut b) = (la.open(), lb.open());
        put_file(&la, "甲.md", &note_with_id("# 甲", "hello world line"));
        put_file(
            &la,
            &format!(".delu/annotations/{CARRY_ID}.jsonl"),
            &format!(
                "{}\n",
                carry_line("01M9XPQR080009Q59WX2PSCK4A", "hello world line")
            ),
        );
        let p = entry_at(&mut a, "甲.md");
        a.move_across(&mut b, &p, None, Place::Before(None))
            .unwrap();
        assert!(log_path(&lb).fs_exists());
        let p2 = entry_at(&mut b, "甲.md");
        b.move_across(&mut a, &p2, None, Place::Before(None))
            .unwrap();
        assert!(
            crate::vfs::read_to_string(log_path(&la))
                .unwrap()
                .contains("01M9XPQR080009Q59WX2PSCK4A")
        );
        assert!(log_path(&lb).fs_exists(), "the way-back log stays");
        drop((a, b));
        let mut b = lb.open();
        b.settle_move_records();
        assert!(!log_path(&lb).fs_exists(), "and clears at B's next settle");
    }

    /// A note moved between tops while the app was closed (Finder), or before the
    /// carry existed: one logless note in this top and one orphaned log with its
    /// id in another open top — the log comes over, once.
    #[test]
    fn carry_orphaned_logs_recovers_a_finder_moved_note() {
        let (la, lb) = (Lib::new("orph-a"), Lib::new("orph-b"));
        let (mut a, mut b) = (la.open(), lb.open());
        put_file(&lb, "甲.md", &note_with_id("# 甲", "hello world line"));
        put_file(
            &la,
            &format!(".delu/annotations/{CARRY_ID}.jsonl"),
            &format!(
                "{}\n",
                carry_line("01M9XPQR080009Q59WX2PSCK4A", "hello world line")
            ),
        );
        put_file(&la, &format!(".delu/pending/{CARRY_ID}.txt"), "read1\n");
        let _ = a.list();
        let _ = b.list();
        assert_eq!(
            super::carry_orphaned_logs(&[&a, &b]).unwrap(),
            vec![(1, CARRY_ID.to_string())]
        );
        assert!(
            crate::vfs::read_to_string(log_path(&lb))
                .unwrap()
                .contains("01M9XPQR080009Q59WX2PSCK4A")
        );
        assert!(
            lb.0.join(format!(".delu/pending/{CARRY_ID}.txt"))
                .fs_exists()
        );
        // Nothing is removed: the old log stays, and a backup copy sits
        // under `.delu/orphaned/` (loaded/searched/shown by nothing).
        assert!(log_path(&la).fs_exists());
        assert!(
            crate::vfs::read_to_string(
                la.0.join(".delu/orphaned")
                    .join(format!("{CARRY_ID}.jsonl"))
            )
            .unwrap()
            .contains("01M9XPQR080009Q59WX2PSCK4A")
        );
        assert!(
            super::carry_orphaned_logs(&[&a, &b]).unwrap().is_empty(),
            "only once: the target has its log now"
        );
    }

    /// Two notes in the target carry the id: no unique owner, nothing moves.
    #[test]
    fn carry_orphaned_logs_skips_ambiguous_ids() {
        let (la, lb) = (Lib::new("orph2-a"), Lib::new("orph2-b"));
        let (mut a, mut b) = (la.open(), lb.open());
        put_file(&lb, "甲.md", &note_with_id("# 甲", "hello world line"));
        put_file(&lb, "乙.md", &note_with_id("# 乙", "hello world line"));
        put_file(
            &la,
            &format!(".delu/annotations/{CARRY_ID}.jsonl"),
            &format!(
                "{}\n",
                carry_line("01M9XPQR080009Q59WX2PSCK4A", "hello world line")
            ),
        );
        let _ = a.list();
        let _ = b.list();
        assert!(super::carry_orphaned_logs(&[&a, &b]).unwrap().is_empty());
        assert!(log_path(&la).fs_exists());
        assert!(!log_path(&lb).fs_exists());
    }

    /// Three tops: the id is carried in two of them (B and C), so the
    /// orphaned log in A has no unique owner anywhere — nothing moves.
    /// With C's carrier gone, the same sweep adopts it into B.
    #[test]
    fn carry_orphaned_logs_needs_one_carrier_in_all_tops() {
        let (la, lb, lc) = (Lib::new("orp3-a"), Lib::new("orp3-b"), Lib::new("orp3-c"));
        let (mut a, mut b, mut c) = (la.open(), lb.open(), lc.open());
        put_file(&lb, "甲.md", &note_with_id("# 甲", "hello world line"));
        put_file(&lc, "乙.md", &note_with_id("# 乙", "hello world line"));
        put_file(
            &la,
            &format!(".delu/annotations/{CARRY_ID}.jsonl"),
            &format!(
                "{}\n",
                carry_line("01M9XPQR080009Q59WX2PSCK4A", "hello world line")
            ),
        );
        let _ = a.list();
        let _ = b.list();
        let _ = c.list();
        assert!(
            super::carry_orphaned_logs(&[&a, &b, &c])
                .unwrap()
                .is_empty()
        );
        assert!(!log_path(&lb).fs_exists() && !log_path(&lc).fs_exists());
        // C's carrier is deleted: now B alone carries the id.
        let victim = entry_at(&mut c, "乙.md");
        c.delete(&victim, None).unwrap();
        assert_eq!(
            super::carry_orphaned_logs(&[&a, &b, &c]).unwrap(),
            vec![(1, CARRY_ID.to_string())]
        );
        assert!(log_path(&lb).fs_exists());
    }

    /// Crash after arrival, then open twice: the first open finishes the
    /// move from the journal, the second changes nothing.
    #[test]
    fn a_crashed_move_finished_at_open_stays_finished() {
        let (la, lb) = (Lib::new("jr-a"), Lib::new("jr-b"));
        let (mut a, mut b) = (la.open(), lb.open());
        put_file(&la, "甲.md", &note_with_id("# 甲", "hello world line"));
        put_file(
            &la,
            &format!(".delu/annotations/{CARRY_ID}.jsonl"),
            &format!(
                "{}\n",
                carry_line("01M9XPQR080009Q59WX2PSCK4A", "hello world line")
            ),
        );
        let p = entry_at(&mut a, "甲.md");
        stopped_at("history", || {
            let _ = a.move_across(&mut b, &p, None, Place::Before(None));
        });
        drop((a, b));
        for _ in 0..2 {
            let (mut a, mut b) = (la.open(), lb.open());
            a.settle_move_records();
            assert!(entry(&mut a, "甲.md").is_none());
            assert!(!entry_at(&mut b, "甲.md").is_empty());
            assert!(
                crate::vfs::read_to_string(log_path(&lb))
                    .unwrap()
                    .contains("01M9XPQR080009Q59WX2PSCK4A")
            );
            assert!(!log_path(&la).fs_exists());
            assert_eq!(records(&la), Vec::<PathBuf>::new());
            assert_eq!(moving_left(&la) + moving_left(&lb), 0);
        }
    }

    /// The target disk is not connected at the next open: everything is
    /// left (journal included) and the move resolves once it is back.
    #[test]
    fn a_crashed_move_waits_for_an_unreachable_target() {
        let (la, lb) = (Lib::new("ju-a"), Lib::new("ju-b"));
        let (mut a, mut b) = (la.open(), lb.open());
        put_file(&la, "甲.md", &note_with_id("# 甲", "hello world line"));
        let p = entry_at(&mut a, "甲.md");
        OTHER_DISK.with(|o| o.set(true));
        stopped_at("let go", || {
            let _ = a.move_across(&mut b, &p, None, Place::Before(None));
        });
        OTHER_DISK.with(|o| o.set(false));
        drop((a, b));
        let gone = lb.0.with_extension("gone");
        crate::vfs::rename(&lb.0, &gone).unwrap();
        let mut a = la.open();
        assert!(
            !records(&la).is_empty(),
            "journal kept while the target is unreachable"
        );
        assert!(
            !entry_at(&mut a, "甲.md").is_empty(),
            "still listed at home"
        );
        crate::vfs::rename(&gone, &lb.0).unwrap();
        drop(a);
        let (mut a, mut b) = (la.open(), lb.open());
        assert!(entry(&mut a, "甲.md").is_none());
        assert!(!entry_at(&mut b, "甲.md").is_empty());
        assert_eq!(records(&la), Vec::<PathBuf>::new());
        assert!(!la.0.join("甲.md").fs_exists());
    }

    /// Crash after the carry merged into the target's prior log, before
    /// arrival: nothing is deleted and nothing is rolled back — the union
    /// (idempotent) stays, the note never left home, the source log is
    /// untouched.
    #[test]
    fn a_crashed_move_keeps_the_carry_union() {
        let (la, lb) = (Lib::new("jc-a"), Lib::new("jc-b"));
        let (mut a, mut b) = (la.open(), lb.open());
        put_file(&la, "甲.md", &note_with_id("# 甲", "hello world line"));
        put_file(
            &la,
            &format!(".delu/annotations/{CARRY_ID}.jsonl"),
            &format!(
                "{}\n",
                carry_line("01M9XPQR080009Q59WX2PSCK4A", "hello world line")
            ),
        );
        // The target holds an orphaned prior log for the same id (no carrier).
        let prior = format!(
            "{}\n",
            carry_line("01M9XPQR080009Q59WX2PSCK4B", "other text here")
        );
        put_file(&lb, &format!(".delu/annotations/{CARRY_ID}.jsonl"), &prior);
        let p = entry_at(&mut a, "甲.md");
        stopped_at("arrive", || {
            let _ = a.move_across(&mut b, &p, None, Place::Before(None));
        });
        drop((a, b));
        let (mut a, mut b) = (la.open(), lb.open());
        let merged = crate::vfs::read_to_string(log_path(&lb)).unwrap();
        assert!(
            merged.contains("01M9XPQR080009Q59WX2PSCK4B"),
            "prior kept: {merged}"
        );
        assert!(
            merged.contains("01M9XPQR080009Q59WX2PSCK4A"),
            "the union stays (idempotent, never rolled back): {merged}"
        );
        assert_ne!(merged, prior);
        assert!(!entry_at(&mut a, "甲.md").is_empty());
        assert!(b.list().iter().all(|e| e.meta.rel != "甲.md"));
        assert!(
            crate::vfs::read_to_string(log_path(&la))
                .unwrap()
                .contains("01M9XPQR080009Q59WX2PSCK4A")
        );
        assert_eq!(records(&la), Vec::<PathBuf>::new());
    }

    /// Round 4 probe: a second writer appends to the source log throughout
    /// an other-disk move (here: after the records landed, before arrival).
    /// All 339 events arrive in the target; the source log is not deleted
    /// by the move or the recovery.
    #[test]
    fn a_second_writer_appending_throughout_an_other_disk_move_loses_nothing() {
        let (la, lb) = (Lib::new("w2-a"), Lib::new("w2-b"));
        let (mut a, mut b) = (la.open(), lb.open());
        put_file(&la, "甲.md", &note_with_id("# 甲", "hello world line"));
        put_file(
            &la,
            &format!(".delu/annotations/{CARRY_ID}.jsonl"),
            &format!(
                "{}\n",
                carry_line("01M9XPQR080009Q59WX2PSCK4A", "hello world line")
            ),
        );
        let p = entry_at(&mut a, "甲.md");
        OTHER_DISK.with(|o| o.set(true));
        stopped_at("arrive", || {
            let _ = a.move_across(&mut b, &p, None, Place::Before(None));
        });
        OTHER_DISK.with(|o| o.set(false));
        drop((a, b));
        // The second writer, still appending to the source file.
        let mut batch = String::new();
        for i in 0..339 {
            batch.push_str(&carry_line(
                &format!("01M9XPQR080009Q59WX2PSCK{i:03}"),
                "hello world line",
            ));
            batch.push('\n');
        }
        {
            use std::io::Write as _;
            let mut f = std::fs::OpenOptions::new()
                .append(true)
                .open(log_path(&la))
                .unwrap();
            f.write_all(batch.as_bytes()).unwrap();
        }
        // Reopen: recovery keeps both (arrival never happened), the settle
        // unions every event into the record's end top.
        let mut a = la.open();
        a.settle_move_records();
        let landed = crate::vfs::read_to_string(log_path(&lb)).unwrap();
        for i in 0..339 {
            assert!(
                landed.contains(&format!("01M9XPQR080009Q59WX2PSCK{i:03}")),
                "event {i} arrived"
            );
        }
        assert!(
            log_path(&la).fs_exists(),
            "the source log was never deleted"
        );
        // Completing the move now (the note is still at home in A, the
        // target index entries were taken out at recovery) works, and
        // the next open clears A's log after verifying B holds all.
        let (mut a, mut b) = (la.open(), lb.open());
        let p = entry_at(&mut a, "甲.md");
        a.move_across(&mut b, &p, None, Place::Before(None))
            .unwrap();
        drop((a, b));
        let mut a = la.open();
        a.settle_move_records();
        assert!(
            !log_path(&la).fs_exists(),
            "cleared once B holds everything"
        );
        let landed = crate::vfs::read_to_string(log_path(&lb)).unwrap();
        assert_eq!(
            delu_annot::parse_jsonl(&landed).events.len(),
            340,
            "the first event plus all 339"
        );
    }

    /// Round 4 probe: after a crash on another disk, a person edits the
    /// target copy (or adds a file to a moved folder). Recovery deletes
    /// nothing on either side; both copies stay.
    #[test]
    fn an_edited_target_after_a_crash_keeps_both_copies() {
        let (la, lb) = (Lib::new("ed-a"), Lib::new("ed-b"));
        let (mut a, mut b) = (la.open(), lb.open());
        put_file(&la, "甲.md", &note_with_id("# 甲", "hello world line"));
        let p = entry_at(&mut a, "甲.md");
        OTHER_DISK.with(|o| o.set(true));
        stopped_at("let go", || {
            let _ = a.move_across(&mut b, &p, None, Place::Before(None));
        });
        OTHER_DISK.with(|o| o.set(false));
        drop((a, b));
        // The person edits the copy in B before the app next opens A.
        let edited = format!("{}\nedited after the crash\n", lb.read("甲.md"));
        put_file(&lb, "甲.md", &edited);
        let (mut a, mut b) = (la.open(), lb.open());
        assert!(la.0.join("甲.md").fs_exists(), "source copy kept");
        assert_eq!(lb.read("甲.md"), edited, "the person's edit kept");
        assert!(
            !entry_at(&mut a, "甲.md").is_empty(),
            "still listed at home"
        );
        assert!(
            !entry_at(&mut b, "甲.md").is_empty(),
            "and listed in the target"
        );
        assert_eq!(records(&la), Vec::<PathBuf>::new());
    }

    /// Same, other direction: the person edits the source copy after the
    /// crash, and adds a file to a moved folder's target tree. Both stay.
    #[test]
    fn an_edited_source_and_extra_file_after_a_crash_keep_both_copies() {
        let (la, lb) = (Lib::new("ed2-a"), Lib::new("ed2-b"));
        let (mut a, mut b) = (la.open(), lb.open());
        put_file(&la, "夹/甲.md", &note_with_id("# 甲", "hello world line"));
        let f = entry_at(&mut a, "夹");
        OTHER_DISK.with(|o| o.set(true));
        stopped_at("let go", || {
            let _ = a.move_across(&mut b, &f, None, Place::Before(None));
        });
        OTHER_DISK.with(|o| o.set(false));
        drop((a, b));
        let edited = format!("{}\nedited at home\n", la.read("夹/甲.md"));
        put_file(&la, "夹/甲.md", &edited);
        put_file(&lb, "夹/额外.md", "# 额外\n\nnew file in the target tree\n");
        let (mut a, mut b) = (la.open(), lb.open());
        assert_eq!(la.read("夹/甲.md"), edited, "the source edit kept");
        assert!(lb.0.join("夹/额外.md").fs_exists(), "the extra file kept");
        assert!(lb.read("夹/甲.md").contains("hello world line"));
        assert!(!entry_at(&mut a, "夹").is_empty());
        assert!(!entry_at(&mut b, "夹").is_empty());
        assert_eq!(records(&la), Vec::<PathBuf>::new());
    }

    /// Round 4 probe: disk full at settle (the target log path is blocked):
    /// the source log stays, nothing is cleared; once writable again the
    /// next settle lands everything.
    #[test]
    fn a_blocked_target_log_delays_settle_without_loss() {
        let (la, lb) = (Lib::new("fu-a"), Lib::new("fu-b"));
        let (mut a, mut b) = (la.open(), lb.open());
        put_file(&la, "甲.md", &note_with_id("# 甲", "hello world line"));
        put_file(
            &la,
            &format!(".delu/annotations/{CARRY_ID}.jsonl"),
            &format!(
                "{}\n",
                carry_line("01M9XPQR080009Q59WX2PSCK4A", "hello world line")
            ),
        );
        let p = entry_at(&mut a, "甲.md");
        a.move_across(&mut b, &p, None, Place::Before(None))
            .unwrap();
        drop((a, b));
        // Block the target log with a directory ("disk full" at settle).
        let saved = crate::vfs::read_to_string(log_path(&lb)).unwrap();
        crate::vfs::remove_file(log_path(&lb)).unwrap();
        crate::vfs::create_dir_all(log_path(&lb)).unwrap();
        let mut a = la.open();
        a.settle_move_records();
        assert!(
            log_path(&la).fs_exists(),
            "source log survives a failed settle"
        );
        assert!(log_path(&lb).is_dir(), "blocker untouched");
        drop(a);
        crate::vfs::remove_dir_all(log_path(&lb)).unwrap();
        crate::vfs::write(log_path(&lb), saved.as_bytes()).unwrap();
        let mut a = la.open();
        a.settle_move_records();
        assert!(!log_path(&la).fs_exists(), "settled once writable");
        assert!(
            crate::vfs::read_to_string(log_path(&lb))
                .unwrap()
                .contains("01M9XPQR080009Q59WX2PSCK4A")
        );
    }

    /// A settle job that keeps failing (target log blocked) is tried once
    /// per sweep, warned once, and never starves the jobs behind it: the
    /// chain stops when only failures remain, and the next sweep (failed
    /// set cleared) tries each once more.
    #[test]
    fn failing_jobs_are_tried_once_per_sweep_and_the_rest_settle() {
        let (la, lb) = (Lib::new("fail-a"), Lib::new("fail-b"));
        let did = |i: u64| format!("01M9XPQR080009Q59WX2PSCK{i:03}");
        let mut records = String::new();
        for i in 0..75u64 {
            put_file(
                &la,
                &format!("N{i}.md"),
                &format!("---\ndelu-id: {}\n---\n# N{i}\n\nbody {i}\n", did(i)),
            );
            put_file(
                &la,
                &format!(".delu/annotations/{}.jsonl", did(i)),
                &format!(
                    "{}\n",
                    carry_line_for(&did(i), &format!("EV{i:03}E0"), "body")
                ),
            );
            records.push_str(
                &serde_json::to_string(&MoveRecord {
                    token: format!("t{i}"),
                    did: did(i),
                    as_did: None,
                    path: format!("N{i}.md"),
                    dst_path: format!("N{i}.md"),
                    target: lb.0.clone(),
                    at: 1_700_000_000_000 + i as i64,
                })
                .unwrap(),
            );
            records.push('\n');
        }
        put_file(&la, ".delu/move-records.jsonl", &records);
        // The first 70 targets are blocked by a directory ("disk full").
        for i in 0..70u64 {
            crate::vfs::create_dir_all(lb.0.join(format!(".delu/annotations/{}.jsonl", did(i))))
                .unwrap();
        }
        let mut a = la.open();
        let mut failed: HashSet<String> = HashSet::new();
        let mut attempts: HashMap<String, usize> = HashMap::new();
        let sweep =
            |a: &mut Store, failed: &mut HashSet<String>, attempts: &mut HashMap<String, usize>| {
                let mut rounds = 0u32;
                loop {
                    rounds += 1;
                    assert!(rounds <= 4, "the sweep stops instead of spinning");
                    let jobs = a.plan_settle(None, 64, failed);
                    if jobs.is_empty() {
                        // Only failures (or nothing) left: at rest.
                        break;
                    }
                    for job in &jobs {
                        *attempts.entry(job.did.clone()).or_default() += 1;
                        let ok = settle_job_file(job).is_ok();
                        if !ok {
                            failed.insert(job.did.clone());
                        }
                        a.apply_settled(job, ok);
                    }
                }
            };
        sweep(&mut a, &mut failed, &mut attempts);
        for i in 70..75u64 {
            assert_eq!(attempts[&did(i)], 1, "good job {i} settled in sweep 1");
            assert!(
                lb.read(&format!(".delu/annotations/{}.jsonl", did(i)))
                    .contains(&format!("EV{i:03}E0")),
                "good log {i} landed"
            );
        }
        for i in 0..70u64 {
            assert_eq!(attempts[&did(i)], 1, "failing job {i} tried once");
            assert_eq!(
                a.warnings.iter().filter(|w| w.contains(&did(i))).count(),
                1,
                "failing job {i} warned once"
            );
        }
        failed.clear();
        sweep(&mut a, &mut failed, &mut attempts);
        for i in 0..70u64 {
            assert_eq!(attempts[&did(i)], 2, "failing job {i} retried next sweep");
            assert_eq!(
                a.warnings.iter().filter(|w| w.contains(&did(i))).count(),
                2,
                "failing job {i} warned once per sweep"
            );
        }
        for i in 70..75u64 {
            assert_eq!(attempts[&did(i)], 1, "settled job {i} not redone");
        }
    }

    /// A clearing removes only the records its plan saw (by token), and
    /// only when the source log was not recreated while the job ran: a
    /// move back-and-forth during the background work keeps its new
    /// record, and the late event in the recreated source settles next.
    #[test]
    fn clear_removes_only_planned_tokens_and_a_recreated_source_keeps_records() {
        let (la, lb) = (Lib::new("tok-a"), Lib::new("tok-b"));
        let (mut a, mut b) = (la.open(), lb.open());
        put_file(&la, "甲.md", &note_with_id("# 甲", "hello world line"));
        put_file(
            &la,
            &format!(".delu/annotations/{CARRY_ID}.jsonl"),
            &format!(
                "{}\n",
                carry_line("01M9XPQR080009Q59WX2PSCK4A", "hello world line")
            ),
        );
        let p = entry_at(&mut a, "甲.md");
        a.move_across(&mut b, &p, None, Place::Before(None))
            .unwrap();
        drop((a, b));
        let mut a = la.open();
        let jobs = a.plan_settle(None, 64, &HashSet::new());
        let job = jobs
            .iter()
            .find(|j| j.did == CARRY_ID)
            .expect("the clearing job is planned")
            .clone();
        assert!(job.clear, "no carrier here: the job clears");
        settle_job_file(&job).unwrap();
        assert!(
            !job.src.fs_exists(),
            "executed clearing took the source aside"
        );
        // While the job was out: a late writer recreates the source log
        // and the note moves forth and back again (a new record token).
        let late = carry_line("01M9XPQR080009Q59WX2PSCK4C", "late words");
        crate::vfs::write(&job.src, format!("{late}\n").as_bytes()).unwrap();
        append_move_records(
            &la.0,
            &[MoveRecord {
                token: "t2".into(),
                did: CARRY_ID.into(),
                as_did: None,
                path: "甲.md".into(),
                dst_path: "甲.md".into(),
                target: lb.0.clone(),
                at: 4_000_000_000_000,
            }],
        )
        .unwrap();
        a.apply_settled(&job, true);
        let tokens: Vec<String> = read_move_records(&la.0)
            .iter()
            .filter(|r| r.did == CARRY_ID)
            .map(|r| r.token.clone())
            .collect();
        assert!(
            tokens.iter().any(|t| t == "t2"),
            "the record added while the job ran survives apply: {tokens:?}"
        );
        assert!(job.src.fs_exists(), "the recreated source log untouched");
        a.settle_move_records();
        assert!(
            crate::vfs::read_to_string(log_path(&lb))
                .unwrap()
                .contains("01M9XPQR080009Q59WX2PSCK4C"),
            "the late event arrives in the target"
        );
        assert!(!job.src.fs_exists(), "the recreated log settles and clears");
        assert!(
            read_move_records(&la.0).iter().all(|r| r.did != CARRY_ID),
            "a proper clearing takes every record of the id"
        );
    }

    /// Start cost with many logs: identity scanning at open (homes,
    /// evidence index, telling quotes) must stay in the same order as
    /// a plain open. Asserted as work, not as milliseconds (load multiplies
    /// elapsed time, not what runs): each log is read once, so the reads
    /// are as many as the logs. A scan that read logs again per note would
    /// read their product. The time is printed.
    #[test]
    fn open_reads_each_of_many_logs_once() {
        const LOGS: u64 = 200;
        let la = Lib::new("many-logs");
        for i in 0..LOGS {
            let did = format!("01M9XPQR080009Q59WX2PSCK{i:04}");
            put_file(
                &la,
                &format!("N{i}.md"),
                &format!("---\ndelu-id: {did}\n---\n# N{i}\n\nbody {i}\n"),
            );
            let mut log = carry_line_for(&did, &format!("EV{i:04}E0"), "body");
            log.push('\n');
            log.push_str(
                &serde_json::to_string(&delu_annot::Event::Home {
                    event_id: format!("HM{i:04}E0").into(),
                    at: 1,
                    path: format!("N{i}.md"),
                })
                .unwrap(),
            );
            put_file(
                &la,
                &format!(".delu/annotations/{did}.jsonl"),
                &format!("{log}\n"),
            );
        }
        open_work::reset();
        let t0 = std::time::Instant::now();
        let mut store = la.open();
        let elapsed = t0.elapsed();
        eprintln!("NUMBERS open_{LOGS}_logs={elapsed:?}");
        assert_eq!(
            open_work::log_reads(),
            LOGS,
            "open reads each log once, not once per note"
        );
        assert_eq!(store.list().len() as u64, LOGS);
    }

    /// Property: random appends (through record-following writers at
    /// random tops), moves, undos, crashes and reopens over three tops.
    /// At the end, after settling, every event id ever written is in the
    /// log of the top where the note lives, and every file content ever
    /// written still exists somewhere. Seeded, deterministic.
    #[test]
    fn random_appends_moves_crashes_and_reopens_lose_nothing() {
        let mut seed = 0x9E37_79B9_7F4A_7C15u64;
        let mut rnd = move || {
            seed ^= seed >> 12;
            seed ^= seed << 25;
            seed ^= seed >> 27;
            seed.wrapping_mul(0x2545_F491_4F6C_DD1D)
        };
        let libs = [Lib::new("prop-a"), Lib::new("prop-b"), Lib::new("prop-c")];
        const DID2: &str = "01M9XPQR080009Q59WX2PSCK77";
        struct Note {
            did: String,
            rel: String,
            written: Vec<String>,
            contents: Vec<String>,
            /// Its file carries the `delu-id:` line (else its id is only reserved).
            lined: bool,
        }
        let mut notes = vec![
            Note {
                did: CARRY_ID.to_string(),
                rel: "甲.md".to_string(),
                written: vec![],
                contents: vec!["hello world line".to_string()],
                lined: true,
            },
            Note {
                did: DID2.to_string(),
                rel: "乙.md".to_string(),
                written: vec![],
                contents: vec!["second note text".to_string()],
                lined: false,
            },
        ];
        put_file(&libs[0], "甲.md", &note_with_id("# 甲", "hello world line"));
        put_file(&libs[0], "乙.md", "# 乙\n\nsecond note text\n");
        let reopen = |libs: &[Lib; 3]| -> Vec<Store> { libs.iter().map(|l| l.open()).collect() };
        let mut stores = reopen(&libs);
        let mut ev_seq = 0u64;
        for step in 0..240u64 {
            let ni = (rnd() % notes.len() as u64) as usize;
            let did = notes[ni].did.clone();
            let rel = notes[ni].rel.clone();
            let op = rnd() % 12;
            match op {
                0..=4 => {
                    // Append through a writer standing in a top that lists
                    // the note or holds its records (a bridge that has the
                    // note open), following the records to where the log lives.
                    // (A top whose records for this note were cleared away
                    // can no longer settle: a writer there is the accepted
                    // late-event corner, not modelled here.)
                    let home = libs
                        .iter()
                        .flat_map(|l| read_move_records(&l.0))
                        .filter(|r| r.did == did)
                        .max_by_key(|r| r.at)
                        .map(|r| r.target);
                    let mut cand: Vec<usize> = (0..3)
                        .filter(|&ti| {
                            stores[ti].list().iter().any(|e| e.meta.rel == rel)
                                && (home.as_ref() == Some(&libs[ti].0)
                                    || read_move_records(&libs[ti].0).iter().any(|r| r.did == did))
                        })
                        .collect();
                    if cand.is_empty() {
                        cand = vec![0];
                    }
                    let wt = cand[(rnd() as usize) % cand.len()];
                    if !notes[ni].lined
                        && let Some(entry) = stores[wt]
                            .list()
                            .into_iter()
                            .find(|e| e.meta.rel == rel)
                            .map(|e| e.id)
                    {
                        // Opening a comment reserves the (still unfiled) id.
                        stores[wt].reserve_note_id(&entry, &did);
                    }
                    ev_seq += 1;
                    let ev = format!("EV{ev_seq:024}");
                    let line = carry_line_for(&did, &ev, "hello world line");
                    // Writers write their own top's log; settle carries.
                    let log = libs[wt]
                        .0
                        .join(".delu/annotations")
                        .join(format!("{did}.jsonl"));
                    if let Some(parent) = log.parent() {
                        crate::vfs::create_dir_all(parent).unwrap();
                    }
                    use std::io::Write as _;
                    let mut f = std::fs::OpenOptions::new()
                        .create(true)
                        .append(true)
                        .open(&log)
                        .unwrap();
                    writeln!(f, "{line}").unwrap();
                    if ev == "EV000000000000000000000005" {
                        eprintln!("W5 step={step} wt={wt} did={did}");
                    }
                    notes[ni].written.push(ev);
                }
                5..=6 => {
                    // Direct file writes above are external changes as far
                    // as a store is concerned: resync before listing.
                    stores = reopen(&libs);
                    // Moves start where a bridge could settle from: the
                    // current home top, or a top holding this note's records.
                    let home = libs
                        .iter()
                        .flat_map(|l| read_move_records(&l.0))
                        .filter(|r| r.did == did)
                        .max_by_key(|r| r.at)
                        .map(|r| r.target);
                    let srcs: Vec<usize> = (0..3)
                        .filter(|&ti| {
                            stores[ti]
                                .list()
                                .iter()
                                .any(|e| e.meta.rel == rel && e.meta.folder.is_none())
                                && (home.as_ref() == Some(&libs[ti].0)
                                    || read_move_records(&libs[ti].0).iter().any(|r| r.did == did))
                        })
                        .collect();
                    if srcs.is_empty() {
                        continue;
                    }
                    let from = srcs[(rnd() as usize) % srcs.len()];
                    let mut dst = (rnd() % 3) as usize;
                    if dst == from {
                        dst = (dst + 1) % 3;
                    }
                    if stores[dst].list().iter().any(|e| e.meta.rel == rel) {
                        continue;
                    }
                    let entry = stores[from]
                        .list()
                        .into_iter()
                        .find(|e| e.meta.rel == rel)
                        .unwrap()
                        .id;
                    if !notes[ni].lined {
                        stores[from].reserve_note_id(&entry, &did);
                    }
                    let entry = stores[from]
                        .list()
                        .into_iter()
                        .find(|e| e.meta.rel == rel)
                        .unwrap()
                        .id;
                    OTHER_DISK.with(|o| o.set(rnd() % 2 == 0));
                    // A process that dies, before some step of the move.
                    let stop = (rnd() % 4 == 0).then(|| (rnd() % 14) as usize);
                    let (fs, ts) = if from < dst {
                        let (l, r) = stores.split_at_mut(dst);
                        (&mut l[from], &mut r[0])
                    } else {
                        let (l, r) = stores.split_at_mut(from);
                        (&mut r[0], &mut l[dst])
                    };
                    let mut moved = None;
                    let mut run = || {
                        moved = Some(fs.move_across(ts, &entry, None, Place::Before(None)));
                    };
                    let died = match stop {
                        Some(n) => dies_at(n, run),
                        None => {
                            run();
                            false
                        }
                    };
                    OTHER_DISK.with(|o| o.set(false));
                    if died {
                        stores = reopen(&libs);
                    } else {
                        moved.unwrap().unwrap();
                    }
                }
                7 => {
                    // Edit the copy where the records say the note lives.
                    let end = resolve_move_chain(&libs[0].0, &did).0;
                    let Some(ei) = libs.iter().position(|l| l.0 == end) else {
                        continue;
                    };
                    let path = libs[ei].0.join(&rel);
                    if !path.fs_exists() {
                        continue;
                    }
                    let marker = format!("edit-{step}");
                    // A save may be the moment the reserved id's line lands.
                    let lined = notes[ni].lined || rnd() % 3 == 0;
                    let text = if lined {
                        format!("---\ndelu-id: {did}\n---\n# N\n\nhello world line\n\n{marker}\n")
                    } else {
                        format!("# N\n\nhello world line\n\n{marker}\n")
                    };
                    notes[ni].lined = lined;
                    // As a save does: the replaced content keeps a version.
                    if let Some(entry) = stores[ei].list().into_iter().find(|e| e.meta.rel == rel) {
                        let old = crate::vfs::read_to_string(&path).unwrap_or_default();
                        stores[ei].keep_version(&entry.id, &old, true, false);
                    }
                    crate::vfs::write(&path, text.as_bytes()).unwrap();
                    stores[ei] = libs[ei].open();
                    notes[ni].contents.push(marker);
                }
                8 => {
                    stores = reopen(&libs);
                }
                9 => {
                    for s in &mut stores {
                        s.settle_move_records();
                    }
                }
                10 => {
                    // Rename in its top (by title): the entry — and its
                    // reservation, keyed by entry — keeps its identity.
                    let listing: Vec<usize> = (0..3)
                        .filter(|&ti| {
                            stores[ti]
                                .list()
                                .iter()
                                .any(|e| e.meta.rel == rel && e.meta.folder.is_none())
                        })
                        .collect();
                    if listing.is_empty() {
                        continue;
                    }
                    let ti = listing[(rnd() as usize) % listing.len()];
                    let entry = stores[ti]
                        .list()
                        .into_iter()
                        .find(|e| e.meta.rel == rel)
                        .unwrap()
                        .id;
                    let title = format!("题{step}");
                    stores[ti].rename(&entry, &title).unwrap();
                    if let Some(e) = stores[ti].list().into_iter().find(|e| e.id == entry) {
                        notes[ni].rel = e.meta.rel.clone();
                    }
                }
                _ => {
                    // A new note at a path another note moved away from (or
                    // any free path): its own id, its own log, nothing to do
                    // with the note that was there before.
                    // Only a path free in every top (really moved away,
                    // no copies left): a new note there cannot overwrite a
                    // both-stay copy of the old note anywhere.
                    let globally_free = (0..3).all(|ti| {
                        !stores[ti]
                            .list()
                            .iter()
                            .any(|e| e.meta.rel.as_str() == rel.as_str())
                            && !libs[ti].0.join(&rel).fs_exists()
                    });
                    if !globally_free {
                        continue;
                    }
                    let ti = (rnd() % 3) as usize;
                    ev_seq += 1;
                    let ndid = format!("NEW{ev_seq:023}");
                    let text = format!("---\ndelu-id: {ndid}\n---\n# New\n\nfresh note text\n");
                    crate::vfs::write(libs[ti].0.join(&rel), text.as_bytes()).unwrap();
                    stores[ti] = libs[ti].open();
                    notes.push(Note {
                        did: ndid,
                        rel,
                        written: vec![],
                        contents: vec!["fresh note text".to_string()],
                        lined: true,
                    });
                }
            }
        }
        drop(stores);
        let mut stores = reopen(&libs);
        for s in &mut stores {
            s.settle_move_records();
        }
        let listed: Vec<Vec<(String, Option<String>)>> = stores
            .iter_mut()
            .map(|s| {
                s.list()
                    .into_iter()
                    .filter(|e| e.meta.folder.is_none())
                    .map(|e| (e.meta.rel.clone(), s.cached_note_id(&e.id).flatten()))
                    .collect()
            })
            .collect();
        for note in &notes {
            // Every event id ever written is in the log of the top the
            // note lives in: the newest record's target, or — once every
            // record was consumed by clearing — every top listing it
            // (settles converged them).
            let newest = libs
                .iter()
                .flat_map(|l| read_move_records(&l.0))
                .filter(|r| r.did == note.did)
                .max_by_key(|r| r.at)
                .map(|r| r.target);
            let homes: Vec<PathBuf> = match newest {
                Some(t) => vec![t],
                None => libs
                    .iter()
                    .zip(&listed)
                    .filter(|(_, rels)| {
                        rels.iter().any(|(r, d)| {
                            *r == note.rel
                                && (d.as_deref() == Some(note.did.as_str()) || d.is_none())
                        })
                    })
                    .map(|(l, _)| l.0.clone())
                    .collect(),
            };
            assert!(!homes.is_empty(), "note {} lives nowhere", note.did);
            for end in &homes {
                let end_log = end
                    .join(".delu/annotations")
                    .join(format!("{}.jsonl", note.did));
                let end_text = crate::vfs::read_to_string(&end_log).unwrap_or_default();
                for ev in &note.written {
                    assert!(
                        end_text.contains(ev),
                        "{ev} missing from the home log {}",
                        end.display()
                    );
                }
            }
            // Every content ever written still exists somewhere: a note
            // copy, or a kept version of one.
            fn contains_marker(dir: &Path, marker: &str) -> bool {
                let Ok(entries) = crate::vfs::read_dir(dir) else {
                    return false;
                };
                entries.flatten().any(|e| {
                    let p = e.path();
                    if p.fs_is_dir() {
                        contains_marker(&p, marker)
                    } else {
                        crate::vfs::read_to_string(&p).is_ok_and(|t| t.contains(marker))
                    }
                })
            }
            for marker in &note.contents {
                let found = libs.iter().any(|l| contains_marker(&l.0, marker));
                assert!(found, "content {marker} lost everywhere");
            }
        }
    }

    /// Crash between setting a log aside and unioning it: the next open
    /// picks the aside up like a source log (union, verify, remove).
    #[test]
    fn a_log_set_aside_by_a_crash_is_picked_up_at_the_next_open() {
        let (la, lb) = (Lib::new("as-a"), Lib::new("as-b"));
        let (mut a, mut b) = (la.open(), lb.open());
        put_file(&la, "甲.md", &note_with_id("# 甲", "hello world line"));
        put_file(
            &la,
            &format!(".delu/annotations/{CARRY_ID}.jsonl"),
            &format!(
                "{}\n",
                carry_line("01M9XPQR080009Q59WX2PSCK4A", "hello world line")
            ),
        );
        let p = entry_at(&mut a, "甲.md");
        a.move_across(&mut b, &p, None, Place::Before(None))
            .unwrap();
        drop((a, b));
        // A later event exists only in A's log; a clearing began (log
        // renamed aside) and the app died before the union.
        {
            use std::io::Write as _;
            let mut f = std::fs::OpenOptions::new()
                .append(true)
                .open(log_path(&la))
                .unwrap();
            writeln!(
                f,
                "{}",
                carry_line("01M9XPQR080009Q59WX2PSCK4C", "hello world line")
            )
            .unwrap();
        }
        let aside =
            la.0.join(".delu/annotations")
                .join(format!("{CARRY_ID}.jsonl.move-aside-tok9"));
        crate::vfs::rename(log_path(&la), &aside).unwrap();
        let mut a = la.open();
        a.settle_move_records();
        assert!(
            crate::vfs::read_to_string(log_path(&lb))
                .unwrap()
                .contains("01M9XPQR080009Q59WX2PSCK4C"),
            "the aside's event settled into B"
        );
        assert!(!aside.fs_exists(), "and the aside is gone after verifying");
        assert!(!log_path(&la).fs_exists(), "the source log is cleared");
    }

    /// Numbers (round 5): 200 notes, 50 logs, 50 move records. The claim is counted work, so
    /// the size only has to be more than one slice of work (200 notes prove it as 2,000 did).
    /// First open settles and clears; a second settle in the same session
    /// (length memory) costs no target reads; with copies left behind
    /// (carriers present, logs not cleared) the same holds.
    #[test]
    fn settle_numbers_second_settle_is_cheap() {
        let (la, lb) = (Lib::new("num-a"), Lib::new("num-b"));
        let did = |i: u64| format!("01M9XPQR080009Q59WX2PSCK{i:03}");
        let mut records = String::new();
        for i in 0..200u64 {
            let text = if i < 50 {
                format!("---\ndelu-id: {}\n---\n# N{i}\n\nbody {i}\n", did(i))
            } else {
                format!("# N{i}\n\nbody {i}\n")
            };
            put_file(&la, &format!("N{i}.md"), &text);
            if i < 50 {
                let mut log = String::new();
                for e in 0..10 {
                    log.push_str(&carry_line_for(
                        &did(i),
                        &format!("EV{i:03}E{e}"),
                        "hello world line",
                    ));
                    log.push('\n');
                }
                put_file(&la, &format!(".delu/annotations/{}.jsonl", did(i)), &log);
                records.push_str(
                    &serde_json::to_string(&MoveRecord {
                        token: format!("t{i}"),
                        did: did(i),
                        as_did: None,
                        path: format!("N{i}.md"),
                        dst_path: format!("N{i}.md"),
                        target: lb.0.clone(),
                        at: 1_700_000_000_000 + i as i64,
                    })
                    .unwrap(),
                );
                records.push('\n');
            }
        }
        crate::vfs::create_dir_all(lb.0.join(".delu/annotations")).unwrap();
        put_file(&la, ".delu/move-records.jsonl", &records);
        let t0 = std::time::Instant::now();
        let mut a = la.open();
        let first_open = t0.elapsed();
        assert!(
            la.0.join(format!(".delu/annotations/{}.jsonl", did(0)))
                .fs_exists(),
            "open does not settle: the log is still here"
        );
        // Planning is the window thread's share: it runs no job, reads no log and writes
        // nothing.
        settle_work::reset();
        let planned = a.plan_settle(None, 512, &HashSet::new());
        assert_eq!(planned.len(), 50, "every moved note planned");
        assert_eq!(settle_work::snapshot(), (0, 0, 0), "planning is planning");
        let t1 = std::time::Instant::now();
        a.settle_move_records();
        let first_settle = t1.elapsed();
        // Count work, not milliseconds: machine load multiplies elapsed
        // time without changing what runs. The length memory means the
        // second settle plans no job at all: no source read, no write.
        settle_work::reset();
        let t2 = std::time::Instant::now();
        a.settle_move_records();
        let second_settle = t2.elapsed();
        eprintln!(
            "NUMBERS first_open={first_open:?} first_settle={first_settle:?} second_settle={second_settle:?}"
        );
        assert_eq!(
            settle_work::snapshot(),
            (0, 0, 0),
            "second settle is a length-cache hit: no job, no source read, no write"
        );
    }

    /// A folder renamed around a reserved note, then the note moved: the
    /// reservation (by entry) survives the folder rename, the move records
    /// it, and a later event settles into the new top.
    #[test]
    fn a_folder_rename_around_a_reserved_note_keeps_its_record() {
        let (la, lb) = (Lib::new("fr-a"), Lib::new("fr-b"));
        let (mut a, mut b) = (la.open(), lb.open());
        put_file(&la, "夹/甲.md", "# 甲\n\nhello world line\n");
        let folder = entry_at(&mut a, "夹");
        let note = entry_at(&mut a, "夹/甲.md");
        a.reserve_note_id(&note, CARRY_ID);
        a.rename(&folder, "夹二").unwrap();
        // A comment lands in A's log under the reserved id.
        put_file(
            &la,
            &format!(".delu/annotations/{CARRY_ID}.jsonl"),
            &format!(
                "{}\n",
                carry_line("01M9XPQR080009Q59WX2PSCK4A", "hello world line")
            ),
        );
        a.move_across(&mut b, &note, None, Place::Before(None))
            .unwrap();
        let records = crate::vfs::read_to_string(la.0.join(".delu/move-records.jsonl")).unwrap();
        assert!(
            records.contains(CARRY_ID),
            "the move recorded the reserved id: {records}"
        );
        drop((a, b));
        let _a = la.open();
        assert!(
            crate::vfs::read_to_string(log_path(&lb))
                .unwrap()
                .contains("01M9XPQR080009Q59WX2PSCK4A"),
            "the event settled into B"
        );
    }

    /// Opening a top does not settle (the window must not wait on a
    /// backlog); the limited settle walks the backlog in slices.
    #[test]
    fn open_does_not_settle_and_limited_settle_progresses() {
        let (la, lb) = (Lib::new("lim-a"), Lib::new("lim-b"));
        let (mut a, mut b) = (la.open(), lb.open());
        let did_i = |i: u64| format!("01M9XPQR080009Q59WX2PSCK6{i:02}");
        for i in 0..3u64 {
            put_file(
                &la,
                &format!("N{i}.md"),
                &format!(
                    "---\ndelu-id: {}\n---\n# N{i}\n\nhello world line\n",
                    did_i(i)
                ),
            );
            put_file(
                &la,
                &format!(".delu/annotations/{}.jsonl", did_i(i)),
                &format!(
                    "{}\n",
                    carry_line_for(&did_i(i), &format!("EV{i:024}"), "hello world line")
                ),
            );
        }
        for i in 0..3u64 {
            let p = entry_at(&mut a, &format!("N{i}.md"));
            a.move_across(&mut b, &p, None, Place::Before(None))
                .unwrap();
        }
        drop((a, b));
        // A later event exists only in each A log (a writer still in A).
        for i in 0..3u64 {
            use std::io::Write as _;
            let mut f = std::fs::OpenOptions::new()
                .append(true)
                .open(
                    la.0.join(".delu/annotations")
                        .join(format!("{}.jsonl", did_i(i))),
                )
                .unwrap();
            writeln!(
                f,
                "{}",
                carry_line_for(&did_i(i), &format!("LATE{i:022}"), "hello world line")
            )
            .unwrap();
        }
        let has_late = |i: u64| {
            crate::vfs::read_to_string(
                lb.0.join(".delu/annotations")
                    .join(format!("{}.jsonl", did_i(i))),
            )
            .is_ok_and(|t| t.contains(&format!("LATE{i:022}")))
        };
        let mut a = la.open();
        for i in 0..3u64 {
            assert!(
                la.0.join(".delu/annotations")
                    .join(format!("{}.jsonl", did_i(i)))
                    .fs_exists(),
                "open left the log at {i}"
            );
            assert!(!has_late(i), "open settled nothing at {i}");
        }
        a.settle_move_records_limited(1);
        assert_eq!(
            (0..3u64).filter(|&i| has_late(i)).count(),
            1,
            "one slice settles one id"
        );
        a.settle_move_records();
        for i in 0..3u64 {
            assert!(has_late(i), "all settled at {i}");
            assert!(
                !la.0
                    .join(".delu/annotations")
                    .join(format!("{}.jsonl", did_i(i)))
                    .fs_exists(),
                "and cleared at {i}"
            );
        }
    }

    mod note_move_last_review_tests;
    mod note_move_review_tests;
    mod note_move_second_review_tests;
}
