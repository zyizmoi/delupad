//! Notes removed by sync: the shared post-round classification pass. Both sync engines are
//! path-only and learn "a path vanished" per path; whether a *note*
//! was deleted is decided here, after the round lands, by id first,
//! exact content second, similarity third — never by path alone, and
//! never in the sync hook. The hook only snapshots and records a
//! [`VanishedHint`]; [`Store::finish_sync_removed`](crate::store::Store::finish_sync_removed)
//! runs this module's classification under the library write lock and
//! applies it (re-pair renames, Trash true deletes).

use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};

/// A path this round's hooks recorded as removed: Delu Sync records
/// it only after the conditional delete landed, git records every
/// presync-affected path. The hint is the pass's trigger (R3-B1):
/// only hinted notes classify. Its id/hash are evidence, never
/// trusted alone — classification re-derives identity by id/hash
/// under the write lock. Notes missing from disk without a hint are
/// never classified or trashed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VanishedHint {
    /// The path that vanished (advisory; never decides alone).
    pub path: String,
    /// Hex SHA-256 of the verified pre-round bytes.
    pub content_hash: String,
    /// Id resolved pre-round, when the hook store had one.
    pub id: Option<String>,
}

/// What one `finish_sync_removed` pass did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RemovedReport {
    /// Ids moved to the Trash (true deletes), with the path each had.
    pub trashed: Vec<(String, String)>,
    /// (id, new path) re-paired by exact/similar-content or case-folding.
    pub renamed: Vec<(String, String)>,
    /// Ids neither trashed nor re-paired: an ambiguous similarity
    /// pairing, or no bytes anywhere to trash from. Reported, never
    /// guessed with a purgeable action; History stays in
    /// `history/<id>/`.
    pub ambiguous: Vec<String>,
    /// (id, why) applies that failed and rolled back; retried next round.
    pub failed: Vec<(String, String)>,
}

/// One note in a before/after snapshot for [`classify`]: its id, path,
/// content hash (hex SHA-256, empty when unreadable), and hashed-line
/// set (sorted, deduplicated) for similarity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoteSnap {
    pub id: String,
    pub path: String,
    pub hash: String,
    pub lines: Vec<u64>,
}

/// How one before-round note id classified after the round.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Classification {
    /// Live at some path after the round (same path, rename, or move):
    /// never Trash, History untouched.
    Live(String),
    /// Vanished id re-paired to an added file at `to_path` (exact
    /// content, unique-best similarity, or case-folded path): the old
    /// id carries to the new path; never Trash.
    Renamed { from: String, to_path: String },
    /// A similarity candidate existed but was not the unique best for
    /// both sides: neither trashed nor re-paired.
    Ambiguous(String),
    /// No pair: a true delete. The only trashable outcome.
    Deleted(String),
}

/// Similarity bar for rename+edit pairing (D1, git's default): line-set
/// Jaccard at or above this, unique-best on both sides.
pub const SIMILARITY_THRESHOLD: f64 = 0.5;

/// Hex SHA-256 of `bytes` (the hint hash format both engines record).
pub fn hash_bytes(bytes: &[u8]) -> String {
    use sha2::Digest;
    let mut hasher = sha2::Sha256::new();
    hasher.update(bytes);
    hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// The hashed-line set of `bytes`: one hash per line (split on `'\n'`,
/// a trailing CR stripped), sorted and deduplicated.
pub fn line_set(bytes: &[u8]) -> Vec<u64> {
    let mut lines: Vec<u64> = bytes
        .split(|b| *b == b'\n')
        .map(|line| {
            let line = line.strip_suffix(b"\r").unwrap_or(line);
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            line.hash(&mut hasher);
            hasher.finish()
        })
        .collect();
    lines.sort_unstable();
    lines.dedup();
    lines
}

/// Line-set Jaccard similarity of two hashed-line sets (both sorted
/// and deduplicated, as [`line_set`] returns).
fn similarity(a: &[u64], b: &[u64]) -> f64 {
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let (mut i, mut j, mut both) = (0usize, 0usize, 0usize);
    while i < a.len() && j < b.len() {
        match a[i].cmp(&b[j]) {
            std::cmp::Ordering::Equal => {
                both += 1;
                i += 1;
                j += 1;
            }
            std::cmp::Ordering::Less => i += 1,
            std::cmp::Ordering::Greater => j += 1,
        }
    }
    both as f64 / (a.len() + b.len() - both) as f64
}

fn kind_of(path: &str) -> Option<&str> {
    path.rsplit_once('.').map(|(_, ext)| ext)
}

/// Pure classification over before/after snapshots (no disk, no Store):
/// every before id is classified exactly once, in before order.
///
/// 1. Id live after → [`Classification::Live`].
/// 2. Exact-hash pair, unique on both sides → `Renamed` (a swap pairs
///    by content first, §5).
/// 3. Case-folded path pair (paths equal under Unicode lowercase but
///    not string-equal, unique) → `Renamed`.
/// 4. Similarity ≥ [`SIMILARITY_THRESHOLD`], same kind, unique-best on
///    both sides → `Renamed`; a ≥threshold candidate that is not
///    unique-best → [`Classification::Ambiguous`].
/// 5. Otherwise → [`Classification::Deleted`].
///
/// "Added" means an after id that no before id had (a genuinely new
/// note, a rename successor under a fresh path id, or a delete-and-
/// recreate at the same path).
pub fn classify(before: &[NoteSnap], after: &[NoteSnap]) -> Vec<Classification> {
    let after_ids: HashSet<&str> = after.iter().map(|n| n.id.as_str()).collect();
    let before_ids: HashSet<&str> = before.iter().map(|n| n.id.as_str()).collect();
    let added: Vec<&NoteSnap> = after
        .iter()
        .filter(|n| !before_ids.contains(n.id.as_str()))
        .collect();
    let vanished: Vec<&NoteSnap> = before
        .iter()
        .filter(|n| !after_ids.contains(n.id.as_str()))
        .collect();
    // Pairings: vanished id -> new path. `used` holds consumed added ids.
    let mut paired: HashMap<String, String> = HashMap::new();
    let mut used: HashSet<String> = HashSet::new();

    // Exact content, unique on both sides within the hash group.
    for v in &vanished {
        if paired.contains_key(&v.id) || v.hash.is_empty() {
            continue;
        }
        let group_vanished = vanished
            .iter()
            .filter(|o| !paired.contains_key(&o.id) && o.hash == v.hash)
            .count();
        let group_added: Vec<&NoteSnap> = added
            .iter()
            .filter(|a| !used.contains(&a.id) && a.hash == v.hash)
            .copied()
            .collect();
        if group_vanished == 1 && group_added.len() == 1 {
            paired.insert(v.id.clone(), group_added[0].path.clone());
            used.insert(group_added[0].id.clone());
        }
    }

    // Case-folded paths (§2.2): a vanished path and an added path equal
    // under Unicode lowercase but not string-equal (a case-only rename;
    // an identical string is delete+recreate, decided by content above
    // and similarity below). After exact pairing, so a swap pairs by
    // content first (§5). Unique pairs only.
    for v in &vanished {
        if paired.contains_key(&v.id) {
            continue;
        }
        let folded = v.path.to_lowercase();
        let matches: Vec<&NoteSnap> = added
            .iter()
            .filter(|a| {
                !used.contains(&a.id) && a.path != v.path && a.path.to_lowercase() == folded
            })
            .copied()
            .collect();
        if matches.len() == 1 {
            paired.insert(v.id.clone(), matches[0].path.clone());
            used.insert(matches[0].id.clone());
        }
    }

    // Similarity: unique-best on both sides, same kind, repeated until
    // no new pair forms (consuming one added file can resolve a tie).
    loop {
        let mut progress = false;
        for v in &vanished {
            if paired.contains_key(&v.id) {
                continue;
            }
            let scored: Vec<(&NoteSnap, f64)> = added
                .iter()
                .filter(|a| !used.contains(&a.id) && kind_of(&a.path) == kind_of(&v.path))
                .map(|a| (*a, similarity(&v.lines, &a.lines)))
                .filter(|(_, sim)| *sim >= SIMILARITY_THRESHOLD)
                .collect();
            let Some((best, best_sim)) = scored
                .iter()
                .max_by(|x, y| x.1.partial_cmp(&y.1).unwrap_or(std::cmp::Ordering::Equal))
            else {
                continue;
            };
            let unique_for_vanished = scored.iter().filter(|(_, s)| s == best_sim).count() == 1;
            let unique_for_added = !vanished.iter().any(|other| {
                other.id != v.id
                    && !paired.contains_key(&other.id)
                    && kind_of(&other.path) == kind_of(&best.path)
                    && similarity(&other.lines, &best.lines) >= *best_sim
            });
            if unique_for_vanished && unique_for_added {
                paired.insert(v.id.clone(), best.path.clone());
                used.insert(best.id.clone());
                progress = true;
            }
        }
        if !progress {
            break;
        }
    }

    let ambiguous: HashSet<String> = vanished
        .iter()
        .filter(|v| !paired.contains_key(&v.id))
        .filter(|v| {
            added.iter().any(|a| {
                !used.contains(&a.id)
                    && kind_of(&a.path) == kind_of(&v.path)
                    && similarity(&v.lines, &a.lines) >= SIMILARITY_THRESHOLD
            })
        })
        .map(|v| v.id.clone())
        .collect();

    before
        .iter()
        .map(|n| {
            if after_ids.contains(n.id.as_str()) {
                Classification::Live(n.id.clone())
            } else if let Some(to_path) = paired.get(&n.id) {
                Classification::Renamed {
                    from: n.id.clone(),
                    to_path: to_path.clone(),
                }
            } else if ambiguous.contains(&n.id) {
                Classification::Ambiguous(n.id.clone())
            } else {
                Classification::Deleted(n.id.clone())
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snap(id: &str, path: &str, body: &str) -> NoteSnap {
        NoteSnap {
            id: id.into(),
            path: path.into(),
            hash: hash_bytes(body.as_bytes()),
            lines: line_set(body.as_bytes()),
        }
    }

    fn classified(before: &[NoteSnap], after: &[NoteSnap]) -> Vec<Classification> {
        classify(before, after)
    }

    #[test]
    fn live_id_at_a_new_path_is_live() {
        let before = vec![snap("a", "Old.md", "one\ntwo\n")];
        let after = vec![snap("a", "New.md", "one\ntwo\nthree\n")];
        assert_eq!(
            classified(&before, &after),
            vec![Classification::Live("a".into())]
        );
    }

    #[test]
    fn exact_content_pairs_a_fresh_id() {
        let before = vec![snap("a", "Old.md", "one\ntwo\n")];
        let after = vec![snap("fresh", "New.md", "one\ntwo\n")];
        assert_eq!(
            classified(&before, &after),
            vec![Classification::Renamed {
                from: "a".into(),
                to_path: "New.md".into()
            }]
        );
    }

    #[test]
    fn case_folded_path_pairs_before_content_tiers() {
        // Different id, different (edited) content, same path folded:
        // case-folding wins before similarity is consulted.
        let before = vec![snap("a", "Plan.md", "completely\nold\nlines\nhere\n")];
        let after = vec![snap("fresh", "plan.md", "brand\nnew\nwords\nentirely\n")];
        assert_eq!(
            classified(&before, &after),
            vec![Classification::Renamed {
                from: "a".into(),
                to_path: "plan.md".into()
            }]
        );
    }

    #[test]
    fn similar_unique_best_pairs() {
        let body: String = (0..10).map(|i| format!("line {i}\n")).collect();
        let edited: String =
            (0..9).map(|i| format!("line {i}\n")).collect::<String>() + "edited last line\n";
        let before = vec![snap("a", "Old.md", &body)];
        let after = vec![snap("fresh", "New.md", &edited)];
        assert_eq!(
            classified(&before, &after),
            vec![Classification::Renamed {
                from: "a".into(),
                to_path: "New.md".into()
            }]
        );
    }

    #[test]
    fn heavy_rewrite_is_a_delete() {
        let body: String = (0..10).map(|i| format!("line {i}\n")).collect();
        let rewritten: String = (0..10).map(|i| format!("other {i}\n")).collect();
        let before = vec![snap("a", "Old.md", &body)];
        let after = vec![snap("fresh", "New.md", &rewritten)];
        assert_eq!(
            classified(&before, &after),
            vec![Classification::Deleted("a".into())]
        );
    }

    #[test]
    fn tied_similarity_is_ambiguous() {
        let vanished: String = (0..10).map(|i| format!("line {i}\n")).collect();
        // Both added files share 6 of the vanished note's 10 lines.
        let a: String = (0..6).map(|i| format!("line {i}\n")).collect::<String>() + "alpha extra\n";
        let b: String = (4..10).map(|i| format!("line {i}\n")).collect::<String>() + "beta extra\n";
        let before = vec![snap("a", "Old.md", &vanished)];
        let after = vec![snap("x", "X.md", &a), snap("y", "Y.md", &b)];
        assert_eq!(
            classified(&before, &after),
            vec![Classification::Ambiguous("a".into())]
        );
    }

    #[test]
    fn swap_pairs_by_exact_content() {
        let before = vec![snap("a", "A.md", "alpha\n"), snap("b", "B.md", "beta\n")];
        let after = vec![snap("x", "B.md", "alpha\n"), snap("y", "A.md", "beta\n")];
        assert_eq!(
            classified(&before, &after),
            vec![
                Classification::Renamed {
                    from: "a".into(),
                    to_path: "B.md".into()
                },
                Classification::Renamed {
                    from: "b".into(),
                    to_path: "A.md".into()
                },
            ]
        );
    }

    #[test]
    fn recreate_at_same_path_with_new_content_is_delete_and_new() {
        // Delete + recreate at the same path under a carried id: the
        // new file is an added candidate, dissimilar, so the old id
        // is a true delete (the new note is left alone).
        let before = vec![snap("old", "Note.md", "original\nwords\n")];
        let after = vec![snap("new", "Note.md", "unrelated\ncontent\nentirely\n")];
        assert_eq!(
            classified(&before, &after),
            vec![Classification::Deleted("old".into())]
        );
    }

    #[test]
    fn kindness_must_match_for_similarity() {
        let body: String = (0..10).map(|i| format!("line {i}\n")).collect();
        let before = vec![snap("a", "Old.md", &body)];
        let after = vec![snap("fresh", "New.xml", &body)];
        // Same bytes but different kind: exact tier would pair them;
        // keep the case honest by differing one line, so only
        // similarity could pair — and kinds differ.
        let after2 = vec![snap("fresh", "New.xml", &(body.clone() + "extra\n"))];
        let _ = after;
        assert_eq!(
            classified(&before, &after2),
            vec![Classification::Deleted("a".into())]
        );
    }

    #[test]
    fn recreate_same_path_same_id_is_live() {
        // Path-id sub-case (§4 #9): same path re-created under the
        // same (path-derived) id — tier 1, History follows, no Trash.
        let before = vec![snap("path-id", "Note.md", "original\n")];
        let after = vec![snap(
            "path-id",
            "Note.md",
            "recreated entirely differently\n",
        )];
        assert_eq!(
            classified(&before, &after),
            vec![Classification::Live("path-id".into())]
        );
    }

    // ---- Store integration (finish_sync_removed) ----

    fn lib_with_note(
        body: &[u8],
    ) -> (
        crate::store::Store,
        std::path::PathBuf,
        String,
        VanishedHint,
    ) {
        let root = crate::test_dir::test_dir("delu-sync-removed");
        std::fs::write(root.join("Plan.md"), body).unwrap();
        let mut store = crate::store::Store::open_library(root.clone()).unwrap();
        let _ = store.list();
        let id = store.ids_at("Plan.md").into_iter().next().unwrap();
        let internal = root.join(crate::store::INTERNAL);
        crate::versions::snapshot_presync(&internal, &id, "md", body, 1_700_000_000_000, 20)
            .unwrap();
        let hint = VanishedHint {
            path: "Plan.md".into(),
            content_hash: hash_bytes(body),
            id: Some(id.clone()),
        };
        (store, root, id, hint)
    }

    #[test]
    fn true_delete_trashes_with_history_and_restores() {
        let (mut store, root, id, hint) = lib_with_note(b"# Plan\n\nMine.\n");
        std::fs::remove_file(root.join("Plan.md")).unwrap();
        let report = store
            .finish_sync_removed(&[hint], crate::time::now_ms())
            .unwrap();
        assert_eq!(report.trashed, vec![(id.clone(), "Plan.md".to_string())]);
        assert!(store.list_trash().iter().any(|t| t.id == id));
        let internal = root.join(crate::store::INTERNAL);
        assert!(crate::versions::list(&internal, &id, false).is_empty());
        assert_eq!(crate::versions::list(&internal, &id, true).len(), 1);
        store.restore(&id).unwrap();
        assert_eq!(
            std::fs::read_to_string(root.join("Plan.md")).unwrap(),
            "# Plan\n\nMine.\n"
        );
        assert_eq!(crate::versions::list(&internal, &id, false).len(), 1);
    }

    #[test]
    fn a_note_renamed_by_sync_keeps_its_id_and_versions() {
        let (mut store, root, id, _) = lib_with_note(b"# Plan\n\nMine.\n");
        std::fs::rename(root.join("Plan.md"), root.join("plan.md")).unwrap();
        store
            .follow_sync_renames(&[("Plan.md".into(), "plan.md".into())], false)
            .unwrap();
        let _ = store.list();
        assert_eq!(store.ids_at("plan.md"), vec![id.clone()]);
        let internal = root.join(crate::store::INTERNAL);
        assert!(!crate::versions::list(&internal, &id, false).is_empty());
    }

    #[test]
    fn a_numbered_note_keeps_its_versions_and_its_links() {
        let (mut store, root, id, _) = lib_with_note(b"# Plan\n\nMine.\n");
        std::fs::write(
            root.join("Links.md"),
            "See [[Plan]], [it](Plan.md) and ![](pic.png) ![[pic.png]].\n",
        )
        .unwrap();
        std::fs::write(root.join("pic.png"), [0xff, 1]).unwrap();
        let _ = store.list();
        // As the sync engine leaves them: the files moved, the library not yet told.
        std::fs::rename(root.join("Plan.md"), root.join("Plan (2).md")).unwrap();
        std::fs::rename(root.join("pic.png"), root.join("pic (2).png")).unwrap();
        store
            .follow_sync_renames(&[("Plan.md".into(), "Plan (2).md".into())], true)
            .unwrap();
        store
            .follow_sync_renames(&[("pic.png".into(), "pic (2).png".into())], true)
            .unwrap();
        let _ = store.list();
        assert_eq!(store.ids_at("Plan (2).md"), vec![id.clone()]);
        let internal = root.join(crate::store::INTERNAL);
        assert!(!crate::versions::list(&internal, &id, false).is_empty());
        assert_eq!(
            std::fs::read_to_string(root.join("Links.md")).unwrap(),
            "See [[Plan (2)]], [it](Plan%20%282%29.md) and ![](<pic (2).png>) ![[pic (2).png]].\n"
        );
    }

    /// The app holds the library open while the sync, through its own copy, numbers the open
    /// note and writes the other note of that name where it was.
    #[test]
    fn an_open_note_that_is_numbered_is_read_and_saved_at_its_new_name() {
        let (mut app, root, id, _) = lib_with_note(b"# Plan\n\nMine.\n");
        let mut doc = app.load(&id).unwrap();
        let mut sync = crate::store::Store::open_library(root.clone()).unwrap();
        std::fs::rename(root.join("Plan.md"), root.join("plan (2).md")).unwrap();
        sync.follow_sync_renames(&[("Plan.md".into(), "plan (2).md".into())], true)
            .unwrap();
        std::fs::write(root.join("Plan.md"), "# Plan\n\nTheirs.\n").unwrap();
        app.take_in_moves().unwrap();
        assert!(app.refresh_external(&id).unwrap().is_none());
        doc.blocks.last_mut().unwrap().text = crate::model::RichText::plain("Mine, more.");
        app.save(&id, &doc).unwrap();
        // The save gives the file its title's capitals. Only a disk that tells capitals apart
        // has nothing at the old spelling.
        assert_eq!(app.ids_at("Plan (2).md"), vec![id]);
        assert!(
            std::fs::read_to_string(root.join("Plan (2).md"))
                .unwrap()
                .contains("Mine, more.")
        );
        assert_eq!(
            std::fs::read_to_string(root.join("Plan.md")).unwrap(),
            "# Plan\n\nTheirs.\n"
        );
    }

    const LIKE: &str = "# Plan\n\nMine.\nMore.\n";

    /// A Delu Sync round says what it renamed: a note it removed was deleted, whatever arrived.
    #[test]
    fn a_note_deleted_elsewhere_keeps_its_versions_from_one_like_it() {
        let (mut store, root, id, hint) = lib_with_note(b"# Plan\n\nMine.\n");
        std::fs::remove_file(root.join("Plan.md")).unwrap();
        std::fs::write(root.join("Next.md"), LIKE).unwrap();
        let report = store
            .finish_told_removed(&[hint], crate::time::now_ms())
            .unwrap();
        assert_eq!(report.trashed, vec![(id.clone(), "Plan.md".to_string())]);
        assert!(report.renamed.is_empty());
        let next = store.ids_at("Next.md").into_iter().next().unwrap();
        assert_ne!(next, id);
        let internal = root.join(crate::store::INTERNAL);
        assert!(crate::versions::list(&internal, &next, false).is_empty());
        assert_eq!(crate::versions::list(&internal, &id, true).len(), 1);
    }

    /// Git says nothing, so its pass still pairs by text, and tells sync the id is on another
    /// file now.
    #[test]
    fn an_id_paired_by_text_is_not_a_rename_to_sync() {
        let (mut store, root, id, hint) = lib_with_note(b"# Plan\n\nMine.\n");
        assert_eq!(store.note_ids().unwrap()["Plan.md"], id);
        std::fs::remove_file(root.join("Plan.md")).unwrap();
        std::fs::write(root.join("Next.md"), LIKE).unwrap();
        let report = store
            .finish_sync_removed(&[hint], crate::time::now_ms())
            .unwrap();
        assert_eq!(report.renamed, vec![(id.clone(), "Next.md".to_string())]);
        let mut again = crate::store::Store::open_library(root).unwrap();
        assert_eq!(again.note_ids().unwrap()["Next.md"], format!("{id}+1"));
    }

    #[test]
    fn rename_same_content_keeps_history_and_skips_trash() {
        let (mut store, root, id, hint) = lib_with_note(b"# Plan\n\nMine.\n");
        std::fs::rename(root.join("Plan.md"), root.join("Renamed.md")).unwrap();
        let report = store
            .finish_sync_removed(&[hint], crate::time::now_ms())
            .unwrap();
        assert!(report.trashed.is_empty(), "{report:?}");
        assert!(store.list_trash().is_empty());
        let _ = store.list();
        let live = store.ids_at("Renamed.md").into_iter().next().unwrap();
        let internal = root.join(crate::store::INTERNAL);
        assert!(!crate::versions::list(&internal, &live, false).is_empty());
        assert!(crate::versions::list(&internal, &id, true).is_empty());
    }

    #[test]
    fn rename_with_small_edit_repairs_by_similarity() {
        let body: String = (0..10).map(|i| format!("line {i}\n")).collect();
        let (mut store, root, id, hint) = lib_with_note(body.as_bytes());
        let edited: String =
            (0..9).map(|i| format!("line {i}\n")).collect::<String>() + "edited last line\n";
        std::fs::remove_file(root.join("Plan.md")).unwrap();
        std::fs::write(root.join("New.md"), &edited).unwrap();
        let report = store
            .finish_sync_removed(&[hint], crate::time::now_ms())
            .unwrap();
        assert!(report.trashed.is_empty(), "{report:?}");
        assert!(store.list_trash().is_empty());
        let _ = store.list();
        assert_eq!(
            store.ids_at("New.md"),
            vec![id.clone()],
            "the old id carries to the new path"
        );
        let internal = root.join(crate::store::INTERNAL);
        assert!(!crate::versions::list(&internal, &id, false).is_empty());
    }

    #[test]
    fn heavy_rewrite_trashes_the_old_id_and_keeps_the_new_note() {
        let body: String = (0..10).map(|i| format!("line {i}\n")).collect();
        let (mut store, root, id, hint) = lib_with_note(body.as_bytes());
        let rewritten: String = (0..10).map(|i| format!("other {i}\n")).collect();
        std::fs::remove_file(root.join("Plan.md")).unwrap();
        std::fs::write(root.join("New.md"), &rewritten).unwrap();
        let report = store
            .finish_sync_removed(&[hint], crate::time::now_ms())
            .unwrap();
        assert_eq!(report.trashed, vec![(id.clone(), "Plan.md".to_string())]);
        let _ = store.list();
        assert!(!store.ids_at("New.md").is_empty(), "the new note is live");
        assert!(store.ids_at("Plan.md").is_empty());
    }

    #[test]
    fn ambiguous_tie_reports_and_leaves_everything() {
        let body: String = (0..10).map(|i| format!("line {i}\n")).collect();
        let (mut store, root, id, hint) = lib_with_note(body.as_bytes());
        let a: String = (0..6).map(|i| format!("line {i}\n")).collect::<String>() + "alpha extra\n";
        let b: String = (4..10).map(|i| format!("line {i}\n")).collect::<String>() + "beta extra\n";
        std::fs::remove_file(root.join("Plan.md")).unwrap();
        std::fs::write(root.join("A.md"), &a).unwrap();
        std::fs::write(root.join("B.md"), &b).unwrap();
        let report = store
            .finish_sync_removed(&[hint], crate::time::now_ms())
            .unwrap();
        assert_eq!(report.ambiguous, vec![id.clone()]);
        assert!(report.trashed.is_empty() && report.renamed.is_empty());
        assert!(store.list_trash().is_empty());
        let internal = root.join(crate::store::INTERNAL);
        assert!(
            !crate::versions::list(&internal, &id, false).is_empty(),
            "History stays in history/<id>/"
        );
        let _ = store.list();
        assert!(!store.ids_at("A.md").is_empty() && !store.ids_at("B.md").is_empty());
    }

    #[test]
    fn repeated_pass_and_existing_trash_entry_are_noops() {
        let (mut store, root, id, hint) = lib_with_note(b"# Plan\n\nMine.\n");
        std::fs::remove_file(root.join("Plan.md")).unwrap();
        let first = store
            .finish_sync_removed(std::slice::from_ref(&hint), crate::time::now_ms())
            .unwrap();
        assert_eq!(first.trashed.len(), 1);
        let internal = root.join(crate::store::INTERNAL);
        let trash_file = internal.join("trash").join(format!("{id}.md"));
        let bytes_before = std::fs::read(&trash_file).unwrap();
        let second = store
            .finish_sync_removed(&[hint], crate::time::now_ms())
            .unwrap();
        assert_eq!(second, RemovedReport::default(), "second pass is a no-op");
        assert_eq!(std::fs::read(&trash_file).unwrap(), bytes_before);
    }

    #[test]
    fn fail_mid_apply_rolls_back_and_retries_next_round() {
        let (mut store, root, id_a, hint_a) = lib_with_note(b"# A\n");
        // A second note, deleted in the same round.
        std::fs::write(root.join("B.md"), b"# B\n").unwrap();
        let _ = store.list();
        let id_b = store.ids_at("B.md").into_iter().next().unwrap();
        let internal = root.join(crate::store::INTERNAL);
        crate::versions::snapshot_presync(&internal, &id_b, "md", b"# B\n", 1_700_000_000_000, 20)
            .unwrap();
        let hint_b = VanishedHint {
            path: "B.md".into(),
            content_hash: hash_bytes(b"# B\n"),
            id: Some(id_b.clone()),
        };
        std::fs::remove_file(root.join("Plan.md")).unwrap();
        std::fs::remove_file(root.join("B.md")).unwrap();
        // Obstruct A's Trash file with a directory: its write fails.
        let blocked = internal.join("trash").join(format!("{id_a}.md"));
        crate::vfs::create_dir_all(&blocked).unwrap();
        let both_hints = [hint_a.clone(), hint_b];
        let report = store
            .finish_sync_removed(&both_hints, crate::time::now_ms())
            .unwrap();
        assert_eq!(
            report
                .failed
                .iter()
                .map(|(id, _)| id.as_str())
                .collect::<Vec<_>>(),
            vec![id_a.as_str()]
        );
        assert_eq!(
            report.trashed.len(),
            1,
            "the other delete still lands: {report:?}"
        );
        assert!(
            crate::versions::list(&internal, &id_a, true).is_empty(),
            "rolled back: A's History is not in history-trash"
        );
        assert!(
            !crate::versions::list(&internal, &id_a, false).is_empty(),
            "A's History stayed"
        );
        let mut reopened = crate::store::Store::open_library(root.clone()).unwrap();
        assert!(
            reopened.list_trash().iter().all(|t| t.id != id_a),
            "no Trash record for the rolled-back id"
        );
        assert_eq!(
            reopened.ids_at("Plan.md"),
            vec![id_a.clone()],
            "A still indexed"
        );
        drop(reopened);
        // Clear the obstruction; the retry trashes A.
        crate::vfs::remove_dir_all(&blocked).unwrap();
        let report = store
            .finish_sync_removed(&[hint_a], crate::time::now_ms())
            .unwrap();
        assert_eq!(report.trashed, vec![(id_a.clone(), "Plan.md".to_string())]);
    }

    #[test]
    fn folder_delete_trashes_children_not_the_folder() {
        let root = crate::test_dir::test_dir("delu-sync-removed");
        crate::vfs::create_dir_all(root.join("Sub")).unwrap();
        std::fs::write(root.join("Sub/Plan.md"), b"# Plan\n").unwrap();
        let mut store = crate::store::Store::open_library(root.clone()).unwrap();
        let _ = store.list();
        let id = store.ids_at("Sub/Plan.md").into_iter().next().unwrap();
        let folder_id = store
            .list()
            .into_iter()
            .find(|e| e.meta.folder.is_some())
            .map(|e| e.id)
            .expect("folder entry");
        let internal = root.join(crate::store::INTERNAL);
        crate::versions::snapshot_presync(&internal, &id, "md", b"# Plan\n", 1_700_000_000_000, 20)
            .unwrap();
        let hint = VanishedHint {
            path: "Sub/Plan.md".into(),
            content_hash: hash_bytes(b"# Plan\n"),
            id: Some(id.clone()),
        };
        crate::vfs::remove_dir_all(root.join("Sub")).unwrap();
        let report = store
            .finish_sync_removed(&[hint], crate::time::now_ms())
            .unwrap();
        assert_eq!(
            report.trashed,
            vec![(id.clone(), "Sub/Plan.md".to_string())]
        );
        let trash = store.list_trash();
        assert_eq!(trash.len(), 1, "only the child: {trash:?}");
        assert!(
            trash.iter().all(|t| t.id != folder_id),
            "the folder itself is never trashed"
        );
    }

    #[test]
    fn local_file_is_never_trashed_by_the_pass() {
        let root = crate::test_dir::test_dir("delu-sync-removed");
        let outside = crate::test_dir::test_dir("delu-outside").join("outside.md");
        std::fs::write(&outside, b"# Outside\n").unwrap();
        let mut store = crate::store::Store::open_library(root.clone()).unwrap();
        let _ = store.list();
        let local_id = store.open_local(&outside).unwrap();
        std::fs::remove_file(&outside).unwrap();
        let report = store
            .finish_sync_removed(&[], crate::time::now_ms())
            .unwrap();
        assert_eq!(report, RemovedReport::default());
        assert!(store.list_trash().iter().all(|t| t.id != local_id));
    }

    #[test]
    fn delete_and_recreate_same_path_in_one_round_stays_live() {
        // Spec §4 #9 path-id sub-case: the path is live again after
        // the round under the same (path-derived) id — tier 1,
        // History follows, no Trash entry. (The carried-id case,
        // where the recreated file is a new note and the old id is a
        // true delete, is pinned by the classifier unit test
        // `recreate_at_same_path_with_new_content_is_delete_and_new`.)
        let (mut store, root, id, hint) = lib_with_note(b"# Plan\n\nOne.\n");
        std::fs::remove_file(root.join("Plan.md")).unwrap();
        std::fs::write(root.join("Plan.md"), b"# Plan\n\nBrand new.\n").unwrap();
        let report = store
            .finish_sync_removed(&[hint], crate::time::now_ms())
            .unwrap();
        assert_eq!(report, RemovedReport::default());
        assert!(store.list_trash().is_empty());
        let _ = store.list();
        assert_eq!(store.ids_at("Plan.md"), vec![id.clone()]);
        let internal = root.join(crate::store::INTERNAL);
        assert!(
            !crate::versions::list(&internal, &id, false).is_empty(),
            "History followed the recreated note"
        );
    }

    #[test]
    fn flat_library_pass_is_out_of_scope() {
        // D3: pre-v5 (flat) libraries keep snapshot-only behaviour.
        let root = crate::test_dir::test_dir("delu-sync-removed");
        crate::vfs::create_dir_all(root.join("docs")).unwrap();
        let id = uuid::Uuid::new_v4().to_string();
        std::fs::write(root.join("docs").join(format!("{id}.md")), b"# Hi\n").unwrap();
        std::fs::write(root.join("index.json"), format!("{{\"{id}\": {{\"created\": 1, \"modified\": 1, \"rel\": \"docs/{id}.md\", \"markdown\": true}}}}")).unwrap();
        assert!(
            crate::store::Store::flat_at(&root),
            "fixture is a flat library"
        );
        let mut store = crate::store::Store::open_at(root.clone()).unwrap();
        std::fs::remove_file(root.join("docs").join(format!("{id}.md"))).unwrap();
        let hint = VanishedHint {
            path: format!("docs/{id}.md"),
            content_hash: hash_bytes(b"# Hi\n"),
            id: Some(id.clone()),
        };
        let report = store
            .finish_sync_removed(&[hint], crate::time::now_ms())
            .unwrap();
        assert_eq!(report, RemovedReport::default());
    }

    #[test]
    fn case_only_rename_keeps_the_note() {
        let (mut store, root, id, hint) = lib_with_note(b"# Plan\n\nMine.\n");
        std::fs::rename(root.join("Plan.md"), root.join("plan.md")).unwrap();
        if root.join("Plan.md").exists() && root.join("plan.md").exists() {
            // Case-sensitive disk: two files — not this scenario.
            crate::vfs::remove_dir_all(&root).unwrap();
            return;
        }
        let report = store
            .finish_sync_removed(&[hint], crate::time::now_ms())
            .unwrap();
        assert!(report.trashed.is_empty(), "{report:?}");
        assert!(store.list_trash().is_empty());
        let _ = store.list();
        assert_eq!(store.ids_at("plan.md"), vec![id]);
    }

    #[test]
    fn notes_missing_without_a_sync_remove_are_never_trashed() {
        // R3-B1 regression (review repro): 10 notes with History vanish
        // from disk while `.delu/library` stays (unmounted folder,
        // another app's sync, a paused round). A fresh store — as
        // AppHistory opens at round start — runs the pass with no
        // hints: nothing is trashed, History stays put, and when the
        // files return the notes are live under the same ids with
        // their History intact (never live-and-trashed).
        let root = crate::test_dir::test_dir("delu-sync-removed");
        let internal = root.join(crate::store::INTERNAL);
        let mut ids = vec![];
        let mut bodies = vec![];
        {
            let mut store = crate::store::Store::open_library(root.clone()).unwrap();
            for i in 0..10 {
                let body = format!("# Note {i}\n\nbody {i}\n").into_bytes();
                std::fs::write(root.join(format!("Note{i}.md")), &body).unwrap();
                bodies.push(body);
            }
            let _ = store.list();
            for i in 0..10 {
                let id = store
                    .ids_at(&format!("Note{i}.md"))
                    .into_iter()
                    .next()
                    .unwrap();
                crate::versions::snapshot_presync(
                    &internal,
                    &id,
                    "md",
                    &bodies[i],
                    1_700_000_000_000 + i as u64,
                    20,
                )
                .unwrap();
                ids.push(id);
            }
        }
        // The 10 note files vanish; the library folder stays.
        for i in 0..10 {
            std::fs::remove_file(root.join(format!("Note{i}.md"))).unwrap();
        }
        let mut store = crate::store::Store::open_library(root.clone()).unwrap();
        let report = store
            .finish_sync_removed(&[], crate::time::now_ms())
            .unwrap();
        assert_eq!(
            report,
            RemovedReport::default(),
            "no hints, no classifications"
        );
        assert!(store.list_trash().is_empty());
        for id in &ids {
            assert!(
                !crate::versions::list(&internal, id, false).is_empty(),
                "History in place for {id}"
            );
            assert!(crate::versions::list(&internal, id, true).is_empty());
        }
        // The files come back (remount): live under the same ids,
        // History intact, never in the Trash.
        for i in 0..10 {
            std::fs::write(root.join(format!("Note{i}.md")), &bodies[i]).unwrap();
        }
        let listed = store.list();
        assert_eq!(listed.len(), 10);
        for (i, id) in ids.iter().enumerate() {
            assert_eq!(store.ids_at(&format!("Note{i}.md")), vec![id.clone()]);
            assert!(!crate::versions::list(&internal, id, false).is_empty());
        }
        assert!(store.list_trash().is_empty());
    }
}
