//! Merging two diverged trees with Delu's rules, path by path.
//!
//! Git's own merge is not used: it would report conflicts and write markers into notes. Every
//! path that both sides changed goes through [`delu_sync::classify`] instead.

use std::collections::{BTreeMap, BTreeSet};

use delu_sync::planner::{
    FileState, FileStates, PathPlan, PlannedAction, PlannedConflict, PlannerError, PlannerNames,
    plan_paths,
};
use git2::build::TreeUpdateBuilder;
use git2::{FileMode, ObjectType, Oid, Repository, Tree, TreeWalkMode, TreeWalkResult};

use crate::Error;
use crate::report::{ConflictKind, ConflictNotice};
/// A file in a tree: blob id and git file mode.
type Entry = (Oid, i32);
type Files = BTreeMap<String, Entry>;

/// A tree's files: those with UTF-8 paths, merged by path, and those whose path is not UTF-8
/// (by lossy name), which are never merged: this device's version stays.
struct Listed {
    files: Files,
    odd: BTreeMap<String, Entry>,
}

/// The device names merges are ordered by, and the date conflict copies are
/// built from.
pub(crate) struct Names<'a> {
    /// This device's name ("ours").
    pub(crate) our_device: &'a str,
    /// The device that made the other side's changes.
    pub(crate) their_device: &'a str,
    /// Today, `YYYY-MM-DD`.
    pub(crate) date: &'a str,
}

/// The merged tree and what happened on the way.
pub(crate) struct Merged {
    pub(crate) tree: Oid,
    pub(crate) paths: Vec<String>,
    pub(crate) conflicts: Vec<ConflictNotice>,
    /// Clash paths with both sides' bytes, for snapshots before the write
    /// (the sync report takes just the paths).
    pub(crate) clashes: Vec<(String, Vec<u8>, Vec<u8>)>,
}

/// The accumulated result of applying planner decisions to a tree update.
#[derive(Default)]
struct Applied {
    edits: Vec<Edit>,
    merged: Vec<String>,
    conflicts: Vec<ConflictNotice>,
    clashes: Vec<(String, Vec<u8>, Vec<u8>)>,
}

fn files(tree: Option<&Tree<'_>>) -> Result<Listed, Error> {
    let mut out = Listed {
        files: Files::new(),
        odd: BTreeMap::new(),
    };
    let Some(tree) = tree else {
        return Ok(out);
    };
    tree.walk(TreeWalkMode::PreOrder, |root, entry| {
        if entry.kind() != Some(ObjectType::Blob) {
            return TreeWalkResult::Ok;
        }
        let e = (entry.id(), entry.filemode());
        if let Ok(name) = entry.name() {
            out.files.insert(format!("{root}{name}"), e);
        } else {
            // A name from another system (Latin-1, say): carried through untouched, never a
            // reason to stop every future merge.
            let name = String::from_utf8_lossy(entry.name_bytes());
            out.odd.insert(format!("{root}{name}"), e);
        }
        TreeWalkResult::Ok
    })?;
    Ok(out)
}

fn mode(m: i32) -> FileMode {
    match m {
        0o100_755 => FileMode::BlobExecutable,
        0o120_000 => FileMode::Link,
        _ => FileMode::Blob,
    }
}

/// The blob as UTF-8, or `None` for a non-UTF-8 file.
///
/// This is the UTF-16 refusal boundary: a note
/// that does not decode as UTF-8 is never partially merged and never rewritten. `merge_trees`
/// keeps both sides with a conflict copy instead. Never lossy-decode here.
fn text(repo: &Repository, id: Oid) -> Result<Option<String>, Error> {
    Ok(String::from_utf8(repo.find_blob(id)?.content().to_vec()).ok())
}

enum Edit {
    Put(String, Oid, i32),
    Remove(String),
}

/// Loads planner text from git blobs on demand (both-changed paths only).
struct GitLoader<'r> {
    repo: &'r Repository,
    base_files: &'r Files,
    ours_files: &'r Files,
    theirs_files: &'r Files,
}

impl delu_sync::planner::TextLoader for GitLoader<'_> {
    fn text(&self, side: delu_sync::planner::Side, path: &str) -> Option<String> {
        let tree_files = match side {
            delu_sync::planner::Side::Base => self.base_files,
            delu_sync::planner::Side::Ours => self.ours_files,
            delu_sync::planner::Side::Theirs => self.theirs_files,
            _ => return None,
        };
        let (id, _) = tree_files.get(path)?;
        text(self.repo, *id).ok().flatten()
    }
}

/// Conflict notices for non-UTF-8 paths: this device's version stays
/// (the tree is built on ours), and a change on the other side is
/// reported as `NameNotUtf8`.
fn odd_name_conflicts(lb: &Listed, lo: &Listed, lt: &Listed) -> Vec<ConflictNotice> {
    let odd: BTreeSet<&String> = lo.odd.keys().chain(lt.odd.keys()).collect();
    let mut conflicts = Vec::new();
    for name in odd {
        if lo.odd.get(name) != lt.odd.get(name) && lt.odd.get(name) != lb.odd.get(name) {
            conflicts.push(ConflictNotice {
                path: name.clone(),
                kind: ConflictKind::NameNotUtf8,
                copy: None,
            });
        }
    }
    conflicts
}

/// Three-way merges `ours` and `theirs` against `base` (`None` for unrelated histories, which
/// merges as if both sides had added every file) and writes the result tree. The per-path
/// decisions come from the pure planner in `delu-sync` (§7.4); this function only adapts
/// git trees to planner states and applies the plans.
pub(crate) fn merge_trees(
    repo: &Repository,
    base: Option<&Tree<'_>>,
    ours: &Tree<'_>,
    theirs: &Tree<'_>,
    names: &Names<'_>,
) -> Result<Merged, Error> {
    let (lb, lo, lt) = (files(base)?, files(Some(ours))?, files(Some(theirs))?);
    let mut conflicts = odd_name_conflicts(&lb, &lo, &lt);
    let (b, o, t) = (lb.files, lo.files, lt.files);
    let states = |tree_files: &Files| {
        let mut out = FileStates::new();
        for (path, (id, entry_mode)) in tree_files {
            out.insert(path.clone(), FileState::new(format!("{id}:{entry_mode}")));
        }
        out
    };
    let loader = GitLoader {
        repo,
        base_files: &b,
        ours_files: &o,
        theirs_files: &t,
    };
    let plans = plan_paths(
        &states(&b),
        &states(&o),
        &states(&t),
        &PlannerNames {
            our_device: names.our_device,
            their_device: names.their_device,
            date: names.date,
        },
        &loader,
    )
    .map_err(|e| match e {
        PlannerError::Annotation(inner) => Error::Merge(inner),
    })?;
    let mut applied = Applied::default();
    apply_plans(repo, &plans, &o, &t, &mut applied)?;
    let Applied {
        edits,
        merged,
        conflicts: plan_conflicts,
        clashes,
    } = applied;
    conflicts.extend(plan_conflicts);
    let mut builder = TreeUpdateBuilder::new();
    for edit in &edits {
        match edit {
            Edit::Put(path, id, m) => {
                builder.upsert(path, *id, mode(*m));
            }
            Edit::Remove(path) => {
                builder.remove(path);
            }
        }
    }
    let tree = builder.create_updated(repo, ours)?;
    Ok(Merged {
        tree,
        paths: merged,
        conflicts,
        clashes,
    })
}

/// Applies planner decisions to tree edits, recording merged paths, clash
/// paths and conflict notices into `out`.
fn apply_plans(
    repo: &Repository,
    plans: &[PathPlan],
    o: &Files,
    t: &Files,
    out: &mut Applied,
) -> Result<(), Error> {
    for plan in plans {
        let copy_path = match &plan.action {
            PlannedAction::ConflictCopy { copy_path, .. }
            | PlannedAction::SetAside { copy_path } => Some(copy_path.clone()),
            _ => None,
        };
        if let Some(kind) = plan.conflict {
            out.conflicts.push(ConflictNotice {
                path: plan.path.clone(),
                kind: match kind {
                    PlannedConflict::EditedAndDeleted => ConflictKind::EditedAndDeleted,
                    PlannedConflict::FileEditedOnBoth | _ => ConflictKind::FileEditedOnBoth,
                },
                copy: copy_path,
            });
        }
        match &plan.action {
            PlannedAction::TakeTheirs => match t.get(&plan.path) {
                Some((id, m)) => out.edits.push(Edit::Put(plan.path.clone(), *id, *m)),
                None => out.edits.push(Edit::Remove(plan.path.clone())),
            },
            PlannedAction::Merged(content) => {
                let omode = o.get(&plan.path).map_or(0o100_644, |e| e.1);
                out.edits.push(Edit::Put(
                    plan.path.clone(),
                    repo.blob(content.as_bytes())?,
                    omode,
                ));
                out.merged.push(plan.path.clone());
                if !plan.clash_spans.is_empty()
                    && let Some(pair) = clash_pair(repo, o, t, &plan.path)
                {
                    out.clashes.push(pair);
                }
            }
            PlannedAction::ConflictCopy {
                merged_text,
                copy_path,
            } => {
                if let Some(content) = merged_text {
                    let omode = o.get(&plan.path).map_or(0o100_644, |e| e.1);
                    out.edits.push(Edit::Put(
                        plan.path.clone(),
                        repo.blob(content.as_bytes())?,
                        omode,
                    ));
                    out.merged.push(plan.path.clone());
                }
                if let Some((tid, tmode)) = t.get(&plan.path) {
                    out.edits.push(Edit::Put(copy_path.clone(), *tid, *tmode));
                }
            }
            PlannedAction::SetAside { copy_path } => {
                if let Some((id, m)) = o.get(&plan.path) {
                    out.edits.push(Edit::Put(copy_path.clone(), *id, *m));
                }
                if let Some((id, m)) = t.get(&plan.path) {
                    out.edits.push(Edit::Put(plan.path.clone(), *id, *m));
                    out.merged.push(plan.path.clone());
                }
            }
            PlannedAction::KeepOurs | _ => {}
        }
    }
    Ok(())
}

/// Both sides' bytes for a merged path whose text keeps a clash pair, for
/// snapshots before the write; `None` for clean merges and one-sided paths.
/// Blob read failures skip the snapshot, never the merge.
fn clash_pair(
    repo: &Repository,
    ours: &Files,
    theirs: &Files,
    path: &str,
) -> Option<(String, Vec<u8>, Vec<u8>)> {
    let (oid, _) = ours.get(path)?;
    let (tid, _) = theirs.get(path)?;
    Some((
        path.to_string(),
        repo.find_blob(*oid).ok()?.content().to_vec(),
        repo.find_blob(*tid).ok()?.content().to_vec(),
    ))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn tree_with<'r>(repo: &'r Repository, entries: &[(&[u8], &[u8])]) -> Tree<'r> {
        let mut tb = repo.treebuilder(None).unwrap();
        for (name, body) in entries {
            let blob = repo.blob(body).unwrap();
            tb.insert(name.to_vec(), blob, 0o100_644).unwrap();
        }
        repo.find_tree(tb.write().unwrap()).unwrap()
    }

    #[test]
    fn a_name_that_is_not_utf8_never_stops_the_merge() {
        let dir = tempfile::tempdir().unwrap();
        let repo = Repository::init(dir.path()).unwrap();
        let latin1: &[u8] = b"caf\xe9.md";
        let base = tree_with(&repo, &[(b"a.md", b"a\n"), (latin1, b"one\n")]);
        let ours = tree_with(&repo, &[(b"a.md", b"a\nours\n"), (latin1, b"one\n")]);
        let theirs = tree_with(&repo, &[(b"a.md", b"a\n"), (latin1, b"two\n")]);
        let names = Names {
            our_device: "laptop",
            their_device: "phone",
            date: "2026-12-04",
        };
        let m = merge_trees(&repo, Some(&base), &ours, &theirs, &names).unwrap();
        assert_eq!(m.conflicts.len(), 1);
        assert_eq!(m.conflicts[0].kind, ConflictKind::NameNotUtf8);
        // This device's version of the odd file stays, and the rest merged.
        let tree = repo.find_tree(m.tree).unwrap();
        let odd = tree.iter().find(|e| e.name_bytes() == latin1).unwrap();
        assert_eq!(repo.find_blob(odd.id()).unwrap().content(), b"one\n");
    }
}
