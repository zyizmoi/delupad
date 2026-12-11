//! Merging two diverged trees with Delu's rules, path by path.
//!
//! Git's own merge is not used: it would report conflicts and write markers into notes. Every
//! path that both sides changed goes through [`delu_sync::classify`] instead.

use std::collections::BTreeMap;

use delu_sync::planner::{
    FileState, FileStates, PlannedAction, PlannedConflict, PlannerError, PlannerNames, plan_paths,
};
use git2::build::TreeUpdateBuilder;
use git2::{FileMode, ObjectType, Oid, Repository, Tree, TreeWalkMode, TreeWalkResult};

use crate::Error;
use crate::report::{ConflictKind, ConflictNotice};
/// A file in a tree: blob id and git file mode.
type Entry = (Oid, i32);
type Files = BTreeMap<String, Entry>;

/// The names that go into conflict copies.
pub(crate) struct Names<'a> {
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
}

fn files(tree: Option<&Tree<'_>>) -> Result<Files, Error> {
    let mut out = Files::new();
    let Some(tree) = tree else {
        return Ok(out);
    };
    let mut bad_name = None;
    tree.walk(TreeWalkMode::PreOrder, |root, entry| {
        if entry.kind() != Some(ObjectType::Blob) {
            return TreeWalkResult::Ok;
        }
        let Ok(name) = entry.name() else {
            bad_name = Some(String::from_utf8_lossy(entry.name_bytes()).into_owned());
            return TreeWalkResult::Abort;
        };
        out.insert(format!("{root}{name}"), (entry.id(), entry.filemode()));
        TreeWalkResult::Ok
    })?;
    match bad_name {
        Some(name) => Err(Error::Path(name)),
        None => Ok(out),
    }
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
/// This is the UTF-16 refusal boundary (`docs/architecture/note-envelope.md` §2): a note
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
    let (b, o, t) = (files(base)?, files(Some(ours))?, files(Some(theirs))?);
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
            their_device: names.their_device,
            date: names.date,
        },
        &loader,
    )
    .map_err(|e| match e {
        PlannerError::Annotation(inner) => Error::Merge(inner),
    })?;
    let mut edits = Vec::new();
    let mut merged = Vec::new();
    let mut conflicts = Vec::new();
    for plan in &plans {
        let copy_path = match &plan.action {
            PlannedAction::ConflictCopy { copy_path, .. } => Some(copy_path.clone()),
            _ => None,
        };
        if let Some(kind) = plan.conflict {
            conflicts.push(ConflictNotice {
                path: plan.path.clone(),
                kind: match kind {
                    PlannedConflict::EditedAndDeleted => ConflictKind::EditedAndDeleted,
                    PlannedConflict::SameTextEdited => ConflictKind::SameTextEdited,
                    PlannedConflict::FileEditedOnBoth | _ => ConflictKind::FileEditedOnBoth,
                },
                copy: copy_path,
            });
        }
        match &plan.action {
            PlannedAction::TakeTheirs => match t.get(&plan.path) {
                Some((id, m)) => edits.push(Edit::Put(plan.path.clone(), *id, *m)),
                None => edits.push(Edit::Remove(plan.path.clone())),
            },
            PlannedAction::Merged(content) => {
                let omode = o.get(&plan.path).map_or(0o100_644, |e| e.1);
                edits.push(Edit::Put(
                    plan.path.clone(),
                    repo.blob(content.as_bytes())?,
                    omode,
                ));
                merged.push(plan.path.clone());
            }
            PlannedAction::ConflictCopy {
                merged_text,
                copy_path,
            } => {
                if let Some(content) = merged_text {
                    let omode = o.get(&plan.path).map_or(0o100_644, |e| e.1);
                    edits.push(Edit::Put(
                        plan.path.clone(),
                        repo.blob(content.as_bytes())?,
                        omode,
                    ));
                    merged.push(plan.path.clone());
                }
                if let Some((tid, tmode)) = t.get(&plan.path) {
                    edits.push(Edit::Put(copy_path.clone(), *tid, *tmode));
                }
            }
            PlannedAction::KeepOurs | _ => {}
        }
    }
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
    })
}
