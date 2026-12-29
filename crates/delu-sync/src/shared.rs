//! Planning a rescan of a shared folder (Android's Storage Access Framework, BRIEF section 4).
//!
//! The Storage Access Framework cannot be watched and its files are not paths, so the app keeps a
//! mirror of the folder in its own storage and, whenever the app opens, compares three views:
//! the shared folder (`remote`), the mirror (`local`) and what both looked like at the last sync
//! (the [`Manifest`]). [`plan`] turns them into [`Action`]s, [`rescan`] carries them out and
//! [`write_back`] sends what the app saved. It does no I/O: callers give it the phone
//! ([`SharedFolder`], [`Phone`]), so it builds for `wasm32-unknown-unknown` and is tested on the host.
//!
//! One rule holds it together: nothing is recorded as agreed on that was not, and a file that is
//! missing for any reason but a delete is never taken for one.
//!
//! ```
//! use delu_sync::shared::{Action, Manifest, Stamp, plan};
//! use std::collections::BTreeMap;
//!
//! let remote = BTreeMap::from([("a.md".to_owned(), Stamp::new(20, 5))]);
//! let local = BTreeMap::new();
//! let actions = plan(&remote, &local, &Manifest::default());
//! assert_eq!(actions, vec![Action::Pull("a.md".to_owned())]);
//! ```

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use crate::strategy::free_copy_name;

/// The largest file [`rescan`] copies into the mirror, in bytes. A larger one stays in the
/// shared folder and is left alone.
pub const PULL_SIZE_LIMIT: u64 = 64 << 20;

/// How many files [`rescan`] fills the mirror to. Files past it stay in the shared folder and are
/// left alone.
pub const PULL_COUNT_LIMIT: usize = 50_000;

/// What one file looked like: its modified time in milliseconds and its size in bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Stamp {
    /// Last modified, in milliseconds since the Unix epoch.
    pub mtime_ms: u64,
    /// Size in bytes.
    pub size: u64,
}

impl Stamp {
    /// A stamp from a modified time (ms) and a size (bytes).
    pub const fn new(mtime_ms: u64, size: u64) -> Self {
        Self { mtime_ms, size }
    }
}

/// Whether `name` is a file the app is still writing: a temporary file beside its target, which is
/// about to be renamed over it. Such a file is never copied between the mirror and the folder.
pub fn is_temp(name: &str) -> bool {
    // `<target>.<uuid>.tmp` is what the note store writes; the other two are the vault's and the
    // mirror's own.
    let uuid = |s: &str| {
        s.len() == 36
            && s.bytes().enumerate().all(|(i, b)| match i {
                8 | 13 | 18 | 23 => b == b'-',
                _ => b.is_ascii_hexdigit(),
            })
    };
    name.ends_with(".delu-part")
        || name.starts_with(".delu-tmp-")
        || name
            .strip_suffix(".tmp")
            .and_then(|rest| rest.rsplit_once('.'))
            .is_some_and(|(_, id)| uuid(id))
}

/// The shared folder as [`write_back`] changes it. Each change names what the shared file must still
/// look like, to be checked right before the file is replaced or removed: another app may have
/// written it since the last sync.
pub trait SharedFolder {
    /// Puts the mirror's `rel` in the folder, only while the file there looks like `over`, or with
    /// no `over` while there is none. A missing file is written either way.
    fn send(&mut self, rel: &str, over: Option<Stamp>) -> Sent;
    /// Removes `rel` while it looks like `over`. True when the folder no longer holds it.
    fn remove(&mut self, rel: &str, over: Stamp) -> bool;
    /// Keeps the record of the last sync on disk. False when it could not be kept.
    fn keep(&mut self, manifest: &Manifest) -> bool;
}

/// What became of one file sent to the shared folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sent {
    /// It is there now, listed with this stamp.
    Landed(Stamp),
    /// The shared file is not the one last seen, so it was left alone.
    Kept,
    /// Nothing is known to have landed.
    Failed,
}

/// What [`write_back`] did.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct WrittenBack {
    /// Files put in the folder.
    pub sent: usize,
    /// Files removed from it.
    pub removed: usize,
    /// Shared files left alone because they changed elsewhere.
    pub kept: usize,
    /// Changes that did not go through.
    pub failed: usize,
}

/// Copies what changed in the mirror since the last sync out to the shared folder: what was saved
/// or renamed is sent, what was removed is removed. `local` is the mirror as it looked just before.
///
/// Nothing that changed in the folder is replaced or removed; such files, and everything that only
/// changed there, wait for the next full rescan ([`plan`]). A mirror that holds what the last sync
/// left never asks the folder anything and writes nothing. The record is kept twice: before the
/// folder is touched, without calling what is about to change agreed on, and after.
pub fn write_back(
    folder: &mut impl SharedFolder,
    local: &BTreeMap<String, Stamp>,
    manifest: &mut Manifest,
) -> WrittenBack {
    let send: Vec<(&String, Stamp)> = local
        .iter()
        .filter(|(rel, now)| manifest.get(rel).is_none_or(|(_, was)| was != **now))
        .map(|(rel, now)| (rel, *now))
        .collect();
    let gone: Vec<(String, Stamp)> = manifest
        .removed(local)
        .map(|(rel, shared)| (rel.clone(), shared))
        .collect();
    let (first, last): (Vec<_>, Vec<_>) = gone
        .into_iter()
        .partition(|(old, _)| goes_first(old, send.iter().map(|(new, _)| *new)));
    let mut done = WrittenBack::default();
    let mut touched = false;
    for rel in send
        .iter()
        .map(|(rel, _)| *rel)
        .chain(first.iter().chain(&last).map(|(rel, _)| rel))
    {
        touched |= manifest.doubt(rel);
    }
    if touched && !folder.keep(manifest) {
        done.failed = send.len() + first.len() + last.len();
        return done;
    }
    let was = manifest.clone();
    let remove = |folder: &mut dyn SharedFolder,
                  manifest: &mut Manifest,
                  done: &mut WrittenBack,
                  (rel, over): (String, Stamp)| {
        if folder.remove(&rel, over) {
            manifest.remove(&rel);
            done.removed += 1;
        } else {
            done.failed += 1;
        }
    };
    for old in first {
        remove(folder, manifest, &mut done, old);
    }
    let mut all_landed = true;
    for (rel, before) in send {
        match folder.send(rel, manifest.get(rel).map(|(shared, _)| shared)) {
            // `before` is from before the copy: a save that lands while the file is being sent
            // still counts as a change, and is sent next.
            Sent::Landed(shared) => {
                manifest.set(rel.as_str(), shared, before);
                done.sent += 1;
            }
            Sent::Kept => {
                done.kept += 1;
                all_landed = false;
            }
            Sent::Failed => {
                done.failed += 1;
                all_landed = false;
            }
        }
    }
    for old in last {
        if !waits(manifest, local, &old.0, all_landed) {
            remove(folder, manifest, &mut done, old);
        }
    }
    // A record that cannot be written is as the one before the changes: nothing agreed on.
    if *manifest != was {
        folder.keep(manifest);
    }
    done
}

/// Whether `old` has to be removed from the folder before the files in `sends` go: a name that
/// only changed its case is the same file to a phone's storage, and the new one would be written
/// beside the old under another name.
fn goes_first<'a>(old: &str, mut sends: impl Iterator<Item = &'a String>) -> bool {
    let old = old.to_lowercase();
    sends.any(|new| new.to_lowercase() == old)
}

/// Whether the removal of `old` from the folder waits. A removal may be half of a rename or a
/// move, and the old file stays until the folder has the new one: while something sent this time
/// did not land, and while the record holds as unsent a mirror file that looks as `old` did (a
/// renamed file keeps its stamp; a conflict there may be from an earlier run).
fn waits(
    manifest: &Manifest,
    local: &BTreeMap<String, Stamp>,
    old: &str,
    all_landed: bool,
) -> bool {
    !all_landed
        || manifest.get(old).is_some_and(|(_, was)| {
            manifest
                .unsent
                .iter()
                .any(|new| local.get(new) == Some(&was))
        })
}

/// The phone as [`rescan`] reaches it: the shared folder, its mirror and the record of the last
/// sync. Mirror paths are relative, as in the shared folder. A file another writer may have
/// changed is replaced only while it looks as last seen.
pub trait Phone: SharedFolder {
    /// What the mirror's `rel` looks like now; `None` when there is no such file.
    fn stamp(&mut self, rel: &str) -> Option<Stamp>;
    /// Copies the shared file `rel` to the mirror's `to`, whole or not at all, and says what the
    /// copy looks like.
    fn fetch(&mut self, rel: &str, to: &str) -> Option<Stamp>;
    /// Renames the mirror's `from` to `to`, only while `to` looks like `over`, or with no `over`
    /// while there is no such file.
    fn place(&mut self, from: &str, to: &str, over: Option<Stamp>) -> bool;
    /// Copies the mirror's `rel` to `to`, where there is no file, whole or not at all, and says
    /// what the copy looks like.
    fn copy(&mut self, rel: &str, to: &str) -> Option<Stamp>;
    /// Keeps the text of the mirror's `rel` in History, before the shared folder's takes its
    /// place. False when it could not be kept.
    fn remember(&mut self, rel: &str) -> bool;
    /// Whether two mirror files hold the same bytes.
    fn same(&mut self, a: &str, b: &str) -> bool;
    /// Removes a mirror file for good: only for a copy [`fetch`](Self::fetch) made.
    fn discard(&mut self, rel: &str);
    /// Moves these mirror files to the app's Trash, all in one go, so that its lists are written
    /// once however many there are. Says for each of `rels` whether it went.
    fn trash(&mut self, rels: &[&str]) -> Vec<bool>;
}

/// What a [`rescan`] did.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Report {
    /// Files copied into the mirror.
    pub pulled: usize,
    /// Files put in the shared folder.
    pub pushed: usize,
    /// Files removed from either side.
    pub removed: usize,
    /// Conflict copies made.
    pub conflicts: usize,
    /// Files left alone: changed while this ran, or not copied in for their size or number.
    pub kept: usize,
    /// Changes that did not go through.
    pub failed: usize,
}

/// Why a [`rescan`] did nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum RescanError {
    /// The folder listed no files at all while some are synced.
    #[error("the shared folder listed no files while {0} are synced; nothing changed")]
    Emptied(usize),
    /// The record of the last sync could not be written.
    #[error("cannot keep the record of the last sync")]
    Record,
}

/// Brings the mirror and the shared folder together by carrying out [`plan`]. `remote` is the
/// whole folder as just listed (what a listing leaves out reads as deleted), `local` the mirror
/// as just scanned, `date` names conflict copies. The record lives in the mirror, so a mirror
/// that is not there, or was made again, comes with an empty one: a first sync, which removes
/// nothing.
///
/// # Errors
///
/// [`RescanError`] when nothing was done to either side.
// One arm per action, in the order the record is kept around them.
#[allow(clippy::too_many_lines)]
pub fn rescan(
    phone: &mut impl Phone,
    remote: &BTreeMap<String, Stamp>,
    local: &BTreeMap<String, Stamp>,
    manifest: &mut Manifest,
    date: &str,
) -> Result<Report, RescanError> {
    // A file gone from both sides is nothing agreed on.
    manifest.retain(|rel| remote.contains_key(rel) || local.contains_key(rel));
    let mut actions = plan(remote, local, manifest);
    // A listing with no files at all is as likely a provider that is not there (an unmounted
    // card, a cloud folder offline) as a folder somebody emptied: nothing is deleted on its
    // word. Sending a file to it harms nothing.
    if remote.is_empty() && actions.iter().any(|a| matches!(a, Action::DeleteLocal(_))) {
        return Err(RescanError::Emptied(manifest.len()));
    }
    // The record stops calling a file agreed on before the folder's copy of it is touched.
    let mut touched = false;
    for action in &actions {
        if let Action::Push(rel) | Action::DeleteRemote(rel) = action {
            touched |= manifest.doubt(rel);
        }
    }
    if touched && !phone.keep(manifest) {
        return Err(RescanError::Record);
    }
    // Removals from the folder go last, as in `write_back`.
    let sends: Vec<String> = actions
        .iter()
        .filter_map(|a| match a {
            Action::Push(rel) => Some(rel.clone()),
            _ => None,
        })
        .collect();
    actions.sort_by_key(|a| match a {
        Action::DeleteRemote(old) if goes_first(old, sends.iter()) => 0,
        Action::DeleteRemote(_) => 2,
        _ => 1,
    });
    let mut all_landed = true;
    let mut rep = Report::default();
    // What another app removed goes to the Trash together, before anything else.
    let mut deleted = Vec::new();
    actions.retain(|a| {
        if let Action::DeleteLocal(rel) = a {
            deleted.push(rel.clone());
            return false;
        }
        true
    });
    trash_deleted(phone, local, manifest, &mut rep, &deleted);
    let too_large = |rel: &str| remote.get(rel).is_some_and(|s| s.size > PULL_SIZE_LIMIT);
    let mut held = local.len();
    for action in actions {
        match action {
            Action::Pull(rel) => {
                let new = !local.contains_key(&rel);
                // Being listed, a file left in the folder is never taken for a deleted one.
                if too_large(&rel) || (new && held >= PULL_COUNT_LIMIT) {
                    rep.kept += 1;
                    continue;
                }
                let copy = incoming(&rel);
                let (Some(shared), Some(landed)) = (remote.get(&rel), phone.fetch(&rel, &copy))
                else {
                    rep.failed += 1;
                    continue;
                };
                // The text is here already (a folder chosen again): the note is not touched.
                let held_already = local.get(&rel).filter(|_| phone.same(&copy, &rel));
                if let Some(mine) = held_already {
                    phone.discard(&copy);
                    manifest.set(rel, *shared, *mine);
                } else if !new && !phone.remember(&rel) {
                    // What is replaced stays in History: the other app may have saved an old
                    // text over the one sent to it.
                    phone.discard(&copy);
                    rep.failed += 1;
                } else if phone.place(&copy, &rel, local.get(&rel).copied()) {
                    rep.pulled += 1;
                    held += usize::from(new);
                    manifest.set(rel, *shared, landed);
                } else {
                    // Saved here since the scan: that text is not replaced, and the next
                    // rescan sees both sides changed.
                    phone.discard(&copy);
                    rep.kept += 1;
                }
            }
            // The mirror as it was scanned is what is recorded: a save that lands while the
            // file is being sent is still a change.
            Action::Push(rel) => match local.get(&rel) {
                Some(before) => {
                    let over = remote.get(&rel).copied();
                    all_landed &= send_and_record(phone, manifest, &mut rep, &rel, over, *before);
                }
                None => rep.failed += 1,
            },
            // Taken out above.
            Action::DeleteLocal(_) => {}
            Action::DeleteRemote(rel) => {
                if !goes_first(&rel, sends.iter()) && waits(manifest, local, &rel, all_landed) {
                    rep.kept += 1;
                } else if remote.get(&rel).is_some_and(|r| phone.remove(&rel, *r)) {
                    rep.removed += 1;
                    manifest.remove(&rel);
                } else {
                    rep.failed += 1;
                }
            }
            Action::Conflict(rel) => {
                if too_large(&rel) {
                    rep.kept += 1;
                    all_landed = false;
                    continue;
                }
                let theirs = incoming(&rel);
                let (Some(shared), Some(mine), Some(_)) = (
                    remote.get(&rel),
                    local.get(&rel),
                    phone.fetch(&rel, &theirs),
                ) else {
                    rep.failed += 1;
                    all_landed = false;
                    continue;
                };
                // Both sides hold the same bytes (a lost manifest, or the same edit made twice):
                // nothing to choose between, so no copy.
                if phone.same(&theirs, &rel) {
                    phone.discard(&theirs);
                    manifest.set(rel, *shared, *mine);
                    continue;
                }
                // Ours was changed here only where the record shows it. Where the two were
                // never agreed on, at a first sync, it may be old text nobody typed, which
                // must not go back over theirs.
                let ours_changed = manifest.get(&rel).is_some_and(|(_, was)| was != *mine);
                let copy = unused_copy(phone, remote, local, &rel, date);
                all_landed &= if ours_changed {
                    keep_ours(
                        phone,
                        manifest,
                        &mut rep,
                        (&rel, *shared, *mine),
                        &theirs,
                        &copy,
                    )
                } else {
                    keep_theirs(
                        phone,
                        manifest,
                        &mut rep,
                        (&rel, *shared, *mine),
                        &theirs,
                        &copy,
                    )
                };
            }
        }
    }
    if phone.keep(manifest) {
        Ok(rep)
    } else {
        Err(RescanError::Record)
    }
}

/// Moves those of `deleted` that still look as scanned to the Trash, and records what went.
fn trash_deleted(
    phone: &mut impl Phone,
    local: &BTreeMap<String, Stamp>,
    manifest: &mut Manifest,
    rep: &mut Report,
    deleted: &[String],
) {
    let mut unchanged = Vec::with_capacity(deleted.len());
    for rel in deleted {
        if phone.stamp(rel) == local.get(rel).copied() {
            unchanged.push(rel.as_str());
        } else {
            rep.kept += 1;
        }
    }
    if unchanged.is_empty() {
        return;
    }
    for (rel, went) in unchanged.iter().zip(phone.trash(&unchanged)) {
        if went {
            rep.removed += 1;
            manifest.remove(rel);
        } else {
            rep.failed += 1;
        }
    }
}

/// Sends the mirror's `rel`, as it looked at `before`, over the shared file `over`, and records it.
/// False when it did not land.
fn send_and_record(
    phone: &mut impl Phone,
    manifest: &mut Manifest,
    rep: &mut Report,
    rel: &str,
    over: Option<Stamp>,
    before: Stamp,
) -> bool {
    match phone.send(rel, over) {
        Sent::Landed(shared) => {
            rep.pushed += 1;
            manifest.set(rel, shared, before);
            return true;
        }
        Sent::Kept => rep.kept += 1,
        Sent::Failed => rep.failed += 1,
    }
    false
}

/// Both sides changed since they were agreed on: ours stays under `rel` and goes out, the folder's
/// text (fetched to `theirs`) is kept in `copy`. False when something did not land.
fn keep_ours(
    phone: &mut impl Phone,
    manifest: &mut Manifest,
    rep: &mut Report,
    (rel, shared, mine): (&str, Stamp, Stamp),
    theirs: &str,
    copy: &str,
) -> bool {
    if !phone.place(theirs, copy, None) {
        phone.discard(theirs);
        rep.failed += 1;
        return false;
    }
    rep.conflicts += 1;
    // Ours is still to be sent, should it not get out now, and a kill on the way leaves a record
    // that already does not call it agreed on.
    manifest.set_unsent(rel, shared, NEVER);
    // Theirs is in the folder under the copy's name before ours takes its place.
    let Some(kept) = phone.stamp(copy) else {
        return false;
    };
    send_and_record(phone, manifest, rep, copy, None, kept)
        && send_and_record(phone, manifest, rep, rel, Some(shared), mine)
}

/// Other text on both sides that was never agreed on: the folder's (fetched to `theirs`) takes the
/// name, and ours is kept in `copy` and sent. False when something did not land.
fn keep_theirs(
    phone: &mut impl Phone,
    manifest: &mut Manifest,
    rep: &mut Report,
    (rel, shared, mine): (&str, Stamp, Stamp),
    theirs: &str,
    copy: &str,
) -> bool {
    // Ours is in the copy before theirs takes its place, so there is no moment with neither,
    // and none with no note under the name.
    // Saved here since the scan: the next rescan looks at that text.
    if phone.stamp(rel) != Some(mine) {
        phone.discard(theirs);
        rep.kept += 1;
        return false;
    }
    let kept = phone.copy(rel, copy);
    let landed = phone.stamp(theirs);
    let (Some(kept), Some(landed)) = (kept, landed) else {
        phone.discard(theirs);
        rep.failed += 1;
        return false;
    };
    if !phone.place(theirs, rel, Some(mine)) {
        // Saved in this very moment. The copy stays: it is a note now, and may be typed into.
        phone.discard(theirs);
        rep.kept += 1;
        return false;
    }
    rep.conflicts += 1;
    manifest.set(rel, shared, landed);
    send_and_record(phone, manifest, rep, copy, None, kept)
}

/// Where the shared file `rel` arrives before it takes a name: a file [`is_temp`] knows, so it
/// is never taken for a note or sent back.
fn incoming(rel: &str) -> String {
    format!("{rel}.delu-part")
}

/// A conflict copy's name for `rel` that neither side holds, in any case: the folder's storage
/// takes two cases of a name for one file.
fn unused_copy(
    phone: &mut impl Phone,
    remote: &BTreeMap<String, Stamp>,
    local: &BTreeMap<String, Stamp>,
    rel: &str,
    date: &str,
) -> String {
    let taken: BTreeSet<String> = remote
        .keys()
        .chain(local.keys())
        .map(|k| k.to_lowercase())
        .collect();
    free_copy_name(rel, "shared folder", date, |name| {
        taken.contains(&name.to_lowercase()) || phone.stamp(name).is_some()
    })
}

/// What to do with one relative path.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Action {
    /// Copy the shared file into the mirror.
    Pull(String),
    /// Copy the mirror's file to the shared folder.
    Push(String),
    /// The shared file was removed and the mirror's copy is unchanged: remove it from the mirror.
    DeleteLocal(String),
    /// The mirror's file was removed and the shared copy is unchanged: remove it from the shared folder.
    DeleteRemote(String),
    /// The two sides hold, or may hold, different text and neither is known to be the older.
    /// Where the record shows the mirror's file changed, it keeps the name and is sent, and the
    /// shared one is saved beside it as a copy. Otherwise the shared one takes the name, and the
    /// mirror's is saved as the copy and sent.
    Conflict(String),
}

/// The stamp recorded for a shared file that was never seen: no file has it.
const NEVER: Stamp = Stamp::new(u64::MAX, u64::MAX);

/// Both sides' stamps at the last sync, per relative path.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Manifest {
    entries: BTreeMap<String, (Stamp, Stamp)>,
    /// Files whose two sides may not hold the same text: ours was never sent (a conflict), or
    /// the folder's copy was being changed and nothing says it was.
    unsent: BTreeSet<String>,
}

impl Manifest {
    /// Records that `rel` looked like `remote` in the shared folder and `local` in the mirror,
    /// holding the same text.
    pub fn set(&mut self, rel: impl Into<String>, remote: Stamp, local: Stamp) {
        let rel = rel.into();
        self.unsent.remove(&rel);
        self.entries.insert(rel, (remote, local));
    }

    /// Records that the two sides of `rel` may differ: it looked like `remote` in the shared
    /// folder and like `local` in the mirror, and ours was not sent. The next rescan settles it.
    pub fn set_unsent(&mut self, rel: impl Into<String>, remote: Stamp, local: Stamp) {
        let rel = rel.into();
        self.unsent.insert(rel.clone());
        self.entries.insert(rel, (remote, local));
    }

    /// Forgets `rel`.
    pub fn remove(&mut self, rel: &str) {
        self.unsent.remove(rel);
        self.entries.remove(rel);
    }

    /// Stops calling `rel` agreed on, as [`set_unsent`](Self::set_unsent) does. True when that
    /// changed the record.
    fn doubt(&mut self, rel: &str) -> bool {
        self.entries.contains_key(rel) && self.unsent.insert(rel.to_owned())
    }

    /// The record to start from when the folder is chosen again: nothing is known of the folder's
    /// files, so the next rescan joins the two sides and removes nothing. What is kept is which
    /// files were written here. One that was not takes the folder's text, and is sent if the
    /// folder lacks it. One that was goes out while the folder's still looks as last seen; if
    /// that changed there too, both are kept and ours is sent.
    #[must_use]
    pub fn forgotten(&self, local: &BTreeMap<String, Stamp>) -> Self {
        let mut next = Self::default();
        for (rel, now) in local {
            let Some((remote, was)) = self.get(rel) else {
                continue;
            };
            if was != *now {
                // A stamp no file has: ours reads as written here.
                next.set_unsent(rel.as_str(), remote, NEVER);
            } else if self.unsent.contains(rel) {
                next.set_unsent(rel.as_str(), remote, was);
            } else {
                next.set(rel.as_str(), NEVER, was);
            }
        }
        next
    }

    /// How many changes of the mirror `local` the folder does not hold: files written, and files
    /// removed, since the last sync.
    pub fn pending(&self, local: &BTreeMap<String, Stamp>) -> usize {
        let written = local.iter().filter(|(rel, now)| self.unagreed(rel, **now));
        let removed = self.removed(local);
        written.count() + removed.count()
    }

    /// The files of the folder, as last seen, that the mirror `local` no longer has.
    fn removed<'a>(
        &'a self,
        local: &'a BTreeMap<String, Stamp>,
    ) -> impl Iterator<Item = (&'a String, Stamp)> {
        self.entries
            .iter()
            .filter(|(rel, (shared, _))| !local.contains_key(*rel) && *shared != NEVER)
            .map(|(rel, (shared, _))| (rel, *shared))
    }

    /// Whether the mirror's `rel`, looking like `now`, is not what was agreed on.
    fn unagreed(&self, rel: &str, now: Stamp) -> bool {
        self.unsent.contains(rel)
            || self
                .get(rel)
                .is_none_or(|(shared, was)| shared == NEVER || was != now)
    }

    fn retain(&mut self, keep: impl Fn(&str) -> bool) {
        self.entries.retain(|rel, _| keep(rel));
        self.unsent.retain(|rel| keep(rel));
    }

    /// The stamps recorded for `rel`: `(remote, local)`.
    pub fn get(&self, rel: &str) -> Option<(Stamp, Stamp)> {
        self.entries.get(rel).copied()
    }

    /// Number of files recorded.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// True when nothing is recorded.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Parses the text [`Manifest`]'s `Display` writes. Lines that do not parse are skipped,
    /// leaving those files with no entry: present on both sides with the same stamp they
    /// count as settled, with differing stamps they conflict (never overwritten).
    pub fn parse(text: &str) -> Self {
        let mut m = Self::default();
        for line in text.lines() {
            let mut it = line.split('\t');
            let nums: Vec<u64> = it.by_ref().take(4).filter_map(|s| s.parse().ok()).collect();
            let (Some(rel), [rm, rs, lm, ls]) = (it.next(), nums.as_slice()) else {
                continue;
            };
            let (remote, local) = (Stamp::new(*rm, *rs), Stamp::new(*lm, *ls));
            if it.next() == Some("unsent") {
                m.set_unsent(rel, remote, local);
            } else {
                m.set(rel, remote, local);
            }
        }
        m
    }
}

impl fmt::Display for Manifest {
    /// One file per line: four numbers (remote mtime and size, local mtime and size), the path,
    /// and `unsent` after a conflict, tab by tab.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (rel, (r, l)) in &self.entries {
            let unsent = if self.unsent.contains(rel) {
                "\tunsent"
            } else {
                ""
            };
            writeln!(
                f,
                "{}\t{}\t{}\t{}\t{rel}{unsent}",
                r.mtime_ms, r.size, l.mtime_ms, l.size
            )?;
        }
        Ok(())
    }
}

/// The actions that bring the shared folder and its mirror together. A file counts as changed
/// when its stamp differs from the one the manifest holds. A file present on both sides with
/// no manifest entry and the same stamp on both sides is already in sync and plans nothing
/// (B10 C03-08). Nothing is ever overwritten when both sides changed: that is a
/// [`Action::Conflict`].
pub fn plan(
    remote: &BTreeMap<String, Stamp>,
    local: &BTreeMap<String, Stamp>,
    manifest: &Manifest,
) -> Vec<Action> {
    let paths: BTreeSet<&String> = remote
        .keys()
        .chain(local.keys())
        .chain(manifest.entries.keys())
        .collect();
    let mut out = Vec::new();
    for rel in paths {
        let (r, l, m) = (remote.get(rel), local.get(rel), manifest.entries.get(rel));
        let r_changed = m.is_none_or(|m| r != Some(&m.0));
        // Text never sent counts as changed once the folder's changes under it.
        let unsent = manifest.unsent.contains(rel.as_str());
        let l_changed = m.is_none_or(|m| l != Some(&m.1)) || (r_changed && unsent);
        // Whether the folder's copy was ever seen: not for a folder chosen again.
        let seen = m.is_some_and(|m| m.0 != NEVER);
        let rel = rel.clone();
        match (r, l) {
            (Some(_), None) if m.is_none() || r_changed => out.push(Action::Pull(rel)),
            (Some(_), None) => out.push(Action::DeleteRemote(rel)),
            (None, Some(_)) if !seen || l_changed => out.push(Action::Push(rel)),
            (None, Some(_)) => out.push(Action::DeleteLocal(rel)),
            (Some(rv), Some(lv)) if m.is_none() && rv == lv => {}
            (Some(_), Some(_)) => match (r_changed, l_changed) {
                // Left differing by an older build, or by a send that did not go through.
                (false, false) if unsent => out.push(Action::Conflict(rel)),
                (false, false) => {}
                (true, false) => out.push(Action::Pull(rel)),
                (false, true) => out.push(Action::Push(rel)),
                (true, true) => out.push(Action::Conflict(rel)),
            },
            (None, None) => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(m: u64) -> Stamp {
        Stamp::new(m, m)
    }
    fn map(items: &[(&str, u64)]) -> BTreeMap<String, Stamp> {
        items
            .iter()
            .map(|(k, m)| ((*k).to_owned(), s(*m)))
            .collect()
    }
    fn synced(items: &[(&str, u64, u64)]) -> Manifest {
        let mut m = Manifest::default();
        for (k, r, l) in items {
            m.set(*k, s(*r), s(*l));
        }
        m
    }

    #[test]
    fn new_files_move_to_the_other_side() {
        let a = plan(
            &map(&[("r.md", 1)]),
            &map(&[("l.md", 2)]),
            &Manifest::default(),
        );
        assert_eq!(
            a,
            vec![Action::Push("l.md".into()), Action::Pull("r.md".into())]
        );
    }

    #[test]
    fn one_sided_edits_flow_across() {
        let m = synced(&[("a.md", 1, 1), ("b.md", 1, 1)]);
        let a = plan(
            &map(&[("a.md", 2), ("b.md", 1)]),
            &map(&[("a.md", 1), ("b.md", 3)]),
            &m,
        );
        assert_eq!(
            a,
            vec![Action::Pull("a.md".into()), Action::Push("b.md".into())]
        );
    }

    #[test]
    fn both_edited_is_a_conflict_and_nothing_is_overwritten() {
        let m = synced(&[("a.md", 1, 1)]);
        let a = plan(&map(&[("a.md", 2)]), &map(&[("a.md", 3)]), &m);
        assert_eq!(a, vec![Action::Conflict("a.md".into())]);
    }

    #[test]
    fn deletions_follow_only_when_the_other_side_is_unchanged() {
        let m = synced(&[("a.md", 1, 1), ("b.md", 1, 1), ("c.md", 1, 1)]);
        // a: gone remotely, untouched locally. b: gone locally, untouched remotely. c: gone remotely, edited locally.
        let a = plan(&map(&[("b.md", 1)]), &map(&[("a.md", 1), ("c.md", 9)]), &m);
        assert_eq!(
            a,
            vec![
                Action::DeleteLocal("a.md".into()),
                Action::DeleteRemote("b.md".into()),
                Action::Push("c.md".into())
            ]
        );
    }

    #[test]
    fn pending_counts_what_the_folder_does_not_hold() {
        let mut m = synced(&[("same.md", 1, 1), ("edited.md", 1, 1), ("gone.md", 1, 1)]);
        m.set_unsent("kept.md", s(2), s(2));
        let local = map(&[
            ("same.md", 1),
            ("edited.md", 3),
            ("kept.md", 2),
            ("new.md", 4),
        ]);
        assert_eq!(m.pending(&local), 4);
        assert_eq!(Manifest::default().pending(&BTreeMap::new()), 0);
        // Forgotten, nothing reads as deleted, and what was written here is told apart.
        let next = m.forgotten(&local);
        assert_eq!(next.len(), 3);
        assert_eq!(next.get("same.md"), Some((NEVER, s(1))));
        assert_eq!(next.get("edited.md"), Some((s(1), NEVER)));
        assert_eq!(next.get("kept.md"), Some((s(2), s(2))));
        // The folder is not known to hold any of them, forgotten once or twice.
        assert_eq!(next.pending(&local), 4);
        assert_eq!(next.forgotten(&local), next);
        // Only those the folder was seen to hold read as removed.
        assert_eq!(next.pending(&BTreeMap::new()), 2);
    }

    #[test]
    fn a_settled_folder_plans_nothing() {
        let m = synced(&[("a.md", 1, 4)]);
        let remote = map(&[("a.md", 1)]);
        let local = map(&[("a.md", 4)]);
        assert_eq!(plan(&remote, &local, &m).len(), 0);
    }

    #[test]
    fn a_file_on_both_sides_with_no_entry_and_equal_stamps_is_settled() {
        // B10 C03-08: a lost manifest line must not turn identical files into conflicts.
        let a = plan(
            &map(&[("a.md", 7)]),
            &map(&[("a.md", 7)]),
            &Manifest::default(),
        );
        assert_eq!(a.len(), 0);
        let differing = plan(
            &map(&[("a.md", 7)]),
            &map(&[("a.md", 9)]),
            &Manifest::default(),
        );
        assert_eq!(differing, vec![Action::Conflict("a.md".into())]);
    }

    /// A folder that keeps the contract: it replaces and removes only what looks as expected.
    #[derive(Default)]
    struct Folder {
        files: BTreeMap<String, Stamp>,
        /// Every change asked for, in order.
        asked: Vec<String>,
        /// Sends fail: a full disk, a withdrawn permission.
        full: bool,
        clock: u64,
    }

    impl Folder {
        fn holding(files: &[(&str, u64)]) -> Self {
            Self {
                files: map(files),
                clock: 100,
                ..Self::default()
            }
        }
    }

    impl SharedFolder for Folder {
        fn send(&mut self, rel: &str, over: Option<Stamp>) -> Sent {
            self.asked.push(format!("send {rel}"));
            if self.full {
                return Sent::Failed;
            }
            if self.files.get(rel).is_some_and(|now| Some(*now) != over) {
                return Sent::Kept;
            }
            self.clock += 1;
            self.files.insert(rel.to_owned(), s(self.clock));
            Sent::Landed(s(self.clock))
        }

        fn remove(&mut self, rel: &str, over: Stamp) -> bool {
            self.asked.push(format!("remove {rel}"));
            if self.files.get(rel).is_some_and(|now| *now != over) {
                return false;
            }
            self.files.remove(rel);
            true
        }

        fn keep(&mut self, _: &Manifest) -> bool {
            true
        }
    }

    #[test]
    fn a_save_reaches_the_folder_and_a_settled_mirror_asks_nothing() {
        let mut m = synced(&[("a.md", 1, 1), ("b.md", 1, 1)]);
        let mut folder = Folder::holding(&[("a.md", 1), ("b.md", 1)]);
        let settled = map(&[("a.md", 1), ("b.md", 1)]);
        assert_eq!(
            write_back(&mut folder, &settled, &mut m),
            WrittenBack::default()
        );
        assert_eq!(folder.asked, [""; 0]);
        // a edited, b deleted and c new in the app.
        let local = map(&[("a.md", 2), ("c.md", 3)]);
        let done = write_back(&mut folder, &local, &mut m);
        assert_eq!((done.sent, done.removed), (2, 1));
        assert_eq!(folder.asked, ["send a.md", "send c.md", "remove b.md"]);
        assert_eq!(folder.files.keys().collect::<Vec<_>>(), ["a.md", "c.md"]);
        // And once it is there, nothing more.
        folder.asked.clear();
        write_back(&mut folder, &local, &mut m);
        assert_eq!(folder.asked, [""; 0]);
    }

    #[test]
    fn what_another_app_changed_is_left_alone() {
        let mut m = synced(&[
            ("edited.md", 1, 1),
            ("deleted.md", 1, 1),
            ("theirs.md", 1, 1),
        ]);
        let was = m.clone();
        let mut folder = Folder::holding(&[("edited.md", 2), ("deleted.md", 2), ("theirs.md", 2)]);
        let done = write_back(
            &mut folder,
            &map(&[("edited.md", 3), ("theirs.md", 1)]),
            &mut m,
        );
        assert_eq!((done.sent, done.removed, done.kept), (0, 0, 1));
        assert_eq!(
            folder.files,
            map(&[("deleted.md", 2), ("edited.md", 2), ("theirs.md", 2)])
        );
        // Nothing new is recorded, so the rescan still sees both sides changed.
        for rel in ["edited.md", "deleted.md", "theirs.md"] {
            assert_eq!(m.get(rel), was.get(rel), "{rel}");
        }
    }

    #[test]
    fn a_save_during_a_push_is_sent_next_and_is_no_conflict() {
        let mut m = synced(&[("a.md", 1, 1)]);
        let mut folder = Folder::holding(&[("a.md", 1)]);
        // What is recorded is the mirror as it was before the copy ...
        write_back(&mut folder, &map(&[("a.md", 5)]), &mut m);
        // ... so a save made while it was copied still shows as a change, over our own file.
        let done = write_back(&mut folder, &map(&[("a.md", 6)]), &mut m);
        assert_eq!((done.sent, done.kept), (1, 0));
    }

    #[test]
    fn a_rename_keeps_the_old_file_until_the_new_one_is_there() {
        let mut m = synced(&[("old.md", 1, 1)]);
        let mut folder = Folder::holding(&[("old.md", 1)]);
        folder.full = true;
        let done = write_back(&mut folder, &map(&[("new.md", 1)]), &mut m);
        assert_eq!(done.failed, 1);
        assert_eq!(folder.files, map(&[("old.md", 1)]));
        folder.full = false;
        write_back(&mut folder, &map(&[("new.md", 1)]), &mut m);
        assert_eq!(folder.files.keys().collect::<Vec<_>>(), ["new.md"]);
    }

    #[test]
    fn a_change_of_case_removes_the_old_name_first() {
        for (old, new) in [("a.md", "A.md"), ("A.md", "a.md")] {
            let mut m = synced(&[(old, 1, 1)]);
            let mut folder = Folder::holding(&[(old, 1)]);
            write_back(&mut folder, &map(&[(new, 1)]), &mut m);
            assert_eq!(
                folder.asked,
                [format!("remove {old}"), format!("send {new}")]
            );
        }
    }

    #[test]
    fn files_the_app_is_still_writing_are_told_apart() {
        for temp in [
            "Note.md.0b6f3a1e-9c2d-4e5f-8a7b-1c2d3e4f5a6b.tmp",
            ".delu-tmp-812-3",
            "pic.png.delu-part",
        ] {
            assert!(is_temp(temp), "{temp}");
        }
        for kept in [
            "Note.md",
            "draft.tmp",
            "v1.2.tmp",
            "Note.md.0b6f3a1e-9c2d-4e5f-8a7b-1c2d3e4f5a6b",
            "Note.md.0b6f3a1e99c2d-4e5f-8a7b-1c2d3e4f5a6b.tmp",
        ] {
            assert!(!is_temp(kept), "{kept}");
        }
    }

    proptest::proptest! {
        /// Whatever the three views hold: a shared file that changed since the last sync is still
        /// there as it was, and only files that changed in the mirror are touched.
        #[test]
        fn writing_back_never_touches_what_changed_elsewhere(
            files in proptest::collection::vec(
                (
                    proptest::option::of(1u64..4),
                    proptest::option::of(1u64..4),
                    proptest::option::of((1u64..4, 1u64..4)),
                ),
                0..8,
            )
        ) {
            let (mut folder, mut local, mut m) =
                (Folder::holding(&[]), BTreeMap::new(), Manifest::default());
            for (i, (r, l, was)) in files.into_iter().enumerate() {
                let rel = format!("{i}.md");
                if let Some(r) = r {
                    folder.files.insert(rel.clone(), s(r));
                }
                if let Some(l) = l {
                    local.insert(rel.clone(), s(l));
                }
                if let Some((r, l)) = was {
                    m.set(rel, s(r), s(l));
                }
            }
            let (shared, was) = (folder.files.clone(), m.clone());
            write_back(&mut folder, &local, &mut m);
            for (rel, stamp) in &shared {
                let seen = was.get(rel);
                let changed_in_mirror = local.get(rel) != seen.map(|w| w.1).as_ref();
                if seen.map(|w| w.0) != Some(*stamp) || !changed_in_mirror {
                    proptest::prop_assert_eq!(folder.files.get(rel), Some(stamp), "{}", rel);
                }
            }
        }
    }

    #[test]
    fn manifest_round_trips_and_skips_bad_lines() {
        let m = synced(&[("dir/a b.md", 5, 7)]);
        let text = m.to_string();
        assert_eq!(Manifest::parse(&text), m);
        let mut unsent = m.clone();
        unsent.set_unsent("b.md", s(1), s(2));
        assert_eq!(Manifest::parse(&unsent.to_string()), unsent);
        assert!(Manifest::parse("garbage\n1\t2\n").is_empty());
    }
}
