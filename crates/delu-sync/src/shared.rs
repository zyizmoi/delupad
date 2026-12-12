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

    #[test]
    fn manifest_round_trips_and_skips_bad_lines() {
        let m = synced(&[("dir/a b.md", 5, 7)]);
        let text = m.to_string();
        assert_eq!(Manifest::parse(&text), m);
        assert!(Manifest::parse("garbage\n1\t2\n").is_empty());
    }
}
