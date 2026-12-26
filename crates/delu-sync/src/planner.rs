//! The per-path merge planner (§7.4): one pure function over three
//! snapshots — base, ours, theirs — deciding every path by the section 4
//! rules. Built-in git sync calls the same function (§5): `delu-git`
//! adapts its trees to hash states and supplies text through a loader.
//!
//! Hash first (slice 4 revision): states carry only content hashes, and
//! text is reached only through [`TextLoader`] for paths both sides
//! changed, where a rule actually reads it. Unchanged and one-sided paths
//! never load content — the git adapter previously read every blob of
//! three trees per merge, and the engine copied every text into planner
//! states. `text` is `None` for non-UTF-8 content: such a file is never
//! partially merged — both sides changed goes to the keep-both rule.

use std::collections::{BTreeMap, BTreeSet};

use crate::strategy::{MergeStrategy, classify, is_own_file};
use crate::{merge_annotation_logs, merge_format_files, merge_markdown, own_files};

/// Which side of the three snapshots a text load belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Side {
    /// The common ancestor snapshot.
    Base,
    /// This device's snapshot.
    Ours,
    /// The other side's snapshot.
    Theirs,
}

/// What the planner reads of a file's bytes. One of the app's own files that two versions are
/// joined for, and that is not text, reads as an empty one: damaged, so it gives way.
pub(crate) fn planner_text(path: &str, bytes: Vec<u8>) -> Option<String> {
    let joined = matches!(
        classify(path),
        MergeStrategy::StampedUnion | MergeStrategy::EntryUnion
    );
    String::from_utf8(bytes)
        .ok()
        .or_else(|| joined.then(String::new))
}

/// Loads UTF-8 text for one path on one side, on demand. `None` means the
/// content is absent, binary, or unreadable — all three resolve the same
/// way (keep-both) for the rules that read text.
pub trait TextLoader {
    /// The text at `path` on `side`, when it is valid UTF-8.
    fn text(&self, side: Side, path: &str) -> Option<String>;
}

/// One file's content identity. For Delu Sync this is the hex SHA-256 of
/// the plaintext; for git the caller folds the mode into the string
/// (`oid:mode`) so a mode-only change still counts as a change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileState {
    /// Content identity for equality decisions.
    pub hash: String,
}

impl FileState {
    /// An entry from its hash.
    #[must_use]
    pub fn new(hash: impl Into<String>) -> Self {
        Self { hash: hash.into() }
    }
}

/// A snapshot: path → state.
pub type FileStates = BTreeMap<String, FileState>;

/// The device names merges are ordered by, and the date conflict copies are
/// built from.
#[derive(Debug, Clone, Copy)]
pub struct PlannerNames<'a> {
    /// This device's name ("ours").
    pub our_device: &'a str,
    /// The device that made the other side's changes.
    pub their_device: &'a str,
    /// Today, `YYYY-MM-DD` (conflict-copy names for files that do not merge).
    pub date: &'a str,
}

/// Why planning failed (a JSONL log that will not union aborts the plan,
/// as the git merge always did).
#[derive(Debug, thiserror::Error)]
pub enum PlannerError {
    /// An annotation/relations log would not merge losslessly.
    #[error(transparent)]
    Annotation(#[from] crate::Error),
}

/// A conflict's shape, told to the person by the caller.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum PlannedConflict {
    /// One side deleted, the other edited: the edit wins (§4).
    EditedAndDeleted,
    /// Both sides edited a file that does not merge: ours stays, theirs is copied.
    FileEditedOnBoth,
}

/// What to do with one path.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum PlannedAction {
    /// Keep ours as-is (also the edit-wins side of an edit/delete conflict).
    KeepOurs,
    /// Take theirs as-is (an absent theirs deletes the path).
    TakeTheirs,
    /// Write this merged text at the path (clean markdown merge, JSONL
    /// union, or format-epoch max).
    Merged(String),
    /// Theirs takes the path and ours goes, as it is, to the copy at
    /// `copy_path`: the shared note stays where the other devices have it.
    SetAside {
        /// The free conflict-copy path beside the original.
        copy_path: String,
    },
    /// Ours stays (with `merged_text` callout text when `Some`), and the
    /// other side's version goes to the conflict copy at `copy_path`.
    ConflictCopy {
        /// Merged-with-callouts text for the path, when the markdown merge ran.
        merged_text: Option<String>,
        /// The free conflict-copy path beside the original.
        copy_path: String,
    },
}

/// The decision for one path. Only paths needing a decision appear:
/// identical, or changed on exactly one side with no conflict, in favour
/// of ours, produce no plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathPlan {
    /// The path.
    pub path: String,
    /// The action.
    pub action: PlannedAction,
    /// The conflict to tell about, when one happened.
    pub conflict: Option<PlannedConflict>,
    /// Clash pairs the merged text keeps, for the round report (new clashes only).
    pub clash_spans: Vec<crate::resolve::ClashConflict>,
}

fn same(a: Option<&FileState>, b: Option<&FileState>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(x), Some(y)) => x.hash == y.hash,
        _ => false,
    }
}

fn free_copy_name(path: &str, names: &PlannerNames<'_>, taken: &dyn Fn(&str) -> bool) -> String {
    crate::strategy::free_copy_name(path, names.their_device, names.date, taken)
}

/// Plans `ours` and `theirs` against `base` by the §4 rules. Missing
/// entries are deletions/additions; with no common ancestor pass empty
/// snapshots everywhere (`base` empty merges as if both sides added
/// every file, §7.4).
///
/// # Errors
/// [`PlannerError::Annotation`] when a `.jsonl` log both sides changed
/// will not union losslessly.
pub fn plan_paths(
    base: &FileStates,
    ours: &FileStates,
    theirs: &FileStates,
    names: &PlannerNames<'_>,
    loader: &dyn TextLoader,
) -> Result<Vec<PathPlan>, PlannerError> {
    plan_some_paths(base, ours, theirs, names, loader, &|_| false)
}

/// [`plan_paths`] for some of a library's paths: `taken` says whether the
/// library has a file of that name, which no conflict copy may take.
pub(crate) fn plan_some_paths(
    base: &FileStates,
    ours: &FileStates,
    theirs: &FileStates,
    names: &PlannerNames<'_>,
    loader: &dyn TextLoader,
    taken: &dyn Fn(&str) -> bool,
) -> Result<Vec<PathPlan>, PlannerError> {
    let all: BTreeSet<&str> = base
        .keys()
        .chain(ours.keys())
        .chain(theirs.keys())
        .map(String::as_str)
        .collect();
    let mut plans = Vec::new();
    let mut new_copies: BTreeSet<String> = BTreeSet::new();

    for path in &all {
        let (pb, po, pt) = (base.get(*path), ours.get(*path), theirs.get(*path));
        if same(po, pt) || same(pt, pb) {
            continue; // Identical, or only our side changed.
        }
        if same(po, pb) {
            // Only their side changed: take it (including their deletion).
            plans.push(plain_plan(path, PlannedAction::TakeTheirs));
            continue;
        }
        // Both sides changed it, differently.
        let (Some(_our_state), Some(_their_state)) = (po, pt) else {
            // One side deleted it and the other edited it: the edit wins.
            let action = if pt.is_some() {
                PlannedAction::TakeTheirs
            } else {
                PlannedAction::KeepOurs
            };
            plans.push(PathPlan {
                path: (*path).to_owned(),
                action,
                conflict: Some(PlannedConflict::EditedAndDeleted),
                clash_spans: Vec::new(),
            });
            continue;
        };
        let taken = |name: &str| all.contains(name) || new_copies.contains(name) || taken(name);
        let strategy = classify(path);
        // Text is loaded only now, only for paths both sides changed.
        let ours_text = loader.text(Side::Ours, path);
        let theirs_text = loader.text(Side::Theirs, path);
        let texts = ours_text.zip(theirs_text);
        // The data format epoch: the larger one wins. A file that cannot be
        // read falls through to a conflict copy, like any other file edited
        // on both sides.
        if strategy == MergeStrategy::EpochMax
            && let Some(Ok(epoch)) = texts.as_ref().map(|(o, t)| merge_format_files(o, t))
        {
            plans.push(plain_plan(path, PlannedAction::Merged(epoch)));
            continue;
        }
        match (strategy, texts) {
            (MergeStrategy::TakeTheirs, _) => {
                plans.push(plain_plan(path, PlannedAction::TakeTheirs));
            }
            (MergeStrategy::StampedUnion | MergeStrategy::EntryUnion, Some((ours_s, theirs_s))) => {
                let union = own_files::union(path, strategy, &ours_s, &theirs_s);
                plans.push(plain_plan(path, PlannedAction::Merged(union)));
            }
            (MergeStrategy::LibraryMarker, Some((ours_s, theirs_s))) => {
                plans.push(marker_plan(path, &ours_s, &theirs_s));
            }
            (MergeStrategy::Markdown3Way, Some((ours_s, theirs_s))) => {
                let base = loader.text(Side::Base, path);
                let plan = note_plan(path, base, (&ours_s, &theirs_s), names, &taken);
                if let PlannedAction::SetAside { copy_path } = &plan.action {
                    new_copies.insert(copy_path.clone());
                }
                plans.push(plan);
            }
            (MergeStrategy::JsonlUnion, Some((ours_s, theirs_s))) => {
                let union = merge_annotation_logs(&ours_s, &theirs_s)?;
                plans.push(PathPlan {
                    path: (*path).to_owned(),
                    action: PlannedAction::Merged(union),
                    conflict: None,
                    clash_spans: Vec::new(),
                });
            }
            (_, Some((ours_s, theirs_s))) if !is_own_file(path) => {
                let base_s = loader.text(Side::Base, path).unwrap_or_default();
                plans.push(text_plan(path, &base_s, &ours_s, &theirs_s, names));
            }
            _ => {
                let copy = free_copy_name(path, names, &taken);
                new_copies.insert(copy.clone());
                plans.push(PathPlan {
                    path: (*path).to_owned(),
                    action: PlannedAction::ConflictCopy {
                        merged_text: None,
                        copy_path: copy,
                    },
                    conflict: Some(PlannedConflict::FileEditedOnBoth),
                    clash_spans: Vec::new(),
                });
            }
        }
    }
    Ok(plans)
}

/// A plan that tells the person nothing.
fn plain_plan(path: &str, action: PlannedAction) -> PathPlan {
    PathPlan {
        path: path.to_owned(),
        action,
        conflict: None,
        clash_spans: Vec::new(),
    }
}

/// The plan for a library marker both sides changed. It is read before every write, so it is
/// one side's file whole, never both: the newer layout, else the synced copy.
fn marker_plan(path: &str, ours_s: &str, theirs_s: &str) -> PathPlan {
    let action = if library_format(ours_s) > library_format(theirs_s) {
        PlannedAction::KeepOurs
    } else {
        PlannedAction::TakeTheirs
    };
    PathPlan {
        path: path.to_owned(),
        action,
        conflict: None,
        clash_spans: Vec::new(),
    }
}

/// The layout version a library marker names (0 when it cannot be read).
fn library_format(marker: &str) -> u64 {
    serde_json::from_str::<serde_json::Value>(marker)
        .ok()
        .and_then(|value| value.get("format")?.as_u64())
        .unwrap_or(0)
}

/// The plan for one note both sides changed. With no base a merge pairs what
/// differs, so clash marks already there would end up inside new ones.
fn note_plan(
    path: &str,
    base: Option<String>,
    (ours_s, theirs_s): (&str, &str),
    names: &PlannerNames<'_>,
    taken: &dyn Fn(&str) -> bool,
) -> PathPlan {
    if base.is_none() && (is_clashed(ours_s) || is_clashed(theirs_s)) {
        clashed_plan(path, ours_s, theirs_s, names, taken)
    } else {
        markdown_plan(path, &base.unwrap_or_default(), ours_s, theirs_s, names)
    }
}

/// The lines of `text` that say something.
pub(crate) fn lines(text: &str) -> impl Iterator<Item = &str> {
    text.lines()
        .map(str::trim_end)
        .filter(|line| !line.is_empty())
}

fn is_clashed(text: &str) -> bool {
    !crate::resolve::find_clashes(text).is_empty()
}

/// Whether every line of `part` is in `whole`, in the same order.
fn holds(whole: &str, part: &str) -> bool {
    let mut left = lines(whole);
    lines(part).all(|line| left.any(|other| other == line))
}

/// The plan for a note with clash marks in it and no base: the side that holds
/// the other wins, else the two are kept as two notes (theirs at the path), so
/// that each version is there once and no mark goes inside another.
fn clashed_plan(
    path: &str,
    ours_s: &str,
    theirs_s: &str,
    names: &PlannerNames<'_>,
    taken: &dyn Fn(&str) -> bool,
) -> PathPlan {
    let (action, conflict) = if holds(theirs_s, ours_s) {
        (PlannedAction::TakeTheirs, None)
    } else if holds(ours_s, theirs_s) {
        (PlannedAction::KeepOurs, None)
    } else {
        // The copy holds this device's version, and is named after it.
        let ours = PlannerNames {
            their_device: names.our_device,
            ..*names
        };
        let copy = PlannedAction::SetAside {
            copy_path: free_copy_name(path, &ours, taken),
        };
        (copy, Some(PlannedConflict::FileEditedOnBoth))
    };
    PathPlan {
        path: path.to_owned(),
        action,
        conflict,
        clash_spans: Vec::new(),
    }
}

/// The plan for one Markdown path both sides changed: clean or clash-marked,
/// the merged text is the file (§3.4) and the clash spans ride along for the
/// round report.
fn markdown_plan(
    path: &str,
    base_s: &str,
    ours_s: &str,
    theirs_s: &str,
    names: &PlannerNames<'_>,
) -> PathPlan {
    let out = merge_markdown(
        base_s,
        ours_s,
        theirs_s,
        (names.our_device, names.their_device),
    );
    let clash_spans = out
        .conflicts
        .iter()
        .map(|c| crate::resolve::ClashConflict {
            first: c.ours.clone(),
            second: c.theirs.clone(),
            range: c.range.clone(),
        })
        .collect();
    PathPlan {
        path: path.to_owned(),
        action: PlannedAction::Merged(out.text),
        conflict: None,
        clash_spans,
    }
}

/// The plan for one non-Markdown UTF-8 text path both sides changed (§4):
/// word merge, else a clash pair around both whole texts. No copy either way.
fn text_plan(
    path: &str,
    base_s: &str,
    ours_s: &str,
    theirs_s: &str,
    names: &PlannerNames<'_>,
) -> PathPlan {
    let (text, clash_spans) = crate::markdown::narrow_lines(
        base_s,
        ours_s,
        theirs_s,
        (names.our_device, names.their_device),
    );
    PathPlan {
        path: path.to_owned(),
        action: PlannedAction::Merged(text),
        conflict: None,
        clash_spans,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[derive(Default)]
    struct MapLoader {
        texts: HashMap<(Side, String), String>,
    }

    impl MapLoader {
        fn new(entries: &[(Side, &str, &str)]) -> Self {
            Self {
                texts: entries
                    .iter()
                    .map(|(side, path, text)| ((*side, (*path).to_string()), (*text).to_string()))
                    .collect(),
            }
        }
    }

    impl TextLoader for MapLoader {
        fn text(&self, side: Side, path: &str) -> Option<String> {
            self.texts.get(&(side, path.to_string())).cloned()
        }
    }

    fn names() -> PlannerNames<'static> {
        PlannerNames {
            our_device: "Laptop",
            their_device: "Phone",
            date: "2026-12-11",
        }
    }

    fn st(hash: &str) -> FileState {
        FileState::new(hash)
    }

    fn map(entries: &[(&str, FileState)]) -> FileStates {
        entries
            .iter()
            .map(|(p, s)| ((*p).to_string(), s.clone()))
            .collect()
    }

    #[test]
    fn one_side_changed_takes_that_side() {
        let base = map(&[("a.md", st("1"))]);
        let ours = map(&[("a.md", st("1"))]);
        let theirs = map(&[("a.md", st("2"))]);
        let loader = MapLoader::default();
        let plans = plan_paths(&base, &ours, &theirs, &names(), &loader).unwrap();
        assert_eq!(plans.len(), 1);
        assert_eq!(plans[0].action, PlannedAction::TakeTheirs);
        assert_eq!(plans[0].conflict, None);
    }

    #[test]
    fn a_note_with_clash_marks_and_no_base_gets_no_mark_inside_another() {
        let marked = "one\n\n<!-- delu-clash -->\n\nmine\n\n<!-- delu-clash-also -->\n\ntheirs\n\n<!-- /delu-clash -->\n";
        let base = map(&[]);
        let sides = |ours: &str, theirs: &str| {
            let loader =
                MapLoader::new(&[(Side::Ours, "a.md", ours), (Side::Theirs, "a.md", theirs)]);
            let (ours, theirs) = (map(&[("a.md", st("1"))]), map(&[("a.md", st("2"))]));
            plan_paths(&base, &ours, &theirs, &names(), &loader).unwrap()[0].clone()
        };
        // The side that holds every line of the other, in order, wins.
        assert_eq!(
            sides("one\nmine\n", marked).action,
            PlannedAction::TakeTheirs
        );
        assert_eq!(
            sides(marked, "one\ntheirs\n").action,
            PlannedAction::KeepOurs
        );
        // Otherwise both are kept whole, as two notes.
        for (ours, theirs) in [("one\nthird\n", marked), ("mine\none\n", marked)] {
            let plan = sides(ours, theirs);
            assert_eq!(plan.conflict, Some(PlannedConflict::FileEditedOnBoth));
            // Theirs stays at the path; ours goes beside it, under its own
            // device's name.
            assert_eq!(
                plan.action,
                PlannedAction::SetAside {
                    copy_path: "a (conflict 2026-12-11 Laptop).md".into()
                }
            );
        }
    }

    #[test]
    fn identical_and_ours_only_produce_no_plans() {
        let base = map(&[("a.md", st("1"))]);
        let ours = map(&[("a.md", st("2"))]);
        let loader = MapLoader::default();
        assert_eq!(
            plan_paths(&base, &ours, &base, &names(), &loader).unwrap(),
            Vec::<PathPlan>::new()
        );
    }

    #[test]
    fn clean_markdown_merge_and_clash() {
        let base = map(&[("a.md", st("1"))]);
        let ours = map(&[("a.md", st("2"))]);
        let clean = map(&[("a.md", st("3"))]);
        let loader = MapLoader::new(&[
            (Side::Base, "a.md", "start\nmid\nend\n"),
            (Side::Ours, "a.md", "OURS\nmid\nend\n"),
            (Side::Theirs, "a.md", "start\nmid\nTHEIRS-END\n"),
        ]);
        let plans = plan_paths(&base, &ours, &clean, &names(), &loader).unwrap();
        assert_eq!(plans.len(), 1);
        assert!(matches!(plans[0].action, PlannedAction::Merged(_)));
        assert_eq!(plans[0].conflict, None);

        let clash_loader = MapLoader::new(&[
            (Side::Base, "a.md", "start\nmid\nend\n"),
            (Side::Ours, "a.md", "OURS\nmid\nend\n"),
            (Side::Theirs, "a.md", "THEIRS\nmid\nend\n"),
        ]);
        let clash = map(&[("a.md", st("3"))]);
        let plans = plan_paths(&base, &ours, &clash, &names(), &clash_loader).unwrap();
        assert_eq!(plans[0].conflict, None);
        match &plans[0].action {
            PlannedAction::Merged(text) => {
                assert!(text.contains("<!-- delu-clash -->"), "{text}");
                assert!(text.contains("OURS") && text.contains("THEIRS"), "{text}");
            }
            other => panic!("expected clash merge, got {other:?}"),
        }
    }

    #[test]
    fn text_file_word_merge_and_clash_no_copy() {
        // §4 (review M4): UTF-8 text that is not Markdown merges by words; a
        // clash keeps both versions in the file, no copy.
        let base = map(&[("a.txt", st("1"))]);
        let ours = map(&[("a.txt", st("2"))]);
        let theirs = map(&[("a.txt", st("3"))]);
        let loader = MapLoader::new(&[
            (Side::Base, "a.txt", "one two three\n"),
            (Side::Ours, "a.txt", "ONE two three\n"),
            (Side::Theirs, "a.txt", "one two THREE\n"),
        ]);
        let plans = plan_paths(&base, &ours, &theirs, &names(), &loader).unwrap();
        assert_eq!(plans.len(), 1);
        assert_eq!(
            plans[0].action,
            PlannedAction::Merged("ONE two THREE\n".to_string())
        );
        assert_eq!(plans[0].conflict, None);
        assert_eq!(plans[0].clash_spans.len(), 0);

        let clash_loader = MapLoader::new(&[
            (Side::Base, "a.txt", "one two\n"),
            (Side::Ours, "a.txt", "one X\n"),
            (Side::Theirs, "a.txt", "one Y\n"),
        ]);
        let plans = plan_paths(&base, &ours, &theirs, &names(), &clash_loader).unwrap();
        assert_eq!(plans[0].conflict, None);
        match &plans[0].action {
            PlannedAction::Merged(text) => {
                assert!(text.contains("<!-- delu-clash -->"), "{text}");
                assert!(text.contains("one X") && text.contains("one Y"), "{text}");
            }
            other => panic!("expected clash merge, got {other:?}"),
        }
        assert_eq!(plans[0].clash_spans.len(), 1);
    }

    #[test]
    fn text_file_narrowing_empty_base_and_distant_edits() {
        // P11: empty base takes the shared prefix rule clean; P12: a large
        // text file pairs only the overlapping lines.
        let base = map(&[("a.txt", st("1"))]);
        let ours = map(&[("a.txt", st("2"))]);
        let theirs = map(&[("a.txt", st("3"))]);
        let loader = MapLoader::new(&[
            (Side::Base, "a.txt", ""),
            (Side::Ours, "a.txt", "Mine.\n"),
            (Side::Theirs, "a.txt", "Mine.\nYours.\n"),
        ]);
        let plans = plan_paths(&base, &ours, &theirs, &names(), &loader).unwrap();
        assert_eq!(
            plans[0].action,
            PlannedAction::Merged("Mine.\nYours.\n".to_string())
        );
        assert!(
            plans[0].clash_spans.is_empty(),
            "{:?}",
            plans[0].clash_spans
        );

        let line = |i: usize, w: &str| format!("l{i} {w} x\n");
        let mk = |edits: &[(usize, &str)]| {
            let mut lines: Vec<String> = (0..40_001).map(|i| line(i, "b")).collect();
            for (i, w) in edits {
                lines[*i] = line(*i, w);
            }
            lines.concat()
        };
        let (b_text, o_text, t_text) = (
            mk(&[]),
            mk(&[(0, "o0"), (40_000, "o9")]),
            mk(&[(0, "t0"), (20_000, "t9")]),
        );
        let loader = MapLoader::new(&[
            (Side::Base, "a.txt", &b_text),
            (Side::Ours, "a.txt", &o_text),
            (Side::Theirs, "a.txt", &t_text),
        ]);
        let plans = plan_paths(&base, &ours, &theirs, &names(), &loader).unwrap();
        assert_eq!(plans[0].clash_spans.len(), 1, "{:?}", plans[0].clash_spans);
        assert_eq!(plans[0].clash_spans[0].first, "l0 o0 x");
        assert_eq!(plans[0].clash_spans[0].second, "l0 t0 x");
        match &plans[0].action {
            PlannedAction::Merged(text) => {
                assert!(
                    text.contains("l20000 t9 x"),
                    "theirs distant edit kept clean"
                );
                assert!(text.contains("l40000 o9 x"), "ours distant edit kept clean");
                assert_eq!(text.matches("l0 o0 x").count(), 1);
            }
            other => panic!("expected merged text, got {other:?}"),
        }
    }

    #[test]
    fn edit_beats_delete_both_ways() {
        let base = map(&[("a.md", st("1"))]);
        let deleted: FileStates = BTreeMap::new();
        let edited = map(&[("a.md", st("2"))]);
        let loader = MapLoader::default();
        let plans = plan_paths(&base, &deleted, &edited, &names(), &loader).unwrap();
        assert_eq!(plans[0].action, PlannedAction::TakeTheirs);
        assert_eq!(plans[0].conflict, Some(PlannedConflict::EditedAndDeleted));
        let plans = plan_paths(&base, &edited, &deleted, &names(), &loader).unwrap();
        assert_eq!(plans[0].action, PlannedAction::KeepOurs);
        assert_eq!(plans[0].conflict, Some(PlannedConflict::EditedAndDeleted));
    }

    #[test]
    fn non_utf8_both_edited_keeps_both() {
        let base = map(&[("a.bin", st("1"))]);
        let ours = map(&[("a.bin", st("2"))]);
        let theirs = map(&[("a.bin", st("3"))]);
        let loader = MapLoader::default();
        let plans = plan_paths(&base, &ours, &theirs, &names(), &loader).unwrap();
        assert_eq!(plans[0].conflict, Some(PlannedConflict::FileEditedOnBoth));
        assert!(matches!(
            plans[0].action,
            PlannedAction::ConflictCopy {
                merged_text: None,
                ..
            }
        ));
    }

    #[test]
    fn jsonl_union_and_epoch_max() {
        let base = map(&[]);
        let ours = map(&[(".delu/annotations/x.jsonl", st("2"))]);
        let theirs = map(&[(".delu/annotations/x.jsonl", st("3"))]);
        let loader = MapLoader::new(&[
            (
                Side::Ours,
                ".delu/annotations/x.jsonl",
                "{\"event_id\":\"a\"}\n",
            ),
            (
                Side::Theirs,
                ".delu/annotations/x.jsonl",
                "{\"event_id\":\"b\"}\n",
            ),
        ]);
        let plans = plan_paths(&base, &ours, &theirs, &names(), &loader).unwrap();
        match &plans[0].action {
            PlannedAction::Merged(text) => {
                assert!(text.contains("\"a\"") && text.contains("\"b\""), "{text}");
            }
            other => panic!("expected union merge, got {other:?}"),
        }
    }

    #[test]
    fn both_added_identical_converges_without_copy() {
        let both = map(&[("a.md", st("1"))]);
        let loader = MapLoader::default();
        let plans = plan_paths(&FileStates::new(), &both, &both, &names(), &loader).unwrap();
        assert_eq!(plans, Vec::<PathPlan>::new());
    }
}
