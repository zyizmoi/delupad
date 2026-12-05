//! Merging two diverged trees with Delu's rules, path by path.
//!
//! Git's own merge is not used: it would report conflicts and write markers into notes. Every
//! path that both sides changed goes through [`delu_sync::classify`] instead.

use std::collections::{BTreeMap, BTreeSet};

use delu_sync::{
    MergeStrategy, classify, conflict_copy_name, merge_annotation_logs, merge_format_files,
    merge_markdown,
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

/// A copy name that no file in either tree already uses.
fn free_copy_name(path: &str, names: &Names<'_>, taken: &BTreeSet<&str>) -> String {
    let mut name = conflict_copy_name(path, names.their_device, names.date);
    let mut n = 2;
    while taken.contains(name.as_str()) {
        name = conflict_copy_name(path, &format!("{} {n}", names.their_device), names.date);
        n += 1;
    }
    name
}

enum Edit {
    Put(String, Oid, i32),
    Remove(String),
}

/// Three-way merges `ours` and `theirs` against `base` (`None` for unrelated histories, which
/// merges as if both sides had added every file) and writes the result tree.
// Reason: one pass over every path with one arm per rule reads better than split helpers.
#[allow(clippy::too_many_lines)]
pub(crate) fn merge_trees(
    repo: &Repository,
    base: Option<&Tree<'_>>,
    ours: &Tree<'_>,
    theirs: &Tree<'_>,
    names: &Names<'_>,
) -> Result<Merged, Error> {
    let (b, o, t) = (files(base)?, files(Some(ours))?, files(Some(theirs))?);
    let all: BTreeSet<&str> = b
        .keys()
        .chain(o.keys())
        .chain(t.keys())
        .map(String::as_str)
        .collect();
    let mut edits = Vec::new();
    let mut merged = Vec::new();
    let mut conflicts = Vec::new();
    let mut new_copies: BTreeSet<String> = BTreeSet::new();

    for path in &all {
        let (pb, po, pt) = (b.get(*path), o.get(*path), t.get(*path));
        if po == pt || pt == pb {
            continue; // Identical, or only our side changed: ours already holds the answer.
        }
        if po == pb {
            // Only their side changed: take it.
            edits.push(match pt {
                Some((id, m)) => Edit::Put((*path).to_owned(), *id, *m),
                None => Edit::Remove((*path).to_owned()),
            });
            continue;
        }
        // Both sides changed it, differently.
        let (Some(&(oid, omode)), Some(&(tid, tmode))) = (po, pt) else {
            // One side deleted it and the other edited it: the edit wins.
            if let Some((id, m)) = pt {
                edits.push(Edit::Put((*path).to_owned(), *id, *m));
            }
            conflicts.push(ConflictNotice {
                path: (*path).to_owned(),
                kind: ConflictKind::EditedAndDeleted,
                copy: None,
            });
            continue;
        };
        let taken: BTreeSet<&str> = all
            .iter()
            .copied()
            .chain(new_copies.iter().map(String::as_str))
            .collect();
        let strategy = classify(path);
        let (ours_text, theirs_text) = (text(repo, oid)?, text(repo, tid)?);
        let texts = ours_text.zip(theirs_text);
        // The data format epoch: the larger one wins. A file that cannot be read falls through to a
        // conflict copy, like any other file edited on both sides.
        if strategy == MergeStrategy::EpochMax
            && let Some(Ok(epoch)) = texts.as_ref().map(|(o, t)| merge_format_files(o, t))
        {
            edits.push(Edit::Put(
                (*path).to_owned(),
                repo.blob(epoch.as_bytes())?,
                omode,
            ));
            merged.push((*path).to_owned());
            continue;
        }
        match (strategy, texts) {
            (MergeStrategy::Markdown3Way, Some((ours_s, theirs_s))) => {
                let base_s = match pb {
                    Some((id, _)) => text(repo, *id)?.unwrap_or_default(),
                    None => String::new(),
                };
                let out = merge_markdown(&base_s, &ours_s, &theirs_s);
                let id = repo.blob(out.text.as_bytes())?;
                edits.push(Edit::Put((*path).to_owned(), id, omode));
                merged.push((*path).to_owned());
                if !out.is_clean() {
                    let copy = free_copy_name(path, names, &taken);
                    edits.push(Edit::Put(copy.clone(), tid, tmode));
                    new_copies.insert(copy.clone());
                    conflicts.push(ConflictNotice {
                        path: (*path).to_owned(),
                        kind: ConflictKind::SameTextEdited,
                        copy: Some(copy),
                    });
                }
            }
            (MergeStrategy::JsonlUnion, Some((ours_s, theirs_s))) => {
                let union = merge_annotation_logs(&ours_s, &theirs_s)?;
                edits.push(Edit::Put(
                    (*path).to_owned(),
                    repo.blob(union.as_bytes())?,
                    omode,
                ));
                merged.push((*path).to_owned());
            }
            _ => {
                let copy = free_copy_name(path, names, &taken);
                edits.push(Edit::Put(copy.clone(), tid, tmode));
                new_copies.insert(copy.clone());
                conflicts.push(ConflictNotice {
                    path: (*path).to_owned(),
                    kind: ConflictKind::FileEditedOnBoth,
                    copy: Some(copy),
                });
            }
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
