//! Planning a rescan of a shared folder (Android's Storage Access Framework, BRIEF section 4).
//!
//! The Storage Access Framework cannot be watched and its files are not paths, so the app keeps a
//! mirror of the folder in its own storage and, whenever the app opens, compares three views:
//! the shared folder (`remote`), the mirror (`local`) and what both looked like at the last sync
//! (the [`Manifest`]). [`plan`] turns them into [`Action`]s. It does no I/O: callers do the
//! copying, so it builds for `wasm32-unknown-unknown` and is tested on the host.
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
/// left never asks the folder anything.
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
        .entries
        .iter()
        .filter(|(rel, _)| !local.contains_key(*rel))
        .map(|(rel, (shared, _))| (rel.clone(), *shared))
        .collect();
    // A name that only changed its case is the same file to a phone's storage: the old one goes
    // first, or the new one would be written beside it under another name.
    let (first, last): (Vec<_>, Vec<_>) = gone.into_iter().partition(|(old, _)| {
        send.iter()
            .any(|(new, _)| new.to_lowercase() == old.to_lowercase())
    });
    let mut done = WrittenBack::default();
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
    // A removal may be half of a rename or a move: the old file stays until the new one is there.
    if all_landed {
        for old in last {
            remove(folder, manifest, &mut done, old);
        }
    }
    done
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
    /// Both sides changed: keep the mirror's file and save the shared one beside it as a copy.
    Conflict(String),
}

/// Both sides' stamps at the last sync, per relative path.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Manifest {
    entries: BTreeMap<String, (Stamp, Stamp)>,
}

impl Manifest {
    /// Records that `rel` looked like `remote` in the shared folder and `local` in the mirror.
    pub fn set(&mut self, rel: impl Into<String>, remote: Stamp, local: Stamp) {
        self.entries.insert(rel.into(), (remote, local));
    }

    /// Forgets `rel`.
    pub fn remove(&mut self, rel: &str) {
        self.entries.remove(rel);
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
            m.set(rel, Stamp::new(*rm, *rs), Stamp::new(*lm, *ls));
        }
        m
    }
}

impl fmt::Display for Manifest {
    /// One file per line: four numbers (remote mtime and size, local mtime and size), a tab, the path.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (rel, (r, l)) in &self.entries {
            writeln!(
                f,
                "{}\t{}\t{}\t{}\t{rel}",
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
        let l_changed = m.is_none_or(|m| l != Some(&m.1));
        let rel = rel.clone();
        match (r, l) {
            (Some(_), None) if m.is_none() || r_changed => out.push(Action::Pull(rel)),
            (Some(_), None) => out.push(Action::DeleteRemote(rel)),
            (None, Some(_)) if m.is_none() || l_changed => out.push(Action::Push(rel)),
            (None, Some(_)) => out.push(Action::DeleteLocal(rel)),
            (Some(rv), Some(lv)) if m.is_none() && rv == lv => {}
            (Some(_), Some(_)) => match (r_changed, l_changed) {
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
        // Nothing is recorded, so the rescan still sees both sides changed.
        assert_eq!(m, was);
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
        assert!(Manifest::parse("garbage\n1\t2\n").is_empty());
    }
}
