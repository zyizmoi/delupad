//! One name is one name on every device (sync-protocol section 4). macOS, Windows and
//! Android's shared storage take two paths that differ only in capitals, or only in how an
//! accent is stored, for one file. No disk is asked which it is: a Linux device follows the
//! same rule, or its notes could not reach the others.
//!
//! [`settle`] is the one place that holds the rules. It is a pure function of the last synced
//! list, this side's, theirs and the versions they held, so two devices that settle the same lists write the same
//! names, and settling the result again changes nothing. No clock, device name or random
//! number.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, HashMap};

use unicase::UniCase;
use unicode_normalization::UnicodeNormalization as _;

use crate::manifest::NoteId;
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

/// Whether a move gives a file another name (rules 4 and 5), not only a new spelling.
pub(crate) fn renumbered(from: &str, to: &str) -> bool {
    fold(from) != fold(to)
}

/// Which side takes the number where two new notes meet (rule 4): the one not in the synced
/// copy. In a round that is this device's; where two heads are merged, the later head's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Numbered {
    Ours,
    Theirs,
}

const BASE: usize = 0;
const OURS: usize = 1;
const THEIRS: usize = 2;

/// One list as it is being settled: by the path each file has now, the path it had and its
/// hash.
type Listed<'a> = BTreeMap<String, (&'a str, &'a str)>;

/// Settles every name in the three lists. Delupad's own files are left out: the app names
/// them.
///
/// 1. A folder has one spelling: that of the side that renamed it, theirs where both did.
/// 2. A name the last synced list has once, and each side at most once, is one note: its
///    spelling is settled the same way. A difference only in how an accent is stored is no
///    rename: theirs stays.
/// 3. With no last synced entry, the same bytes on both sides are one note, in their spelling.
/// 4. With no last synced entry and different bytes, two spellings are two notes: `numbered`
///    says which gets a number. One spelling on both sides is one note. Of two files of one
///    name in one list, the one in the last synced list keeps it, else the first in byte
///    order.
/// 5. A numbering made elsewhere is followed: a synced file that one side no longer lists,
///    where another stands under its name and a new numbered name holds its text, moves to
///    that name on the other side too. `held` says whether a path ever held a version, so the
///    numbered file may have been edited since.
///
/// So no list holds two files of one name afterwards.
pub(crate) fn settle(
    base: &Hashes<'_>,
    ours: &Hashes<'_>,
    theirs: &Hashes<'_>,
    numbered: Numbered,
    held: &dyn Fn(&str, &str) -> bool,
) -> Settled {
    let mut lists: [Listed<'_>; 3] = [base, ours, theirs].map(|list| {
        list.iter()
            .filter(|(path, _)| !is_own_file(path))
            .map(|(&path, &hash)| (path.to_owned(), (path, hash)))
            .collect()
    });
    follow_numbers(&mut lists, held);
    let mut names: BTreeMap<String, [Vec<String>; 3]> = BTreeMap::new();
    for (side, list) in lists.iter().enumerate() {
        for path in list.keys() {
            names.entry(fold(path)).or_default()[side].push(path.clone());
        }
    }
    let mut folders: BTreeMap<String, Spellings<'_>> = BTreeMap::new();
    for sides in names.values() {
        for (side, paths) in sides.iter().enumerate() {
            for (folded, spelling) in paths.iter().flat_map(|path| folders_of(path)) {
                folders.entry(folded).or_default()[side].insert(spelling);
            }
        }
    }
    let mut taken: BTreeSet<String> = names.keys().cloned().collect();
    // The numbered names given out here.
    let mut given: BTreeSet<String> = BTreeSet::new();
    // What goes to which name, applied once every name is chosen.
    let mut moves: Vec<(usize, String, String)> = Vec::new();
    for sides in names.values() {
        let Some(any) = [THEIRS, OURS, BASE]
            .into_iter()
            .find_map(|side| sides[side].first())
        else {
            continue;
        };
        let mut folder = String::new();
        for spellings in folders_of(any).filter_map(|(folded, _)| folders.get(&folded)) {
            folder.push_str(choose(spellings));
            folder.push('/');
        }
        if sides.iter().any(|paths| paths.len() > 1) {
            // Each spelling is a file of its own.
            let spellings: BTreeSet<&str> = sides.iter().flatten().map(String::as_str).collect();
            let keeper = sides[BASE].first().map(String::as_str);
            let keeper = keeper.or_else(|| spellings.first().copied());
            for spelling in spellings {
                let holding: Vec<usize> = (0..3)
                    .filter(|&side| lists[side].contains_key(spelling))
                    .collect();
                let to = format!("{folder}{}", leaf(spelling));
                let to = if Some(spelling) == keeper {
                    to
                } else {
                    number(&to, spelling, &lists, &mut taken, &mut given)
                };
                moves.extend(
                    holding
                        .into_iter()
                        .map(|side| (side, spelling.to_owned(), to.clone())),
                );
            }
            continue;
        }
        let [b, o, t] = sides
            .each_ref()
            .map(|paths| paths.first().map(String::as_str));
        let apart = b.is_none()
            && o.zip(t).is_some_and(|(o, t)| {
                lists[OURS][o].1 != lists[THEIRS][t].1 && !leaf(o).nfc().eq(leaf(t).nfc())
            });
        let leaves = [b, o, t].map(|path| path.map(leaf).into_iter().collect());
        let name = choose(&leaves);
        for (side, path) in [(BASE, b), (OURS, o), (THEIRS, t)] {
            let Some(path) = path else { continue };
            let to = if apart {
                let own = format!("{folder}{}", leaf(path));
                let numbered = match numbered {
                    Numbered::Ours => OURS,
                    Numbered::Theirs => THEIRS,
                };
                if side == numbered {
                    number(&own, path, &lists, &mut taken, &mut given)
                } else {
                    own
                }
            } else {
                format!("{folder}{name}")
            };
            moves.push((side, path.to_owned(), to));
        }
    }
    // All taken out before any goes back in.
    let lifted: Vec<_> = moves
        .iter()
        .filter_map(|(side, from, to)| Some((*side, to.clone(), lists[*side].remove(from)?)))
        .collect();
    for (side, to, file) in lifted {
        lists[side].insert(to, file);
    }
    let [base, ours, theirs] = lists.map(|list| {
        list.into_iter()
            .filter(|(to, (from, _))| to != from)
            .map(|(to, (from, _))| (from.to_owned(), to))
            .collect()
    });
    Settled { base, ours, theirs }
}

/// Rule 5.
fn follow_numbers(lists: &mut [Listed<'_>; 3], held: &dyn Fn(&str, &str) -> bool) {
    for (side, other) in [(THEIRS, OURS), (OURS, THEIRS)] {
        let synced: Vec<String> = lists[BASE].keys().cloned().collect();
        for was in &synced {
            let name = fold(was);
            let here: Vec<&String> = lists[side].keys().filter(|p| fold(p) == name).collect();
            if here.is_empty() || here.iter().any(|p| p.nfc().eq(was.nfc())) {
                continue;
            }
            let hash = lists[BASE][was].1;
            let new_name = |path: &str| {
                let folded = fold(path);
                !lists[BASE].keys().any(|p| fold(p) == folded)
            };
            let Some((_, to)) = lists[side]
                .iter()
                .filter_map(|(path, file)| Some((number_of(path, was)?, path, file.1)))
                .filter(|(_, path, now)| new_name(path) && (*now == hash || held(path, hash)))
                .map(|(number, path, _)| (number, path.clone()))
                .min()
            else {
                continue;
            };
            // The other side's file of the synced note: not one this side lists too.
            let mut theirs: Vec<String> = lists[other]
                .keys()
                .filter(|p| fold(p) == name && !lists[side].contains_key(*p))
                .cloned()
                .collect();
            theirs.sort_by_key(|path| !path.nfc().eq(was.nfc()));
            if let Some(from) = theirs.first()
                && !lists[other].contains_key(&to)
                && let Some(file) = lists[other].remove(from)
            {
                lists[other].insert(to.clone(), file);
            }
            if let Some(file) = lists[BASE].remove(was) {
                lists[BASE].insert(to, file);
            }
        }
    }
}

/// A file name as its stem and its extension with the dot.
fn split_extension(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(dot) if dot > 0 => name.split_at(dot),
        _ => (name, ""),
    }
}

/// A stem ending in a number as the app writes one, "name (2)", as the name and the number.
fn split_number(stem: &str) -> Option<(&str, u32)> {
    let (name, number) = stem.strip_suffix(')')?.rsplit_once(" (")?;
    let number = number.parse().ok().filter(|n| (2..100).contains(n))?;
    (!name.is_empty()).then_some((name, number))
}

/// The number `path` has where it is `was` numbered.
fn number_of(path: &str, was: &str) -> Option<u32> {
    let folder = |p: &str| fold(&p[..p.len() - leaf(p).len()]);
    let ((stem, extension), (was_stem, was_extension)) =
        (split_extension(leaf(path)), split_extension(leaf(was)));
    let (name, number) = split_number(stem)?;
    let is = |other: &str| fold(name) == fold(other);
    (folder(path) == folder(was)
        && fold(extension) == fold(was_extension)
        && (is(was_stem) || split_number(was_stem).is_some_and(|(name, _)| is(name))))
    .then_some(number)
}

/// The first free numbered name for `path`, which the file at `from` is to take: "name (2)",
/// then 3 and on. A name that already ends in a number counts on from the name without it,
/// where that is taken too. A name a list holds with the same bytes, in a list that does not
/// hold `from`, is that very file, numbered before.
fn number(
    path: &str,
    from: &str,
    lists: &[Listed<'_>; 3],
    taken: &mut BTreeSet<String>,
    given: &mut BTreeSet<String>,
) -> String {
    let folder = &path[..path.len() - leaf(path).len()];
    let (stem, extension) = split_extension(leaf(path));
    let stem = split_number(stem)
        .map(|(name, _)| name)
        .filter(|name| taken.contains(&fold(&format!("{folder}{name}{extension}"))))
        .unwrap_or(stem);
    let hash = lists.iter().find_map(|list| Some(list.get(from)?.1));
    let mut n = 2u64;
    loop {
        let to = format!("{folder}{stem} ({n}){extension}");
        let same = |list: &Listed<'_>| {
            list.get(&to)
                .is_some_and(|file| Some(file.1) == hash && !list.contains_key(from))
        };
        let key = fold(&to);
        let others = |list: &Listed<'_>| list.keys().any(|p| *p != to && fold(p) == key);
        let free = !taken.contains(&key)
            || (!given.contains(&key)
                && lists.iter().any(same)
                && lists
                    .iter()
                    .all(|list| !others(list) && (same(list) || !list.contains_key(&to))));
        if free {
            taken.insert(key.clone());
            given.insert(key);
            return to;
        }
        n += 1;
    }
}

fn leaf(path: &str) -> &str {
    path.rsplit_once('/').map_or(path, |(_, name)| name)
}

/// Each folder `path` is in, from the top: what it folds to, and how it is spelled here.
pub(crate) fn folders_of(path: &str) -> impl Iterator<Item = (String, &str)> {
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

/// A note of the last synced list: the version it had and, where this device still stores it,
/// that version's text.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Known<'a> {
    pub(crate) hash: &'a str,
    pub(crate) ids: &'a BTreeSet<NoteId>,
    pub(crate) text: Option<&'a str>,
}

/// A file on this disk. Its text is read only where it is not as last synced.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Here<'a> {
    pub(crate) hash: &'a str,
    pub(crate) text: Option<&'a str>,
}

/// A line that more loose notes than this have says little, and is counted only for the note
/// at the file's own path.
const COMMON_LINE: usize = 8;

#[cfg(test)]
std::thread_local! {
    static LOOKUPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// How much of a note a file holds: all of it byte for byte, or so many lines.
type Shared = (bool, usize);

/// How often each line that is not blank stands in `text`, and how many there are.
fn lines_of(text: Option<&str>) -> (HashMap<&str, usize>, usize) {
    let mut counts = HashMap::new();
    let mut all = 0;
    for line in text
        .into_iter()
        .flat_map(str::lines)
        .filter(|line| !line.trim().is_empty())
    {
        *counts.entry(line).or_default() += 1;
        all += 1;
    }
    (counts, all)
}

/// Which note each file here is (design "Which note a file on this disk is"), as the ids of
/// the note at the file's path. A file that is not named is new.
///
/// A file at a path of the last synced list with its bytes is that note. The others are told
/// by the lines they share with the notes that have no such file: a note renamed, or renamed
/// and edited, keeps its ids. `theirs` finds a note again where a round was cut after its
/// rename.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "settle takes it in the next commit")
)]
pub(crate) fn own_notes(
    base: &BTreeMap<&str, Known<'_>>,
    here: &BTreeMap<&str, Here<'_>>,
    theirs: &BTreeMap<&str, &BTreeSet<NoteId>>,
) -> BTreeMap<String, BTreeSet<NoteId>> {
    let mut found: BTreeMap<String, BTreeSet<NoteId>> = BTreeMap::new();
    let mut loose = Vec::new();
    for (&path, file) in here.iter().filter(|(path, _)| !is_own_file(path)) {
        match base.get(path).filter(|note| note.hash == file.hash) {
            Some(note) => {
                found.insert(path.to_owned(), note.ids.clone());
            }
            None => loose.push((path, *file)),
        }
    }
    let notes: Vec<(&str, Known<'_>)> = base
        .iter()
        .filter(|(path, note)| !is_own_file(path) && !note.ids.is_empty())
        .filter(|(path, _)| !found.contains_key(**path))
        .map(|(path, note)| (*path, *note))
        .collect();
    let picks = picks(&notes, &loose);

    // A note of another path is taken only where no file is at its own, or the file there
    // took another note: two names swapped.
    let counts = |file: &str, note: usize| {
        let path = notes.get(note).map_or("", |(path, _)| path);
        path == file
            || !here.contains_key(path)
            || loose
                .iter()
                .zip(&picks)
                .any(|((at, _), pick)| *at == path && pick.is_some_and(|(other, _)| other != note))
    };
    // Of several files that picked one note, the one at its path, then the most lines, then
    // the first path.
    let mut taken: BTreeMap<usize, (bool, Shared, Reverse<&str>)> = BTreeMap::new();
    for (&(file, _), pick) in loose.iter().zip(&picks) {
        if let &Some((note, shared)) = pick
            && counts(file, note)
        {
            let own = notes.get(note).is_some_and(|(path, _)| *path == file);
            let claim = (own, shared, Reverse(file));
            let held = taken.entry(note).or_insert(claim);
            *held = (*held).max(claim);
        }
    }
    let mut assigned = vec![false; notes.len()];
    for (&note, &(_, _, Reverse(file))) in &taken {
        if let Some(((_, known), taken)) = notes.get(note).zip(assigned.get_mut(note)) {
            found.insert(file.to_owned(), known.ids.clone());
            *taken = true;
        }
    }
    // Any other file is the note at exactly its own path, if that one is free: a plain edit.
    for &(file, _) in &loose {
        if found.contains_key(file) {
            continue;
        }
        if let Ok(note) = notes.binary_search_by_key(&file, |(path, _)| path)
            && let Some(((_, known), taken)) = notes.get(note).zip(assigned.get_mut(note))
            && !*taken
        {
            found.insert(file.to_owned(), known.ids.clone());
            *taken = true;
        }
    }
    // Else it may be the note the server has here and no file is: a round was cut after its
    // rename.
    let mut present: BTreeSet<NoteId> = found.values().flatten().copied().collect();
    for &(file, _) in &loose {
        if found.contains_key(file) {
            continue;
        }
        if let Some(ids) = theirs.get(file)
            && !ids.is_empty()
            && ids.iter().all(|id| !present.contains(id))
        {
            found.insert(file.to_owned(), (*ids).clone());
            present.extend(ids.iter().copied());
        }
    }
    found
}

/// The note each loose file picks, by index, with what it shares with it.
fn picks(notes: &[(&str, Known<'_>)], loose: &[(&str, Here<'_>)]) -> Vec<Option<(usize, Shared)>> {
    if notes.is_empty() {
        return vec![None; loose.len()];
    }
    let texts: Vec<(HashMap<&str, usize>, usize)> =
        notes.iter().map(|(_, note)| lines_of(note.text)).collect();
    let mut holders: HashMap<&str, Vec<(usize, usize)>> = HashMap::new();
    let mut by_hash: HashMap<&str, Vec<usize>> = HashMap::new();
    for (note, ((_, known), (lines, _))) in notes.iter().zip(&texts).enumerate() {
        by_hash.entry(known.hash).or_default().push(note);
        for (&line, &count) in lines {
            holders.entry(line).or_default().push((note, count));
        }
    }
    loose
        .iter()
        .map(|&(path, file)| {
            let own = notes.binary_search_by_key(&path, |(path, _)| path).ok();
            let (lines, all) = lines_of(file.text);
            let mut shared: BTreeMap<usize, usize> = BTreeMap::new();
            for (&line, &count) in &lines {
                let Some(held) = holders.get(line) else {
                    continue;
                };
                let common = held.len() > COMMON_LINE;
                let own_only = own.filter(|_| common).and_then(|own| {
                    let count = texts.get(own)?.0.get(line)?;
                    Some((own, *count))
                });
                for &(note, there) in if common {
                    own_only.as_slice()
                } else {
                    held.as_slice()
                } {
                    #[cfg(test)]
                    LOOKUPS.set(LOOKUPS.get() + 1);
                    *shared.entry(note).or_default() += count.min(there);
                }
            }
            let mut with: BTreeMap<usize, Shared> = shared
                .into_iter()
                .map(|(note, lines)| (note, (false, lines)))
                .collect();
            for &note in by_hash.get(file.hash).into_iter().flatten() {
                with.insert(note, (true, all));
            }
            // The most, then the note at this path, then the first path.
            let (note, most) = with
                .iter()
                .map(|(&note, &shared)| (note, shared))
                .max_by_key(|&(note, shared)| (shared, Some(note) == own, Reverse(note)))?;
            let far_enough = match own {
                Some(own) if own == note => true,
                Some(own) => most > with.get(&own).copied().unwrap_or_default(),
                // At a path the list does not have, at least half of the longer text.
                None => most.0 || most.1 * 2 >= all.max(texts.get(note)?.1),
            };
            far_enough.then_some((note, most))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn go(base: &Hashes<'_>, ours: &Hashes<'_>, theirs: &Hashes<'_>) -> Settled {
        settle(base, ours, theirs, Numbered::Ours, &|_, _| false)
    }

    fn list<'a>(files: &[(&'a str, &'a str)]) -> Hashes<'a> {
        files.iter().copied().collect()
    }

    fn moves(moves: &[(&str, &str)]) -> Vec<(String, String)> {
        moves
            .iter()
            .map(|(from, to)| ((*from).to_owned(), (*to).to_owned()))
            .collect()
    }

    /// Which note each file of `here` is, by number. A version is its own hash, and a note's
    /// text is stored unless its path ends in `.png`.
    fn owned(
        base: &[(&str, &str, u8)],
        here: &[(&str, &str)],
        theirs: &[(&str, u8)],
    ) -> Vec<(String, u8)> {
        let id = |n: u8| BTreeSet::from([NoteId::from_bytes([0, 0, 0, 0, 0, 0, 0, n])]);
        let ids: Vec<_> = base.iter().map(|&(_, _, n)| id(n)).collect();
        let their_ids: Vec<_> = theirs.iter().map(|&(_, n)| id(n)).collect();
        let base = base
            .iter()
            .zip(&ids)
            .map(|(&(path, text, _), ids)| {
                let known = Known {
                    hash: text,
                    ids,
                    text: (path.rsplit('.').next() != Some("png")).then_some(text),
                };
                (path, known)
            })
            .collect();
        let here = here
            .iter()
            .map(|&(path, text)| {
                let text_here = (path.rsplit('.').next() != Some("png")).then_some(text);
                (
                    path,
                    Here {
                        hash: text,
                        text: text_here,
                    },
                )
            })
            .collect();
        let theirs = theirs
            .iter()
            .map(|(path, _)| *path)
            .zip(&their_ids)
            .collect();
        own_notes(&base, &here, &theirs)
            .into_iter()
            .map(|(path, ids)| {
                let n = ids.iter().next().and_then(|i| i.to_string().pop());
                let n = n.and_then(|c| c.to_digit(32)).unwrap_or_default();
                (path, u8::try_from(n).unwrap_or_default())
            })
            .collect()
    }

    fn are(files: &[(&str, u8)]) -> Vec<(String, u8)> {
        let mut files: Vec<(String, u8)> = files
            .iter()
            .map(|&(path, n)| (path.to_owned(), n))
            .collect();
        files.sort();
        files
    }

    const A: &str = "# A\n\none\ntwo\nthree\n";
    const B: &str = "# B\nfour\nfive\nsix\n";

    #[test]
    fn a_note_is_the_same_where_it_stands_or_where_its_lines_went() {
        let base = [("a.md", A, 1), ("b.md", B, 2)];
        // Untouched, and edited out of all likeness at its own path.
        assert_eq!(
            owned(&base, &[("a.md", A), ("b.md", "new\n")], &[]),
            are(&[("a.md", 1), ("b.md", 2)])
        );
        // Renamed, renamed in its capitals, and renamed and edited.
        for (path, text) in [("c.md", A), ("A.md", A), ("c.md", "# A\none\ntwo\nmore\n")] {
            assert_eq!(
                owned(&base, &[(path, text), ("b.md", B)], &[]),
                are(&[(path, 1), ("b.md", 2)]),
                "{path} {text}"
            );
        }
        // Onto the name of a deleted note, edited on the way.
        let moved = "# A\none\ntwo\nthree\nmore\n";
        assert_eq!(owned(&base, &[("b.md", moved)], &[]), are(&[("b.md", 1)]));
        // More than half replaced under a new name: a new note.
        let other = "# A\nx\ny\nz\n";
        assert_eq!(
            owned(&base, &[("c.md", other), ("b.md", B)], &[]),
            are(&[("b.md", 2)])
        );
    }

    #[test]
    fn two_names_swapped_here() {
        let base = [("a.md", A, 1), ("b.md", B, 2)];
        assert_eq!(
            owned(&base, &[("a.md", B), ("b.md", A)], &[]),
            are(&[("a.md", 2), ("b.md", 1)])
        );
    }

    #[test]
    fn a_copy_is_a_new_note() {
        let base = [("a.md", A, 1)];
        assert_eq!(
            owned(&base, &[("a.md", A), ("a copy.md", A)], &[]),
            are(&[("a.md", 1)])
        );
        // Also where the note was edited after.
        let edited = "# A\n\none\ntwo\nthree\nfour\n";
        assert_eq!(
            owned(&base, &[("a.md", edited), ("a copy.md", A)], &[]),
            are(&[("a.md", 1)])
        );
    }

    #[test]
    fn text_moved_between_two_notes_moves_no_note() {
        let base = [("a.md", A, 1), ("b.md", B, 2)];
        let all = "# A\n# B\none\ntwo\nthree\nfour\nfive\nsix\n";
        assert_eq!(
            owned(&base, &[("a.md", "# A\n"), ("b.md", all)], &[]),
            are(&[("a.md", 1), ("b.md", 2)])
        );
    }

    #[test]
    fn a_picture_is_told_by_its_bytes() {
        let base = [("a.png", "1", 1), ("b.png", "2", 2)];
        assert_eq!(
            owned(&base, &[("c.png", "1"), ("b.png", "3")], &[]),
            are(&[("b.png", 2), ("c.png", 1)])
        );
    }

    #[test]
    fn a_rename_cut_short_is_found_in_their_list() {
        // The file has its new name and text, the last synced list still the old.
        let base = [("a.md", A, 1)];
        let theirs = [("c.md", 1)];
        assert_eq!(
            owned(&base, &[("c.md", "other\n")], &theirs),
            are(&[("c.md", 1)])
        );
        // Not where a file here is that note already.
        assert_eq!(
            owned(&base, &[("a.md", A), ("c.md", "other\n")], &theirs),
            are(&[("a.md", 1)])
        );
    }

    #[test]
    fn finding_notes_is_one_pass_over_their_lines() {
        let texts: Vec<(String, String)> = (0..200)
            .map(|i| {
                (
                    format!("{i:03}.md"),
                    format!("# Day\n- [ ]\nnote {i}\nend\n"),
                )
            })
            .collect();
        let base: Vec<(&str, &str, u8)> = texts
            .iter()
            .map(|(path, text)| (path.as_str(), text.as_str(), 1))
            .collect();
        let edited: Vec<(&str, String)> = texts
            .iter()
            .map(|(path, text)| (path.as_str(), format!("{text}more\n")))
            .collect();
        let here: Vec<(&str, &str)> = edited.iter().map(|(p, t)| (*p, t.as_str())).collect();
        LOOKUPS.set(0);
        assert_eq!(owned(&base, &here, &[]).len(), 200);
        // Four lines of each edited note, those that every note has for its own only.
        assert!(LOOKUPS.get() <= 200 * 4, "{}", LOOKUPS.get());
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
        let s = go(&old, &old, &new);
        assert_eq!(s.base, moves(&[("a.md", "A.md")]));
        assert_eq!(s.ours, moves(&[("a.md", "A.md")]));
        assert_eq!(s.theirs, moves(&[]));
        // Ours renamed.
        let s = go(&old, &new, &old);
        assert_eq!(s.theirs, moves(&[("a.md", "A.md")]));
        assert_eq!(s.ours, moves(&[]));
        // Both did: theirs.
        let s = go(&old, &list(&[("A.MD", "3")]), &new);
        assert_eq!(s.ours, moves(&[("A.MD", "A.md")]));
        assert_eq!(s.theirs, moves(&[]));
    }

    #[test]
    fn how_an_accent_is_stored_is_no_rename() {
        let composed = list(&[("\u{e9}.md", "1")]);
        let apart = list(&[("e\u{301}.md", "1")]);
        let s = go(&composed, &apart, &composed);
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
        let s = go(&base, &ours, &theirs);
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
        let s = go(&none, &list(&[("a.md", "1")]), &list(&[("A.md", "1")]));
        assert_eq!(s.ours, moves(&[("a.md", "A.md")]));
    }

    #[test]
    fn two_new_notes_of_one_name_are_numbered() {
        let none = Hashes::new();
        let (ours, theirs) = (list(&[("meeting.md", "1")]), list(&[("Meeting.md", "2")]));
        let s = go(&none, &ours, &theirs);
        assert_eq!(s.ours, moves(&[("meeting.md", "meeting (2).md")]));
        assert_eq!(s.theirs, moves(&[]));
        let s = settle(&none, &ours, &theirs, Numbered::Theirs, &|_, _| false);
        assert_eq!(s.theirs, moves(&[("Meeting.md", "Meeting (2).md")]));
        assert_eq!(s.ours, moves(&[]));
        // Exactly one name on both is one note with both versions.
        let same = list(&[("meeting.md", "2")]);
        assert_eq!(go(&none, &ours, &same), Settled::default());
        // A note of another folder is another name.
        let other = list(&[("a/Meeting.md", "2")]);
        assert_eq!(go(&none, &ours, &other), Settled::default());
    }

    #[test]
    fn a_number_is_the_first_free_one() {
        let none = Hashes::new();
        let theirs = list(&[("Meeting.md", "2"), ("meeting (2).md", "3")]);
        let s = go(&none, &list(&[("meeting.md", "1")]), &theirs);
        assert_eq!(s.ours, moves(&[("meeting.md", "meeting (3).md")]));
        // A name that ends in a number counts on from the name without it.
        let theirs = list(&[("Meeting.md", "2"), ("Meeting (2).md", "3")]);
        let s = go(&none, &list(&[("meeting (2).md", "1")]), &theirs);
        assert_eq!(s.ours, moves(&[("meeting (2).md", "meeting (3).md")]));
        // Where there is none, the number is part of the name.
        let s = go(
            &none,
            &list(&[("plan (2).md", "1")]),
            &list(&[("Plan (2).md", "2")]),
        );
        assert_eq!(s.ours, moves(&[("plan (2).md", "plan (2) (2).md")]));
        let s = go(&none, &list(&[("a", "1")]), &list(&[("A", "2")]));
        assert_eq!(s.ours, moves(&[("a", "a (2)")]));
    }

    #[test]
    fn two_files_of_one_name_in_one_list_are_numbered() {
        let base = list(&[("a.md", "1")]);
        let two = list(&[("A.md", "2"), ("a.md", "1")]);
        let s = go(&base, &base, &two);
        assert_eq!(s.theirs, moves(&[("A.md", "A (2).md")]));
        assert_eq!((s.base, s.ours), (moves(&[]), moves(&[])));
        // Neither synced: the first in byte order keeps the name.
        let s = go(&Hashes::new(), &two, &Hashes::new());
        assert_eq!(s.ours, moves(&[("a.md", "a (2).md")]));
        // Numbered here and not yet published: the same number again, no third file.
        let here = list(&[("A.md", "2"), ("a (2).md", "1")]);
        let s = go(&Hashes::new(), &here, &two);
        assert_eq!(s.theirs, moves(&[("a.md", "a (2).md")]));
    }

    #[test]
    fn a_numbering_made_elsewhere_is_followed() {
        let base = list(&[("meeting.md", "1")]);
        let ours = list(&[("meeting.md", "edit")]);
        let theirs = list(&[("Meeting.md", "2"), ("meeting (2).md", "1")]);
        let s = go(&base, &ours, &theirs);
        assert_eq!(s.base, moves(&[("meeting.md", "meeting (2).md")]));
        assert_eq!(s.ours, moves(&[("meeting.md", "meeting (2).md")]));
        assert_eq!(s.theirs, moves(&[]));
        // Moved on disk by a round that was cut short.
        let s = go(&base, &list(&[("meeting (2).md", "edit")]), &theirs);
        assert_eq!(s.base, moves(&[("meeting.md", "meeting (2).md")]));
        assert_eq!(s.ours, moves(&[]));
        // Edited since it was numbered: its history holds what was synced.
        let edited = list(&[("Meeting.md", "2"), ("meeting (2).md", "3")]);
        let s = settle(&base, &ours, &edited, Numbered::Ours, &|path, hash| {
            (path, hash) == ("meeting (2).md", "1")
        });
        assert_eq!(s.ours, moves(&[("meeting.md", "meeting (2).md")]));
        // A rename of its capitals is no numbering.
        let s = go(&base, &ours, &list(&[("Meeting.md", "1")]));
        assert_eq!(s.ours, moves(&[("meeting.md", "Meeting.md")]));
    }

    #[test]
    fn the_apps_own_files_are_not_respelled() {
        let a = list(&[(".delu/drafts/a", "1")]);
        let b = list(&[(".delu/drafts/A", "1")]);
        assert_eq!(go(&a, &a, &b), Settled::default());
    }

    fn files() -> impl Strategy<Value = BTreeMap<String, String>> {
        let name = prop_oneof![
            Just("a.md"),
            Just("A.md"),
            Just("b.md"),
            Just("a (2).md"),
            Just("A (2).md"),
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
            let s = go(&of(&base), &of(&ours), &of(&theirs));
            prop_assert_eq!(&s, &go(&of(&base), &of(&ours), &of(&theirs)));
            let (b, o, t) = (
                apply(&base, &s.base),
                apply(&ours, &s.ours),
                apply(&theirs, &s.theirs),
            );
            prop_assert_eq!((b.len(), o.len(), t.len()), (base.len(), ours.len(), theirs.len()));
            prop_assert_eq!(go(&of(&b), &of(&o), &of(&t)), Settled::default());
            for list in [&b, &o, &t] {
                let names: BTreeSet<String> = list.keys().map(|path| fold(path)).collect();
                prop_assert_eq!(names.len(), list.len(), "{:?}", list);
            }
        }
    }
}
