//! One name is one name on every device (sync-protocol section 4). macOS, Windows and
//! Android's shared storage take two paths that differ only in capitals, or only in how an
//! accent is stored, for one file. No disk is asked which it is: a Linux device follows the
//! same rule, or its notes could not reach the others.
//!
//! [`settle`] is the one place that holds the rules. It is a pure function of the last synced
//! list, this side's and theirs, so two devices that settle the same lists write the same
//! names, and settling the result again changes nothing. No clock, device name or random
//! number.

use std::collections::{BTreeMap, BTreeSet};

use unicase::UniCase;
use unicode_normalization::UnicodeNormalization as _;

use crate::strategy::is_own_file;

/// What two paths that are one name have in common: Unicode case folding and canonical
/// decomposition, as ext4's casefold folders compare.
///
/// ```
/// use delu_sync::fold;
/// assert_eq!(fold("Essays/Straße.md"), fold("essays/STRASSE.md"));
/// assert_eq!(fold("caf\u{e9}.md"), fold("CAFE\u{301}.md"));
/// ```
pub fn fold(path: &str) -> String {
    if path.is_ascii() {
        return path.to_ascii_lowercase();
    }
    let decomposed: String = path.nfd().collect();
    UniCase::unicode(decomposed)
        .to_folded_case()
        .nfd()
        .collect()
}

/// A list of files: each path with the hash of its bytes.
pub(crate) type Hashes<'a> = BTreeMap<&'a str, &'a str>;

/// The [`Hashes`] of a list keyed by path.
pub(crate) fn hashes<V>(list: &BTreeMap<String, V>, hash: impl Fn(&V) -> &str) -> Hashes<'_> {
    list.iter()
        .map(|(path, file)| (path.as_str(), hash(file)))
        .collect()
}

/// The paths each of the three lists has to spell anew, as (from, to).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Settled {
    pub(crate) base: Vec<(String, String)>,
    pub(crate) ours: Vec<(String, String)>,
    pub(crate) theirs: Vec<(String, String)>,
}

impl Settled {
    /// Every move, whichever list it is in.
    pub(crate) fn all(&self) -> impl Iterator<Item = &(String, String)> {
        self.base.iter().chain(&self.ours).chain(&self.theirs)
    }

    /// Leaves every list as it is for the names in `paths`.
    pub(crate) fn leave(&mut self, paths: &[String]) {
        let left: BTreeSet<String> = paths.iter().map(|path| fold(path)).collect();
        for moves in [&mut self.base, &mut self.ours, &mut self.theirs] {
            moves.retain(|(from, _)| !left.contains(&fold(from)));
        }
    }
}

/// Keys `list` by the new spellings.
pub(crate) fn respell<V>(list: &mut BTreeMap<String, V>, moves: &[(String, String)]) {
    // All taken out before any goes back in.
    let taken: Vec<(String, V)> = moves
        .iter()
        .filter_map(|(from, to)| list.remove(from).map(|file| (to.clone(), file)))
        .collect();
    list.extend(taken);
}

/// The spelling of `path` before `moves`.
pub(crate) fn spelled_before<'a>(moves: &'a [(String, String)], path: &'a str) -> &'a str {
    moves
        .iter()
        .find(|(_, to)| to == path)
        .map_or(path, |(from, _)| from)
}

/// The spellings of one name in the last synced list, ours and theirs.
type Spellings<'a> = [BTreeSet<&'a str>; 3];

/// Settles the spelling of every name in the three lists. Delupad's own files are left out:
/// the app names them.
///
/// 1. A folder has one spelling: that of the side that renamed it, theirs where both did.
/// 2. A name the last synced list has once, and each side at most once, is one note: its
///    spelling is settled the same way. A difference only in how an accent is stored is no
///    rename: theirs stays.
/// 3. With no last synced entry, the same bytes on both sides are one note, in their spelling.
///
/// A list that has two files of one name is left as it is, and so are two different notes
/// that no list relates: both are kept where they are.
pub(crate) fn settle(base: &Hashes<'_>, ours: &Hashes<'_>, theirs: &Hashes<'_>) -> Settled {
    let mut names: BTreeMap<String, [Vec<&str>; 3]> = BTreeMap::new();
    for (side, list) in [base, ours, theirs].into_iter().enumerate() {
        for path in list.keys().filter(|path| !is_own_file(path)) {
            names.entry(fold(path)).or_default()[side].push(path);
        }
    }
    names.retain(|_, sides| sides.iter().all(|paths| paths.len() <= 1));
    let mut folders: BTreeMap<String, Spellings<'_>> = BTreeMap::new();
    for sides in names.values() {
        for (side, path) in sides.iter().enumerate() {
            let Some(path) = path.first() else { continue };
            for (folded, spelling) in folders_of(path) {
                folders.entry(folded).or_default()[side].insert(spelling);
            }
        }
    }
    let mut settled = Settled::default();
    for sides in names.values() {
        let [b, o, t] = sides.each_ref().map(|paths| paths.first().copied());
        let Some(any) = t.or(o).or(b) else { continue };
        let mut folder = String::new();
        for spellings in folders_of(any).filter_map(|(folded, _)| folders.get(&folded)) {
            folder.push_str(choose(spellings));
            folder.push('/');
        }
        // Two notes that nothing relates keep their own names.
        let apart = b.is_none() && o.zip(t).is_some_and(|(o, t)| ours.get(o) != theirs.get(t));
        let leaves = [b, o, t].map(|path| path.map(leaf).into_iter().collect());
        let name = choose(&leaves);
        for (path, moves) in [
            (b, &mut settled.base),
            (o, &mut settled.ours),
            (t, &mut settled.theirs),
        ] {
            let Some(path) = path else { continue };
            let to = format!("{folder}{}", if apart { leaf(path) } else { name });
            if to != path {
                moves.push((path.to_owned(), to));
            }
        }
    }
    settled
}

fn leaf(path: &str) -> &str {
    path.rsplit_once('/').map_or(path, |(_, name)| name)
}

/// Each folder `path` is in, from the top: what it folds to, and how it is spelled here.
fn folders_of(path: &str) -> impl Iterator<Item = (String, &str)> {
    path.match_indices('/').map(|(end, _)| {
        let folder = &path[..end];
        (fold(folder), leaf(folder))
    })
}

/// The spelling one name is to have. A side that no longer has a spelling of the last synced
/// list renamed it: theirs wins, then ours. With no rename, theirs stays.
fn choose<'a>([base, ours, theirs]: &Spellings<'a>) -> &'a str {
    let known = |name: &str| base.iter().any(|was| was.nfc().eq(name.nfc()));
    let renamed = |side: &BTreeSet<&str>| !side.iter().any(|name| known(name));
    let kept = |side: &BTreeSet<&'a str>| {
        side.iter()
            .find(|name| known(name))
            .or_else(|| side.first())
            .copied()
    };
    let chosen = if !theirs.is_empty() && renamed(theirs) {
        theirs.first().copied()
    } else if !ours.is_empty() && !base.is_empty() && renamed(ours) {
        ours.first().copied()
    } else {
        kept(theirs).or_else(|| kept(ours))
    };
    chosen.or_else(|| base.first().copied()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn list<'a>(files: &[(&'a str, &'a str)]) -> Hashes<'a> {
        files.iter().copied().collect()
    }

    fn moves(moves: &[(&str, &str)]) -> Vec<(String, String)> {
        moves
            .iter()
            .map(|(from, to)| ((*from).to_owned(), (*to).to_owned()))
            .collect()
    }

    #[test]
    fn accents_and_capitals_fold_to_one_name() {
        for (a, b) in [
            ("Trial twin.md", "trial TWIN.md"),
            ("Stra\u{df}e.md", "STRASSE.md"),
            ("\u{e9}.md", "E\u{301}.md"),
            ("\u{3a3}\u{3c2}.md", "\u{3c3}\u{3c3}.md"),
            ("A/b.md", "a/B.md"),
        ] {
            assert_eq!(fold(a), fold(b), "{a} {b}");
        }
        assert_ne!(fold("a.md"), fold("\u{e1}.md"));
        assert_ne!(fold("a/b.md"), fold("a-b.md"));
    }

    #[test]
    fn the_side_that_renamed_a_note_spells_it() {
        let (old, new) = (list(&[("a.md", "1")]), list(&[("A.md", "2")]));
        // Theirs renamed.
        let s = settle(&old, &old, &new);
        assert_eq!(s.base, moves(&[("a.md", "A.md")]));
        assert_eq!(s.ours, moves(&[("a.md", "A.md")]));
        assert_eq!(s.theirs, moves(&[]));
        // Ours renamed.
        let s = settle(&old, &new, &old);
        assert_eq!(s.theirs, moves(&[("a.md", "A.md")]));
        assert_eq!(s.ours, moves(&[]));
        // Both did: theirs.
        let s = settle(&old, &list(&[("A.MD", "3")]), &new);
        assert_eq!(s.ours, moves(&[("A.MD", "A.md")]));
        assert_eq!(s.theirs, moves(&[]));
    }

    #[test]
    fn how_an_accent_is_stored_is_no_rename() {
        let composed = list(&[("\u{e9}.md", "1")]);
        let apart = list(&[("e\u{301}.md", "1")]);
        let s = settle(&composed, &apart, &composed);
        assert_eq!((s.theirs, s.base), (moves(&[]), moves(&[])));
        assert_eq!(s.ours, moves(&[("e\u{301}.md", "\u{e9}.md")]));
    }

    #[test]
    fn a_folder_has_one_spelling() {
        let base = list(&[("notes/a.md", "1"), ("notes/b.md", "2")]);
        let ours = list(&[("Notes/a.md", "1"), ("Notes/b.md", "2")]);
        let theirs = list(&[
            ("notes/a.md", "1"),
            ("notes/b.md", "2"),
            ("NOTES/c.md", "3"),
        ]);
        // A new file beside the old ones is no rename of the folder.
        let s = settle(&base, &ours, &theirs);
        assert_eq!(s.ours, moves(&[]));
        assert_eq!(
            s.theirs,
            moves(&[
                ("notes/a.md", "Notes/a.md"),
                ("notes/b.md", "Notes/b.md"),
                ("NOTES/c.md", "Notes/c.md"),
            ])
        );
    }

    #[test]
    fn the_same_bytes_with_no_history_are_one_note() {
        let none = Hashes::new();
        let s = settle(&none, &list(&[("a.md", "1")]), &list(&[("A.md", "1")]));
        assert_eq!(s.ours, moves(&[("a.md", "A.md")]));
        // Two different notes stay as they are.
        let s = settle(&none, &list(&[("a.md", "1")]), &list(&[("A.md", "2")]));
        assert_eq!(s, Settled::default());
        // So do two files of one name in one list.
        let two = list(&[("a.md", "1"), ("A.md", "2")]);
        assert_eq!(
            settle(&list(&[("a.md", "1")]), &list(&[("a.md", "1")]), &two),
            Settled::default()
        );
    }

    #[test]
    fn the_apps_own_files_are_not_respelled() {
        let a = list(&[(".delu/drafts/a", "1")]);
        let b = list(&[(".delu/drafts/A", "1")]);
        assert_eq!(settle(&a, &a, &b), Settled::default());
    }

    fn files() -> impl Strategy<Value = BTreeMap<String, String>> {
        let name = prop_oneof![
            Just("a.md"),
            Just("A.md"),
            Just("b.md"),
            Just("\u{e9}.md"),
            Just("E\u{301}.md"),
        ];
        let folder = prop_oneof![Just(""), Just("n/"), Just("N/"), Just("n/m/"), Just("N/M/")];
        proptest::collection::btree_map(
            (folder, name).prop_map(|(folder, name)| format!("{folder}{name}")),
            "[12]",
            0..6,
        )
    }

    fn apply(
        list: &BTreeMap<String, String>,
        moves: &[(String, String)],
    ) -> BTreeMap<String, String> {
        let mut list = list.clone();
        respell(&mut list, moves);
        list
    }

    proptest! {
        /// Settling the result changes nothing, so two devices that settle the same lists
        /// agree and nothing bounces. No file is lost on the way.
        #[test]
        fn settling_is_the_same_on_both_devices(base in files(), ours in files(), theirs in files()) {
            fn of(list: &BTreeMap<String, String>) -> Hashes<'_> {
                hashes(list, String::as_str)
            }
            let s = settle(&of(&base), &of(&ours), &of(&theirs));
            prop_assert_eq!(&s, &settle(&of(&base), &of(&ours), &of(&theirs)));
            let (b, o, t) = (
                apply(&base, &s.base),
                apply(&ours, &s.ours),
                apply(&theirs, &s.theirs),
            );
            prop_assert_eq!((b.len(), o.len(), t.len()), (base.len(), ours.len(), theirs.len()));
            prop_assert_eq!(settle(&of(&b), &of(&o), &of(&t)), Settled::default());
        }
    }
}
