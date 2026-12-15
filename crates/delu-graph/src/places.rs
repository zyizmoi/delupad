//! Where notes were: so a rename or a move carries the decisions made about them.
//!
//! Decisions (`.delu/graph/relations.jsonl`) and the reader's contradictions name notes by their
//! path, and the log is append-only. A note renamed or moved would lose them: its old path names
//! nothing. [`Places`] is a small file beside the log that remembers, for the notes the decisions
//! are about, what they looked like (the `id` in their frontmatter, else a hash of their text) and,
//! once one has moved, where it went. [`Places::reconcile`] finds the moves; the log is read through
//! [`Places::resolve`], so nothing in it is ever rewritten and a decision (confirmed, dismissed, or
//! proposed) follows its note.
//!
//! ```
//! use delu_graph::{PlaceNote, Places};
//! let before = [PlaceNote { path: "a.md", id: Some("n1"), hash: 1 }];
//! let places = Places::default().reconcile(&before, ["a.md"]);
//! let after = [PlaceNote { path: "Essays/a.md", id: Some("n1"), hash: 2 }];
//! let moved = places.reconcile(&after, ["a.md"]);
//! assert_eq!(moved.resolve("a.md"), "Essays/a.md");
//! ```

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Where the file lives, relative to the vault.
pub const PLACES_PATH: &str = ".delu/graph/places.json";

/// Most old names kept (a rename adds one; a library renamed this often is not a case to keep forever).
const MAX_ALIASES: usize = 4096;

/// Most tracked notes kept: a stale or synced file past this forgets its oldest entries
/// (by path order) instead of growing without bound.
const MAX_TRACKED: usize = 32_768;

/// What was seen of a note the decisions are about.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Seen {
    /// The `id` in its frontmatter.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    id: Option<String>,
    /// Hash of its text when last built (the way to follow a note that has no id).
    hash: u64,
}

/// A note as the build found it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlaceNote<'a> {
    /// Its path.
    pub path: &'a str,
    /// The `id` in its frontmatter.
    pub id: Option<&'a str>,
    /// Hash of its text.
    pub hash: u64,
}

/// The paths notes had, and where they went.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Places {
    /// Old path to where the note is now. Never chains.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    aliases: BTreeMap<String, String>,
    /// Notes the decisions are about, by their path now.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    tracked: BTreeMap<String, Seen>,
}

impl Places {
    /// Reads the file; a missing or damaged one is empty (the next build starts it again).
    /// A file carrying more aliases or tracked notes than the caps keeps only the first
    /// ones by path order: the bound is applied on the way in, not just when this build
    /// adds more.
    #[must_use]
    pub fn parse(text: &str) -> Self {
        let mut p: Self = serde_json::from_str(text).unwrap_or_default();
        p.cap();
        p
    }

    /// Merges another device's places into these: aliases and tracked notes from both
    /// sides survive, and where the two sides disagree (the same old path now leads to
    /// two places, or a tracked note was seen differently) the other side's entry wins
    /// only when this side has none — a local rename is never silently undone. The caps
    /// are applied to the result. For syncing `places.json`, whose edits would otherwise
    /// overwrite each other wholesale.
    #[must_use]
    pub fn merged(&self, other: &Self) -> Self {
        let mut next = self.clone();
        for (from, to) in &other.aliases {
            next.aliases
                .entry(from.clone())
                .or_insert_with(|| to.clone());
        }
        for (path, seen) in &other.tracked {
            next.tracked
                .entry(path.clone())
                .or_insert_with(|| seen.clone());
        }
        next.cap();
        next
    }

    /// The file's text.
    #[must_use]
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    /// The tracked notes as `(current path, id seen there)`: the last
    /// known path per id, for repair incumbency.
    pub fn tracked_ids(&self) -> impl Iterator<Item = (&str, Option<&str>)> {
        self.tracked
            .iter()
            .map(|(p, s)| (p.as_str(), s.id.as_deref()))
    }

    /// Where the note that was at `path` is now (`path` itself if it never moved).
    #[must_use]
    pub fn resolve<'a>(&'a self, path: &'a str) -> &'a str {
        self.aliases.get(path).map_or(path, String::as_str)
    }

    /// Every old path and the path its note has now.
    pub fn aliases(&self) -> impl Iterator<Item = (&str, &str)> {
        self.aliases.iter().map(|(a, b)| (a.as_str(), b.as_str()))
    }

    /// Notes the person moved or renamed (old path, new path), told as they happen: the same as
    /// what [`reconcile`](Self::reconcile) finds by looking, for notes nothing was tracking yet. A
    /// path that holds a note again (renamed back) stops being an alias.
    ///
    /// ```
    /// use delu_graph::Places;
    /// let p = Places::default().moved([("a.md", "b.md")]).moved([("b.md", "c/b.md")]);
    /// assert_eq!(p.resolve("a.md"), "c/b.md");
    /// let back = p.moved([("c/b.md", "a.md")]);
    /// assert_eq!(back.resolve("a.md"), "a.md");
    /// ```
    #[must_use]
    pub fn moved<'a>(&self, moves: impl IntoIterator<Item = (&'a str, &'a str)>) -> Self {
        let mut next = self.clone();
        for (old, new) in moves {
            if old == new {
                continue;
            }
            if let Some(seen) = next.tracked.remove(old) {
                next.tracked.insert(new.to_owned(), seen);
            }
            for target in next.aliases.values_mut().filter(|t| *t == old) {
                new.clone_into(target);
            }
            next.aliases.insert(old.to_owned(), new.to_owned());
            // A path holding a note again is not an alias any more.
            next.aliases.remove(new);
            next.aliases.retain(|from, to| from != to);
        }
        next.cap();
        next
    }

    /// Keeps the file small however many notes were ever renamed or tracked: the oldest
    /// entries (by path order) are forgotten past [`MAX_ALIASES`] and [`MAX_TRACKED`].
    fn cap(&mut self) {
        while self.aliases.len() > MAX_ALIASES {
            let Some(first) = self.aliases.keys().next().cloned() else {
                break;
            };
            self.aliases.remove(&first);
        }
        while self.tracked.len() > MAX_TRACKED {
            let Some(first) = self.tracked.keys().next().cloned() else {
                break;
            };
            self.tracked.remove(&first);
        }
    }

    /// True if no note has moved.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.aliases.is_empty()
    }

    /// The places after a build: notes that vanished from where they were tracked and turned up
    /// elsewhere (same `id`, else the same text when only one note could be it) are followed, and
    /// `involved` (the paths decisions and contradictions are about) are tracked from now on.
    #[must_use]
    pub fn reconcile<'a>(
        &self,
        notes: &[PlaceNote<'_>],
        involved: impl IntoIterator<Item = &'a str>,
    ) -> Self {
        let mut next = self.clone();
        let present: BTreeMap<&str, &PlaceNote<'_>> = notes.iter().map(|n| (n.path, n)).collect();
        let gone: Vec<(String, Seen)> = next
            .tracked
            .iter()
            .filter(|(p, _)| !present.contains_key(p.as_str()))
            .map(|(p, s)| (p.clone(), s.clone()))
            .collect();
        let free = |n: &&PlaceNote<'_>, next: &Places| !next.tracked.contains_key(n.path);
        for (old, seen) in &gone {
            let by_id: Vec<&PlaceNote<'_>> = match &seen.id {
                Some(id) => notes
                    .iter()
                    .filter(|n| n.id == Some(id.as_str()) && free(n, &next))
                    .collect(),
                None => Vec::new(),
            };
            let found = if by_id.is_empty() && seen.id.is_none() {
                // No id: the same text, when exactly one new note has it and one note went missing with it.
                let alike: Vec<&PlaceNote<'_>> = notes
                    .iter()
                    .filter(|n| n.hash == seen.hash && n.id.is_none() && free(n, &next))
                    .collect();
                let lost = gone
                    .iter()
                    .filter(|(_, s)| s.id.is_none() && s.hash == seen.hash)
                    .count();
                if alike.len() == 1 && lost == 1 {
                    alike
                } else {
                    Vec::new()
                }
            } else {
                by_id
            };
            let [to] = found.as_slice() else { continue };
            next.tracked.remove(old);
            next.tracked.insert(
                to.path.to_owned(),
                Seen {
                    id: to.id.map(str::to_owned),
                    hash: to.hash,
                },
            );
            for target in next.aliases.values_mut().filter(|t| *t == old) {
                to.path.clone_into(target);
            }
            next.aliases.insert(old.clone(), to.path.to_owned());
        }
        // A path that holds a note again (renamed back, or a new note) is not an alias any more.
        next.aliases
            .retain(|from, to| from != to && !present.contains_key(from.as_str()));
        next.cap();
        let wanted: BTreeSet<&str> = involved.into_iter().map(|p| next.resolve(p)).collect();
        let wanted: Vec<String> = wanted.into_iter().map(str::to_owned).collect();
        for p in wanted {
            if let Some(n) = present.get(p.as_str()) {
                next.tracked.insert(
                    p,
                    Seen {
                        id: n.id.map(str::to_owned),
                        hash: n.hash,
                    },
                );
            }
        }
        next
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n<'a>(path: &'a str, id: Option<&'a str>, hash: u64) -> PlaceNote<'a> {
        PlaceNote { path, id, hash }
    }

    #[test]
    fn a_note_with_an_id_is_followed_through_a_rename_and_back() {
        let p =
            Places::default().reconcile(&[n("a.md", Some("x"), 1), n("b.md", None, 2)], ["a.md"]);
        let p = p.reconcile(&[n("A new.md", Some("x"), 1), n("b.md", None, 2)], ["a.md"]);
        assert_eq!(p.resolve("a.md"), "A new.md");
        let p = p.reconcile(&[n("a.md", Some("x"), 1), n("b.md", None, 2)], ["a.md"]);
        assert_eq!(p.resolve("a.md"), "a.md");
        assert_eq!(
            p.resolve("A new.md"),
            "a.md",
            "the middle name still leads home"
        );
    }

    #[test]
    fn a_move_twice_keeps_every_old_path_pointing_at_the_note() {
        let p = Places::default().reconcile(&[n("a.md", Some("x"), 1)], ["a.md"]);
        let p = p.reconcile(&[n("b.md", Some("x"), 1)], []);
        let p = p.reconcile(&[n("c/d.md", Some("x"), 1)], []);
        assert_eq!(p.resolve("a.md"), "c/d.md");
        assert_eq!(p.resolve("b.md"), "c/d.md");
    }

    #[test]
    fn a_note_without_an_id_is_followed_by_its_text_when_that_is_unambiguous() {
        let p = Places::default().reconcile(&[n("a.md", None, 7), n("z.md", None, 9)], ["a.md"]);
        let p = p.reconcile(&[n("b.md", None, 7), n("z.md", None, 9)], ["a.md"]);
        assert_eq!(p.resolve("a.md"), "b.md");
        // Two notes with the same text: no guess.
        let q = Places::default().reconcile(&[n("a.md", None, 7)], ["a.md"]);
        let q = q.reconcile(&[n("b.md", None, 7), n("c.md", None, 7)], ["a.md"]);
        assert_eq!(q.resolve("a.md"), "a.md");
    }

    #[test]
    fn a_note_that_is_only_missing_for_now_is_not_forgotten() {
        let p = Places::default().reconcile(&[n("a.md", Some("x"), 1)], ["a.md"]);
        let p = p.reconcile(&[], []);
        assert_eq!(p.resolve("a.md"), "a.md");
        let p = p.reconcile(&[n("q.md", Some("x"), 1)], []);
        assert_eq!(p.resolve("a.md"), "q.md");
    }

    #[test]
    fn a_move_told_as_it_happens_is_followed_and_forgotten_when_taken_back() {
        let p = Places::default().moved([("a.md", "b.md")]);
        assert_eq!(p.resolve("a.md"), "b.md");
        let p = p.moved([("b.md", "dir/c.md")]);
        assert_eq!(
            (p.resolve("a.md"), p.resolve("b.md")),
            ("dir/c.md", "dir/c.md")
        );
        let p = p.moved([("dir/c.md", "a.md")]);
        assert_eq!(p.resolve("a.md"), "a.md");
        assert_eq!(p.resolve("b.md"), "a.md");
    }

    #[test]
    fn the_old_names_are_bounded() {
        let mut p = Places::default();
        for i in 0..(MAX_ALIASES + 50) {
            p = p.moved([(format!("old{i}.md").as_str(), format!("new{i}.md").as_str())]);
        }
        assert_eq!(p.aliases().count(), MAX_ALIASES);
    }

    #[test]
    fn the_file_round_trips_and_a_damaged_one_is_empty() {
        let p = Places::default().reconcile(&[n("a.md", Some("x"), 1)], ["a.md"]);
        assert_eq!(Places::parse(&p.to_json()), p);
        assert_eq!(Places::parse("{ nope"), Places::default());
    }

    #[test]
    fn a_file_past_the_caps_is_capped_on_the_way_in() {
        use std::fmt::Write as _;
        let mut text = String::from("{\"aliases\":{");
        for i in 0..(MAX_ALIASES + 5) {
            if i > 0 {
                text.push(',');
            }
            let _ = write!(text, "\"old{i}.md\":\"new{i}.md\"");
        }
        text.push_str("},\"tracked\":{");
        for i in 0..(MAX_TRACKED + 5) {
            if i > 0 {
                text.push(',');
            }
            let _ = write!(text, "\"n{i}.md\":{{\"hash\":{i}}}");
        }
        text.push_str("}}");
        let p = Places::parse(&text);
        assert_eq!(p.aliases().count(), MAX_ALIASES);
        assert_eq!(p.tracked.len(), MAX_TRACKED);
    }

    #[test]
    fn merging_keeps_both_sides_and_never_undoes_a_local_rename() {
        let mine = Places::default().moved([("a.md", "mine/a.md")]);
        let theirs = Places::default()
            .moved([("b.md", "theirs/b.md")])
            .moved([("a.md", "theirs/a.md")]);
        let both = mine.merged(&theirs);
        assert_eq!(both.resolve("b.md"), "theirs/b.md");
        assert_eq!(both.resolve("a.md"), "mine/a.md", "the local rename wins");
    }
}
