//! One name is one name on every device (sync-protocol section 4). macOS, Windows and
//! Android's shared storage take two paths that differ only in capitals, or only in how an
//! accent is stored, for one file. No disk is asked which it is: a Linux device follows the
//! same rule, or its notes could not reach the others.
//!
//! [`settle`] is the one place that holds the rules. It is a pure function of the last synced
//! list, this side's and theirs, each file with its hash and the ids of its note, so two
//! devices that settle the same lists write the same names, and settling the result again
//! changes nothing. No clock, device name or random number.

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
    #[cfg(test)]
    FOLDS.set(FOLDS.get() + 1);
    if path.is_ascii() {
        return path.to_ascii_lowercase();
    }
    let decomposed: String = path.nfd().collect();
    UniCase::unicode(decomposed)
        .to_folded_case()
        .nfd()
        .collect()
}

/// A file of a list: the hash of its bytes and the ids of its note.
#[derive(Debug, Clone, Copy)]
pub(crate) struct File<'a> {
    pub(crate) hash: &'a str,
    pub(crate) ids: &'a BTreeSet<NoteId>,
}

/// A list of files by path.
pub(crate) type Files<'a> = BTreeMap<&'a str, File<'a>>;

/// What each of the three lists has to change: the paths spelled anew, as (from, to), and the
/// paths it drops before that.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Settled {
    pub(crate) base: Vec<(String, String)>,
    pub(crate) ours: Vec<(String, String)>,
    pub(crate) theirs: Vec<(String, String)>,
    /// Entries that are no base of anything: a note gone from both sides whose name another
    /// takes, or one side's rename of a note the other deleted.
    pub(crate) base_gone: Vec<String>,
    /// Files to delete here, unchanged and deleted there, before another takes their name.
    pub(crate) ours_gone: Vec<String>,
    /// Entries deleted here whose name another takes in their list.
    pub(crate) theirs_gone: Vec<String>,
}

impl Settled {
    /// Every move, whichever list it is in.
    pub(crate) fn all(&self) -> impl Iterator<Item = &(String, String)> {
        self.base.iter().chain(&self.ours).chain(&self.theirs)
    }

    /// Leaves every list as it is for the names in `paths`.
    pub(crate) fn leave(&mut self, paths: &[String]) {
        if paths.is_empty() {
            return;
        }
        let left: BTreeSet<String> = paths.iter().map(|path| fold(path)).collect();
        for moves in [&mut self.base, &mut self.ours, &mut self.theirs] {
            moves.retain(|(from, _)| !left.contains(&fold(from)));
        }
        for gone in [&mut self.base_gone, &mut self.theirs_gone] {
            gone.retain(|path| !left.contains(&fold(path)));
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

/// The spellings of one folder in the last synced list, ours and theirs.
type Spellings<'a> = [BTreeSet<&'a str>; 3];

/// Whether a move gives a file another name, not only a new spelling: links have to follow.
pub(crate) fn renumbered(from: &str, to: &str) -> bool {
    fold(from) != fold(to)
}

/// Which side takes the number where two notes meet under one name (rule 4): the one not in
/// the synced copy. In a round that is this device's; where two heads are merged, the later
/// head's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Numbered {
    Ours,
    Theirs,
}

const BASE: usize = 0;
const OURS: usize = 1;
const THEIRS: usize = 2;

/// Each name folded once.
#[derive(Default)]
struct Folds(HashMap<String, String>);

impl Folds {
    fn of(&mut self, path: &str) -> String {
        if let Some(folded) = self.0.get(path) {
            return folded.clone();
        }
        let folded = fold(path);
        self.0.insert(path.to_owned(), folded.clone());
        folded
    }
}

/// The folders of all three lists, to spell a path as rule 1 has it.
struct Folders<'a>(BTreeMap<String, Spellings<'a>>);

impl<'a> Folders<'a> {
    fn of(lists: &[Files<'a>; 3], folds: &mut Folds) -> Self {
        let mut folders: BTreeMap<String, Spellings<'a>> = BTreeMap::new();
        for (side, list) in lists.iter().enumerate() {
            for &path in list.keys() {
                for (end, _) in path.match_indices('/') {
                    let folder = &path[..end];
                    folders.entry(folds.of(folder)).or_default()[side].insert(leaf(folder));
                }
            }
        }
        Self(folders)
    }

    fn spell(&self, path: &str, folds: &mut Folds) -> String {
        let mut spelled = String::new();
        for (end, _) in path.match_indices('/') {
            if let Some(spellings) = self.0.get(&folds.of(&path[..end])) {
                spelled.push_str(choose(spellings));
                spelled.push('/');
            }
        }
        spelled.push_str(leaf(path));
        spelled
    }
}

/// One note: the path each list has it at, and the path it is to have.
#[derive(Debug, Default)]
struct Note<'a> {
    at: [Option<&'a str>; 3],
    to: String,
    /// Whether the last synced list has it, also where its entry there is dropped.
    synced: bool,
}

/// The notes of the three lists: entries that share an id are one. An entry with no id (a
/// copy a merge of two heads made, not yet sent) is one with those at its own path.
fn notes<'a>(lists: &[Files<'a>; 3], told: Ids) -> Vec<Note<'a>> {
    let mut notes: Vec<Note<'a>> = Vec::new();
    let unseen = Seen::new(lists, told);
    // The ids of each note.
    let mut held: Vec<BTreeSet<NoteId>> = Vec::new();
    let mut by_id: HashMap<NoteId, usize> = HashMap::new();
    let mut by_path: HashMap<&str, usize> = HashMap::new();
    for (side, list) in lists.iter().enumerate() {
        for (&path, file) in list {
            let by_name = file.ids.is_empty()
                || (told == Ids::Carried && file.ids.is_disjoint(&unseen.moved));
            let found = if by_name {
                by_path.get(path).copied()
            } else {
                file.ids.iter().find_map(|id| by_id.get(id).copied())
            };
            let found = found.filter(|&note| {
                notes[note].at[side].is_none() && !(by_name && unseen.apart(&held[note], file.ids))
            });
            let note = found.unwrap_or_else(|| {
                notes.push(Note::default());
                held.push(BTreeSet::new());
                notes.len() - 1
            });
            notes[note].at[side] = Some(path);
            held[note].extend(file.ids.iter().copied());
            for &id in file.ids {
                by_id.entry(id).or_insert(note);
            }
            if by_name {
                by_path.entry(path).or_insert(note);
            }
        }
    }
    notes
}

/// What is known of the notes where their history was not seen, and files are matched by path.
/// Two that meet at a path and share no id are two notes when this device synced both, or when
/// their list has ours at another path. Otherwise nothing is known of them. Where the history
/// was seen there is nothing to know: ids tell it all.
#[derive(Default)]
struct Seen {
    /// Every id of the last synced list.
    synced: BTreeSet<NoteId>,
    /// Ids their list has, at another path than the file here: that note lives there now, so
    /// its id is followed as where the history was seen.
    moved: BTreeSet<NoteId>,
    carried: bool,
}

impl Seen {
    fn new(lists: &[Files<'_>; 3], told: Ids) -> Self {
        if told == Ids::TellMoves {
            return Self::default();
        }
        let ids = |list: &Files<'_>| -> BTreeSet<NoteId> {
            list.values()
                .flat_map(|file| file.ids.iter().copied())
                .collect()
        };
        let theirs = ids(&lists[THEIRS]);
        let mut moved = BTreeSet::new();
        for (path, ours) in &lists[OURS] {
            if let Some(there) = lists[THEIRS].get(path)
                && !there.ids.is_empty()
                && ours.ids.is_disjoint(there.ids)
            {
                moved.extend(ours.ids.intersection(&theirs));
            }
        }
        Self {
            synced: ids(&lists[BASE]),
            moved,
            carried: true,
        }
    }

    /// Whether a file with `ids` is known to be another note than the one holding `held`.
    fn apart(&self, held: &BTreeSet<NoteId>, ids: &BTreeSet<NoteId>) -> bool {
        let both = !self.synced.is_disjoint(held) && !self.synced.is_disjoint(ids);
        self.carried
            && !held.is_empty()
            && !ids.is_empty()
            && held.is_disjoint(ids)
            && (both || !held.is_disjoint(&self.moved))
    }
}

/// What the ids of the three lists are good for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Ids {
    /// Their list descends from the last synced one: an id at another path is that note,
    /// moved.
    TellMoves,
    /// It does not, or not as far as can be seen: files are matched by path, and ids are only
    /// carried.
    Carried,
}

/// Whether a note still wants its name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Fate {
    Kept,
    /// Deleted there, unchanged here.
    GoingHere,
    /// Deleted here, unchanged there.
    GoingThere,
    /// Deleted on both sides.
    Gone,
}

/// Settles every name in the three lists. Delupad's own files are left out: the app names
/// them.
///
/// 1. A folder has one spelling: that of the side that renamed it, theirs where both did.
/// 2. Entries that share an id are one note. Its path is that of the side that moved it from
///    the path the last synced list has, theirs where both did. A difference only in how an
///    accent is stored is no move.
/// 3. A note deleted on one side and unchanged on the other is deleted. Edited or renamed on
///    the other, it stays.
/// 4. Two notes never share a name. Two new ones of exactly one path, or of the same bytes,
///    are joined into one. Else one takes a number: the note that has the name in the synced
///    copy keeps it (between two heads, the first head's), else the one the last synced list
///    has there, else the first in byte order.
///
/// So no list holds two files of one name afterwards, but for one that is about to be
/// deleted on a disk that keeps both.
pub(crate) fn settle(
    base: &Files<'_>,
    ours: &Files<'_>,
    theirs: &Files<'_>,
    numbered: Numbered,
    told: Ids,
) -> Settled {
    let lists: [Files<'_>; 3] = [base, ours, theirs].map(|list| {
        list.iter()
            .filter(|(path, _)| !is_own_file(path))
            .map(|(&path, &file)| (path, file))
            .collect()
    });
    // No file is new, renamed or deleted: there is no name to look at.
    let as_synced = |list: &Files<'_>| {
        list.len() == lists[BASE].len()
            && list
                .iter()
                .zip(&lists[BASE])
                .all(|((path, file), (was, synced))| path == was && file.ids == synced.ids)
    };
    if as_synced(&lists[OURS]) && as_synced(&lists[THEIRS]) {
        return Settled::default();
    }

    let mut settled = Settled::default();
    let mut folds = Folds::default();
    let folders = Folders::of(&lists, &mut folds);
    let mut notes = notes(&lists, told);
    let fates = place(&mut notes, &lists, &folders, &mut folds, &mut settled);
    let holders = share_names(&mut notes, &fates, &lists, numbered, &mut folds);
    make_way(&mut notes, &fates, &holders, &mut folds, &mut settled);

    spelled_anew(&notes, &fates, &lists, &mut settled);
    for moves in [&mut settled.base, &mut settled.ours, &mut settled.theirs] {
        moves.sort();
    }
    settled
}

/// The entries that are not at the path their note is to have.
fn spelled_anew(notes: &[Note<'_>], fates: &[Fate], lists: &[Files<'_>; 3], settled: &mut Settled) {
    // The notes that stay first. One that is going takes its folder's spelling only where
    // nothing stands there.
    let mut taken: [BTreeSet<&str>; 3] = Default::default();
    for kept in [true, false] {
        for (note, _) in notes
            .iter()
            .zip(fates)
            .filter(|(_, fate)| (**fate == Fate::Kept) == kept)
        {
            for (side, moves) in [&mut settled.base, &mut settled.ours, &mut settled.theirs]
                .into_iter()
                .enumerate()
            {
                if let Some(path) = note.at[side]
                    && path != note.to
                    && (kept
                        || !lists[side].contains_key(note.to.as_str())
                        || moves.iter().any(|(from, _)| *from == note.to))
                    && taken[side].insert(&note.to)
                {
                    moves.push((path.to_owned(), note.to.clone()));
                }
            }
        }
    }
}

/// Gives each note the path rules 1 and 2 have for it, and says whether it is going.
fn place(
    notes: &mut [Note<'_>],
    lists: &[Files<'_>; 3],
    folders: &Folders<'_>,
    folds: &mut Folds,
    settled: &mut Settled,
) -> Vec<Fate> {
    let mut fates = Vec::with_capacity(notes.len());
    for note in notes.iter_mut() {
        let [base, ours, theirs] = note
            .at
            .map(|path| path.map(|path| folders.spell(path, folds)));
        let moved = |side: &Option<String>| {
            side.as_ref()
                .zip(base.as_ref())
                .is_some_and(|(now, was)| !now.nfc().eq(was.nfc()))
        };
        let (moved_ours, moved_theirs) = (moved(&ours), moved(&theirs));
        let unchanged = |side: usize| {
            let hash = |side: usize| Some(lists[side].get(note.at[side]?)?.hash);
            hash(side) == hash(BASE)
        };
        let synced = note.at[BASE].is_some();
        let fate = match note.at {
            [Some(_), None, None] => Fate::Gone,
            [Some(_), Some(_), None] if !moved_ours && unchanged(OURS) => Fate::GoingHere,
            [Some(_), None, Some(_)] if !moved_theirs && unchanged(THEIRS) => Fate::GoingThere,
            _ => Fate::Kept,
        };
        // A rename beats a delete: the old entry is no base of the file under its new name.
        if fate == Fate::Kept
            && ((moved_ours && note.at[THEIRS].is_none())
                || (moved_theirs && note.at[OURS].is_none()))
        {
            settled
                .base_gone
                .extend(note.at[BASE].take().map(str::to_owned));
        }
        let to = if moved_theirs {
            theirs
        } else if moved_ours {
            ours
        } else {
            theirs.or(ours).or(base)
        };
        note.to = to.unwrap_or_default();
        note.synced = synced;
        fates.push(fate);
    }

    fates
}

/// Rule 4: one note to a name. Says which note has each.
fn share_names(
    notes: &mut [Note<'_>],
    fates: &[Fate],
    lists: &[Files<'_>; 3],
    numbered: Numbered,
    folds: &mut Folds,
) -> HashMap<String, usize> {
    // The names of the notes that stay.
    let mut wanted: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (index, (note, fate)) in notes.iter().zip(fates).enumerate() {
        if *fate == Fate::Kept {
            wanted.entry(folds.of(&note.to)).or_default().push(index);
        }
    }
    let mut taken: BTreeSet<String> = wanted.keys().cloned().collect();
    for &path in lists.iter().flat_map(BTreeMap::keys) {
        taken.insert(folds.of(path));
    }
    let kept_side = match numbered {
        Numbered::Ours => THEIRS,
        Numbered::Theirs => OURS,
    };
    let mut holders: HashMap<String, usize> = HashMap::new();
    for (name, mut sharing) in wanted {
        if sharing.len() > 1 {
            join(notes, &mut sharing, lists);
            let mut ranked: Vec<(bool, bool, String, usize)> = sharing
                .iter()
                .map(|&index| {
                    let note = &notes[index];
                    let mut lacks =
                        |side: usize| note.at[side].is_none_or(|path| folds.of(path) != name);
                    (lacks(kept_side), lacks(BASE), note.to.clone(), index)
                })
                .collect();
            ranked.sort();
            for (.., index) in ranked.iter().skip(1) {
                notes[*index].to = number(&notes[*index].to, &mut taken, folds);
            }
            sharing = ranked.first().map(|first| first.3).into_iter().collect();
        }
        holders.extend(sharing.first().map(|&first| (name, first)));
    }

    holders
}

/// A note that is going makes way for one that stays.
fn make_way(
    notes: &mut [Note<'_>],
    fates: &[Fate],
    holders: &HashMap<String, usize>,
    folds: &mut Folds,
    settled: &mut Settled,
) {
    for index in 0..notes.len() {
        if fates[index] == Fate::Kept {
            continue;
        }
        // Gone on both sides: its entry says nothing about whatever has its name now.
        if fates[index] == Fate::Gone {
            settled
                .base_gone
                .extend(notes[index].at[BASE].take().map(str::to_owned));
            continue;
        }
        let Some(&holder) = holders.get(&folds.of(&notes[index].to)) else {
            continue;
        };
        let holder = &notes[holder];
        let (to, synced) = (holder.to.clone(), holder.at[BASE].is_some());
        let (here, there) = (holder.at[OURS], holder.at[THEIRS]);
        let note = &mut notes[index];
        let gone = |side: &mut Option<&str>, list: &mut Vec<String>| {
            list.extend(side.take().map(str::to_owned));
        };
        match fates[index] {
            // The file here takes the new one's spelling, to be written over.
            Fate::GoingHere if !synced && here.is_none() => note.to = to,
            Fate::GoingHere if synced || here.is_some_and(|here| here != to) => {
                gone(&mut note.at[OURS], &mut settled.ours_gone);
                gone(&mut note.at[BASE], &mut settled.base_gone);
            }
            Fate::GoingThere if synced || there.is_some_and(|there| there != to) => {
                gone(&mut note.at[THEIRS], &mut settled.theirs_gone);
                gone(&mut note.at[BASE], &mut settled.base_gone);
            }
            _ => {}
        }
    }
}

/// Joins, among the notes that want one name, each new one of this side with a new one of
/// theirs that has exactly its path, else its bytes: both versions are then one note's.
fn join(notes: &mut [Note<'_>], sharing: &mut Vec<usize>, lists: &[Files<'_>; 3]) {
    let only = |note: &Note<'_>, side: usize| {
        !note.synced && note.at[side].is_some() && note.at[OURS + THEIRS - side].is_none()
    };
    for same_path in [true, false] {
        for &theirs in &sharing.clone() {
            if !only(&notes[theirs], THEIRS) {
                continue;
            }
            let Some(path) = notes[theirs].at[THEIRS] else {
                continue;
            };
            let matches = |ours: &usize| {
                only(&notes[*ours], OURS)
                    && notes[*ours].at[OURS].is_some_and(|own| {
                        if same_path {
                            own.nfc().eq(path.nfc())
                        } else {
                            lists[OURS].get(own).map(|file| file.hash)
                                == lists[THEIRS].get(path).map(|file| file.hash)
                        }
                    })
            };
            let Some(ours) = sharing.iter().copied().find(matches) else {
                continue;
            };
            notes[theirs].at[OURS] = notes[ours].at[OURS].take();
            sharing.retain(|&index| index != ours);
        }
    }
}

/// One rename on disk: from, to, and which of the moves it is part of.
pub(crate) type Turn = (String, String, usize);

/// `moves` of the files at `here` as renames that can be made one after another, none onto a
/// file: a move waits for the file at its new name to go, and of files that trade names one
/// goes to a free numbered name first.
pub(crate) fn in_turn<'a>(
    moves: &'a [(String, String)],
    here: impl Iterator<Item = &'a String>,
) -> Vec<Turn> {
    let mut turns = Vec::with_capacity(moves.len());
    if moves.is_empty() {
        return turns;
    }
    let mut folds = Folds::default();
    let mut waiting: Vec<Turn> = moves
        .iter()
        .enumerate()
        .map(|(of, (from, to))| (from.clone(), to.clone(), of))
        .collect();
    // How many files still to be moved stand at each name.
    let mut at: HashMap<String, usize> = HashMap::new();
    for (from, ..) in &waiting {
        *at.entry(folds.of(from)).or_default() += 1;
    }
    let mut taken: Option<BTreeSet<String>> = None;
    let mut here = Some(here);
    while !waiting.is_empty() {
        let mut held = Vec::new();
        let before = turns.len();
        for (from, to, of) in waiting {
            let (was, is) = (folds.of(&from), folds.of(&to));
            // A new spelling of its own name is in nobody's way but that of another file told
            // apart by case alone, where the disk can hold both.
            if at
                .get(&is)
                .is_some_and(|files| *files > usize::from(was == is))
            {
                held.push((from, to, of));
                continue;
            }
            if let Some(files) = at.get_mut(&was) {
                *files = files.saturating_sub(1);
            }
            turns.push((from, to, of));
        }
        waiting = held;
        if turns.len() == before
            && let Some((from, _, of)) = waiting.first().cloned()
        {
            let taken = taken.get_or_insert_with(|| {
                here.take()
                    .into_iter()
                    .flatten()
                    .chain(moves.iter().map(|(_, to)| to))
                    .map(|path| folds.of(path))
                    .collect()
            });
            let aside = number(&from, taken, &mut folds);
            if let Some(files) = at.get_mut(&folds.of(&from)) {
                *files = files.saturating_sub(1);
            }
            turns.push((from, aside.clone(), of));
            if let Some(first) = waiting.first_mut() {
                first.0 = aside;
            }
        }
    }
    turns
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

/// The first free numbered name for `path`: "name (2)", then 3 and on. A name that already
/// ends in a number counts on from the name without it, where that is taken too.
fn number(path: &str, taken: &mut BTreeSet<String>, folds: &mut Folds) -> String {
    let folder = &path[..path.len() - leaf(path).len()];
    let (stem, extension) = split_extension(leaf(path));
    let stem = split_number(stem)
        .map(|(name, _)| name)
        .filter(|name| taken.contains(&folds.of(&format!("{folder}{name}{extension}"))))
        .unwrap_or(stem);
    let mut n = 2u64;
    loop {
        let to = format!("{folder}{stem} ({n}){extension}");
        if taken.insert(folds.of(&to)) {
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
    static FOLDS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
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
/// and edited, keeps its ids. A round that was cut left two records of it: `written`, the
/// files it was about to write, each with the hash and the note, and `theirs`, which has a note
/// at the path it was renamed to.
pub(crate) fn own_notes(
    base: &BTreeMap<&str, Known<'_>>,
    here: &BTreeMap<&str, Here<'_>>,
    theirs: &Files<'_>,
    written: &Files<'_>,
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
    let mut present = present_in(&found);
    as_written(&mut found, &mut present, &mut loose, base, written);
    let notes: Vec<(&str, Known<'_>)> = base
        .iter()
        .filter(|(path, note)| !is_own_file(path) && free(note.ids, &present))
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
    typed_since(&mut found, &mut assigned, &notes, &loose, base, written);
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
    present = present_in(&found);
    for &(file, _) in &loose {
        if found.contains_key(file) {
            continue;
        }
        if let Some(&File { ids, .. }) = theirs.get(file)
            && !ids.is_empty()
            && ids.iter().all(|id| !present.contains(id))
        {
            found.insert(file.to_owned(), ids.clone());
            present.extend(ids.iter().copied());
        }
    }
    found
}

/// Whether a note has no file yet.
fn free(ids: &BTreeSet<NoteId>, present: &BTreeSet<NoteId>) -> bool {
    !ids.is_empty() && ids.iter().all(|id| !present.contains(id))
}

/// The ids of the note a record names: their entry's, or all of them where this device knows
/// the note by one more.
fn note_of(ids: &BTreeSet<NoteId>, base: &BTreeMap<&str, Known<'_>>) -> BTreeSet<NoteId> {
    base.values()
        .find(|note| !note.ids.is_disjoint(ids))
        .map_or_else(|| ids.clone(), |note| note.ids.clone())
}

/// A file just as a cut round was writing it is the note it was writing (step 0). Takes those
/// out of `loose`.
fn as_written(
    found: &mut BTreeMap<String, BTreeSet<NoteId>>,
    present: &mut BTreeSet<NoteId>,
    loose: &mut Vec<(&str, Here<'_>)>,
    base: &BTreeMap<&str, Known<'_>>,
    written: &Files<'_>,
) {
    loose.retain(|&(path, file)| {
        let Some(record) = written.get(path).filter(|record| record.hash == file.hash) else {
            return true;
        };
        let ids = note_of(record.ids, base);
        if !free(&ids, present) {
            return true;
        }
        present.extend(ids.iter().copied());
        found.insert(path.to_owned(), ids);
        false
    });
}

/// A file a cut round was writing, typed into since, is still that note where its text picked
/// none and no other file has it.
fn typed_since(
    found: &mut BTreeMap<String, BTreeSet<NoteId>>,
    assigned: &mut [bool],
    notes: &[(&str, Known<'_>)],
    loose: &[(&str, Here<'_>)],
    base: &BTreeMap<&str, Known<'_>>,
    written: &Files<'_>,
) {
    let mut present = present_in(found);
    for &(file, _) in loose {
        let Some(record) = written.get(file).filter(|_| !found.contains_key(file)) else {
            continue;
        };
        let ids = note_of(record.ids, base);
        let taken = notes
            .iter()
            .position(|(_, note)| !note.ids.is_disjoint(&ids))
            .and_then(|note| assigned.get_mut(note));
        if !free(&ids, &present) || taken.as_deref() == Some(&true) {
            continue;
        }
        if let Some(taken) = taken {
            *taken = true;
        }
        present.extend(ids.iter().copied());
        found.insert(file.to_owned(), ids);
    }
}

/// The ids of the notes that have a file.
fn present_in(found: &BTreeMap<String, BTreeSet<NoteId>>) -> BTreeSet<NoteId> {
    found.values().flatten().copied().collect()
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

    /// A list: each path with its bytes and the number of its note, 0 for none.
    type Owned = BTreeMap<String, (String, BTreeSet<NoteId>)>;

    fn note(n: u8) -> BTreeSet<NoteId> {
        (n > 0)
            .then(|| NoteId::from_bytes([0, 0, 0, 0, 0, 0, 0, n]))
            .into_iter()
            .collect()
    }

    fn list(files: &[(&str, &str, u8)]) -> Owned {
        files
            .iter()
            .map(|&(path, hash, n)| (path.to_owned(), (hash.to_owned(), note(n))))
            .collect()
    }

    fn view(list: &Owned) -> Files<'_> {
        list.iter()
            .map(|(path, (hash, ids))| (path.as_str(), File { hash, ids }))
            .collect()
    }

    fn go(base: &Owned, ours: &Owned, theirs: &Owned) -> Settled {
        settle(
            &view(base),
            &view(ours),
            &view(theirs),
            Numbered::Ours,
            Ids::TellMoves,
        )
    }

    fn moves(moves: &[(&str, &str)]) -> Vec<(String, String)> {
        moves
            .iter()
            .map(|(from, to)| ((*from).to_owned(), (*to).to_owned()))
            .collect()
    }

    #[test]
    fn a_new_spelling_waits_for_the_file_that_stands_there() {
        let all = moves(&[("B.md", "b.md"), ("b.md", "b (2).md")]);
        let here = [String::from("B.md"), String::from("b.md")];
        let turns: Vec<String> = in_turn(&all, here.iter())
            .into_iter()
            .map(|(from, _, _)| from)
            .collect();
        assert_eq!(turns, ["b.md", "B.md"]);
    }

    /// Which note each file of `here` is, by number. A version is its own hash, and a note's
    /// text is stored unless its path ends in `.png`.
    fn owned(
        base: &[(&str, &str, u8)],
        here: &[(&str, &str)],
        theirs: &[(&str, &str, u8)],
    ) -> Vec<(String, u8)> {
        owned_after(base, here, theirs, &[])
    }

    /// [`owned`], after a round cut while it was writing the files of `written`.
    fn owned_after(
        base: &[(&str, &str, u8)],
        here: &[(&str, &str)],
        theirs: &[(&str, &str, u8)],
        written: &[(&str, &str, u8)],
    ) -> Vec<(String, u8)> {
        let id = |n: u8| BTreeSet::from([NoteId::from_bytes([0, 0, 0, 0, 0, 0, 0, n])]);
        let ids: Vec<_> = base.iter().map(|&(_, _, n)| id(n)).collect();
        let their_ids: Vec<_> = theirs.iter().map(|&(_, _, n)| id(n)).collect();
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
            .zip(&their_ids)
            .map(|(&(path, hash, _), ids)| (path, File { hash, ids }))
            .collect();
        let written_ids: Vec<_> = written.iter().map(|&(_, _, n)| id(n)).collect();
        let written = written
            .iter()
            .zip(&written_ids)
            .map(|(&(path, hash, _), ids)| (path, File { hash, ids }))
            .collect();
        own_notes(&base, &here, &theirs, &written)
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
        let theirs = [("c.md", "x", 1)];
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
    fn a_file_a_cut_round_wrote_is_told_by_its_record() {
        // The round wrote a merged text into the renamed file and was cut: no list has the
        // text, and the old one is no longer stored.
        let base = [("a.md", "old\n", 1), ("b.md", B, 2)];
        let written = [("A.md", "merged\n", 1)];
        let with = |here: &[(&str, &str)]| owned_after(&base, here, &[], &written);
        assert_eq!(
            with(&[("A.md", "merged\n"), ("b.md", B)]),
            are(&[("A.md", 1), ("b.md", 2)])
        );
        // Typed into since: still that note.
        assert_eq!(
            with(&[("A.md", "typed\n"), ("b.md", B)]),
            are(&[("A.md", 1), ("b.md", 2)])
        );
        // The record beats the text, where what was written is what another note held.
        assert_eq!(
            owned_after(&base, &[("A.md", B)], &[], &[("A.md", B, 1)]),
            are(&[("A.md", 1)])
        );
        // Not where its text says another note, or the note is in another file.
        assert_eq!(with(&[("A.md", B)]), are(&[("A.md", 2)]));
        assert_eq!(
            with(&[("a.md", "old\n"), ("A.md", "typed\n")]),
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
        let (old, new) = (list(&[("a.md", "1", 1)]), list(&[("A.md", "2", 1)]));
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
        let s = go(&old, &list(&[("c.md", "3", 1)]), &new);
        assert_eq!(s.ours, moves(&[("c.md", "A.md")]));
        assert_eq!(s.theirs, moves(&[]));
    }

    #[test]
    fn a_note_follows_its_id_to_any_name() {
        let base = list(&[("meeting.md", "b", 2)]);
        let ours = list(&[("meeting.md", "edit", 2)]);
        // Numbered, renamed and moved there, whatever it holds by now; another note has the
        // old name.
        for path in ["meeting (2).md", "Meeting with Bo.md", "work/meeting.md"] {
            let theirs = list(&[(path, "other", 2), ("Meeting.md", "a", 1)]);
            let s = go(&base, &ours, &theirs);
            assert_eq!(s.base, moves(&[("meeting.md", path)]));
            assert_eq!(s.ours, moves(&[("meeting.md", path)]));
            assert_eq!(s.theirs, moves(&[]));
            // The same with the sides swapped: our rename is sent, their edit follows.
            let s = go(&base, &theirs, &ours);
            assert_eq!(s.theirs, moves(&[("meeting.md", path)]));
            assert_eq!(s.ours, moves(&[]));
        }
    }

    #[test]
    fn joined_notes_answer_to_both_ids() {
        let mut base = list(&[("a.md", "1", 1)]);
        base.get_mut("a.md").expect("a.md").1.extend(note(2));
        for n in [1, 2] {
            let s = go(
                &base,
                &list(&[("a.md", "1", n)]),
                &list(&[("b.md", "2", n)]),
            );
            assert_eq!(s.ours, moves(&[("a.md", "b.md")]), "{n}");
        }
    }

    #[test]
    fn a_note_deleted_there_is_deleted_unless_it_changed_here() {
        let base = list(&[("a.md", "1", 1)]);
        let none = Owned::new();
        assert_eq!(go(&base, &base, &none), Settled::default());
        assert_eq!(go(&base, &none, &base), Settled::default());
        // Edited, it stays with its id.
        assert_eq!(
            go(&base, &list(&[("a.md", "2", 1)]), &none),
            Settled::default()
        );
        // Renamed, the old entry is no base of the new name, so nothing is deleted by it.
        let renamed = list(&[("b.md", "1", 1)]);
        for s in [go(&base, &renamed, &none), go(&base, &none, &renamed)] {
            assert_eq!(s.base_gone, ["a.md"]);
            assert_eq!(s.all().count(), 0);
        }
    }

    #[test]
    fn a_deleted_twins_name_taken_here_is_not_an_edit_of_it() {
        // Two notes of one template; the second was deleted there and edited here, or not.
        let base = list(&[("m.md", "template", 2)]);
        let theirs = list(&[("M.md", "template and more", 1)]);
        let s = go(&base, &list(&[("m.md", "template", 2)]), &theirs);
        // Unchanged: the file takes the other's spelling, to be written over.
        assert_eq!(s.ours, moves(&[("m.md", "M.md")]));
        assert_eq!(s.base, moves(&[("m.md", "M.md")]));
        let s = go(&base, &list(&[("m.md", "edit", 2)]), &theirs);
        // Edited: it stays, under a number, and the other keeps the name.
        assert_eq!(s.ours, moves(&[("m.md", "m (2).md")]));
        assert_eq!(s.base, moves(&[("m.md", "m (2).md")]));
        assert_eq!(s.theirs, moves(&[]));
        // Deleted here, its name is another's there: no base of that one.
        let s = go(&base, &Owned::new(), &theirs);
        assert_eq!(s.base_gone, ["m.md"]);
        assert_eq!(s.all().count(), 0);
    }

    #[test]
    fn a_going_note_makes_way_for_one_that_moves_onto_its_name() {
        let base = list(&[("a.md", "1", 1), ("b.md", "2", 2)]);
        let there = list(&[("a.md", "2", 2)]);
        // Note 1 was deleted there and note 2 took its name: the file here goes first.
        let s = go(&base, &base, &there);
        assert_eq!(s.ours_gone, ["a.md"]);
        assert_eq!(s.base_gone, ["a.md"]);
        assert_eq!(s.ours, moves(&[("b.md", "a.md")]));
        // The same done here: what their list has of note 1 is taken out of it.
        let s = go(&base, &there, &base);
        assert_eq!(s.theirs_gone, ["a.md"]);
        assert_eq!(s.theirs, moves(&[("b.md", "a.md")]));
    }

    #[test]
    fn how_an_accent_is_stored_is_no_rename() {
        let composed = list(&[("\u{e9}.md", "1", 1)]);
        let apart = list(&[("e\u{301}.md", "1", 1)]);
        let s = go(&composed, &apart, &composed);
        assert_eq!((s.theirs, s.base), (moves(&[]), moves(&[])));
        assert_eq!(s.ours, moves(&[("e\u{301}.md", "\u{e9}.md")]));
    }

    #[test]
    fn a_folder_has_one_spelling() {
        let base = list(&[("notes/a.md", "1", 1), ("notes/b.md", "2", 2)]);
        let ours = list(&[("Notes/a.md", "1", 1), ("Notes/b.md", "2", 2)]);
        let theirs = list(&[
            ("notes/a.md", "1", 1),
            ("notes/b.md", "2", 2),
            ("NOTES/c.md", "3", 3),
        ]);
        // A new file beside the old ones is no rename of the folder.
        let s = go(&base, &ours, &theirs);
        assert_eq!(s.ours, moves(&[]));
        assert_eq!(
            s.theirs,
            moves(&[
                ("NOTES/c.md", "Notes/c.md"),
                ("notes/a.md", "Notes/a.md"),
                ("notes/b.md", "Notes/b.md"),
            ])
        );
    }

    #[test]
    fn two_new_notes_of_one_name_are_joined_or_numbered() {
        let none = Owned::new();
        // The same bytes are one note, in their spelling.
        let s = go(
            &none,
            &list(&[("a.md", "1", 0)]),
            &list(&[("A.md", "1", 2)]),
        );
        assert_eq!(s.ours, moves(&[("a.md", "A.md")]));
        let ours = list(&[("meeting.md", "1", 0)]);
        let theirs = list(&[("Meeting.md", "2", 2)]);
        let s = go(&none, &ours, &theirs);
        assert_eq!(s.ours, moves(&[("meeting.md", "meeting (2).md")]));
        assert_eq!(s.theirs, moves(&[]));
        // Between two heads the second takes the number.
        let s = settle(
            &view(&none),
            &view(&ours),
            &view(&theirs),
            Numbered::Theirs,
            Ids::TellMoves,
        );
        assert_eq!(s.theirs, moves(&[("Meeting.md", "Meeting (2).md")]));
        assert_eq!(s.ours, moves(&[]));
        // Exactly one path on both is one note with both versions.
        let same = list(&[("meeting.md", "2", 2)]);
        assert_eq!(go(&none, &ours, &same), Settled::default());
        // A note of another folder is another name.
        let other = list(&[("a/Meeting.md", "2", 2)]);
        assert_eq!(go(&none, &ours, &other), Settled::default());
    }

    #[test]
    fn a_number_is_the_first_free_one() {
        let none = Owned::new();
        let ours = |path| list(&[(path, "1", 0)]);
        let theirs = list(&[("Meeting.md", "2", 2), ("meeting (2).md", "3", 3)]);
        let s = go(&none, &ours("meeting.md"), &theirs);
        assert_eq!(s.ours, moves(&[("meeting.md", "meeting (3).md")]));
        // A name that ends in a number counts on from the name without it.
        let theirs = list(&[("Meeting.md", "2", 2), ("Meeting (2).md", "3", 3)]);
        let s = go(&none, &ours("meeting (2).md"), &theirs);
        assert_eq!(s.ours, moves(&[("meeting (2).md", "meeting (3).md")]));
        // Where there is none, the number is part of the name.
        let s = go(
            &none,
            &ours("plan (2).md"),
            &list(&[("Plan (2).md", "2", 2)]),
        );
        assert_eq!(s.ours, moves(&[("plan (2).md", "plan (2) (2).md")]));
        let s = go(&none, &ours("a"), &list(&[("A", "2", 2)]));
        assert_eq!(s.ours, moves(&[("a", "a (2)")]));
    }

    #[test]
    fn two_files_of_one_name_in_one_list_are_numbered() {
        let base = list(&[("a.md", "1", 1)]);
        let two = list(&[("A.md", "2", 2), ("a.md", "1", 1)]);
        let s = go(&base, &base, &two);
        assert_eq!(s.theirs, moves(&[("A.md", "A (2).md")]));
        assert_eq!((s.base, s.ours), (moves(&[]), moves(&[])));
        // Neither synced: the first in byte order keeps the name.
        let s = go(&Owned::new(), &two, &Owned::new());
        assert_eq!(s.ours, moves(&[("a.md", "a (2).md")]));
    }

    #[test]
    fn no_file_is_renamed_onto_another() {
        let turns = |list: &[(&str, &str)]| {
            let here: Vec<String> = list.iter().map(|(from, _)| (*from).to_owned()).collect();
            let turns = in_turn(&moves(list), here.iter());
            let mut files: BTreeSet<String> = here.iter().map(|path| fold(path)).collect();
            for (from, to, _) in &turns {
                assert!(files.remove(&fold(from)), "{turns:?}");
                assert!(files.insert(fold(to)), "{turns:?}");
            }
            let mut wanted: Vec<String> = list.iter().map(|(_, to)| fold(to)).collect();
            wanted.sort();
            assert_eq!(files.into_iter().collect::<Vec<_>>(), wanted, "{turns:?}");
            turns.len()
        };
        assert_eq!(turns(&[("a.md", "A.md")]), 1);
        // A chain waits its turn, two names trade by way of a third.
        assert_eq!(turns(&[("a.md", "b.md"), ("b.md", "c.md")]), 2);
        assert_eq!(turns(&[("a.md", "b.md"), ("b.md", "a.md")]), 3);
        assert_eq!(
            turns(&[("a.md", "b.md"), ("b.md", "c.md"), ("c.md", "a.md")]),
            4
        );
    }

    #[test]
    fn the_apps_own_files_are_not_respelled() {
        let a = list(&[(".delu/drafts/a", "1", 0)]);
        let b = list(&[(".delu/drafts/A", "1", 0)]);
        assert_eq!(go(&a, &a, &b), Settled::default());
    }

    fn many(renamed: bool) -> (Owned, Owned) {
        let files: Vec<(String, u8)> = (0..5000)
            .map(|i| (format!("dir/{i}.md"), u8::try_from(i % 250).unwrap_or(0)))
            .collect();
        let entry = |i: usize| {
            let mut id = [0; 8];
            id[..4].copy_from_slice(&u32::try_from(i).unwrap_or(0).to_be_bytes());
            id[7] = 1;
            ("1".to_owned(), BTreeSet::from([NoteId::from_bytes(id)]))
        };
        let base: Owned = files
            .iter()
            .enumerate()
            .map(|(i, (path, _))| (path.clone(), entry(i)))
            .collect();
        let there = base
            .iter()
            .map(|(path, file)| {
                let path = if renamed {
                    path.replacen("dir/", "Dir/", 1)
                } else {
                    path.clone()
                };
                (path, (format!("{}+", file.0), file.1.clone()))
            })
            .collect();
        (base, there)
    }

    #[test]
    fn a_round_with_no_new_name_folds_none() {
        let (base, edited) = many(false);
        FOLDS.set(0);
        assert_eq!(go(&base, &base, &edited), Settled::default());
        assert_eq!(FOLDS.get(), 0);
    }

    #[test]
    fn each_name_is_folded_once() {
        let (base, renamed) = many(true);
        let mut new = base.clone();
        new.insert("new.md".to_owned(), ("2".to_owned(), BTreeSet::new()));
        for (ours, theirs) in [(&new, &base), (&base, &renamed)] {
            FOLDS.set(0);
            go(&base, ours, theirs);
            // Each path and folder of each list, and the targets spelled anew.
            let most = 3 * (5000 + 1) + 5000;
            assert!(FOLDS.get() <= most, "{}", FOLDS.get());
        }
    }

    /// A list. An entry has no id only where `new` allows: a file here that is new.
    fn files(new: bool) -> impl Strategy<Value = Owned> {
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
            ("[12]", 0..5u8),
            0..6,
        )
        .prop_map(move |files| {
            // An id is in one entry of a list.
            let mut seen = BTreeSet::new();
            files
                .into_iter()
                .zip(10..)
                .map(|((path, (hash, n)), spare)| {
                    let free = (n > 0 || new) && (n == 0 || seen.insert(n));
                    (path, (hash, note(if free { n } else { spare })))
                })
                .collect()
        })
    }

    /// The last synced list is one the rules made: a name once, a folder in one spelling.
    fn as_published(list: Owned) -> Owned {
        let mut names = BTreeSet::new();
        let mut folders: BTreeMap<String, String> = BTreeMap::new();
        list.into_iter()
            .filter(|(path, _)| {
                path.match_indices('/').all(|(end, _)| {
                    let folder = &path[..end];
                    folders
                        .entry(fold(folder))
                        .or_insert_with(|| folder.to_owned())
                        == folder
                }) && names.insert(fold(path))
            })
            .collect()
    }

    fn apply(list: &Owned, gone: &[String], moves: &[(String, String)]) -> Owned {
        let mut list = list.clone();
        list.retain(|path, _| !gone.contains(path));
        respell(&mut list, moves);
        list
    }

    /// Whether `file` of one side is a synced note, unchanged, that the other side deleted.
    fn going(file: &(String, BTreeSet<NoteId>), base: &Owned, other: &Owned) -> bool {
        base.values()
            .any(|was| was.0 == file.0 && !was.1.is_disjoint(&file.1))
            && other.values().all(|there| there.1.is_disjoint(&file.1))
    }

    proptest! {
        /// Settling the result changes nothing, so two devices that settle the same lists
        /// agree and nothing bounces. No file is lost on the way, and no two notes become one
        /// but two new ones.
        #[test]
        fn settling_is_the_same_on_both_devices(
            base in files(false).prop_map(as_published),
            ours in files(true),
            theirs in files(false),
        ) {
            let s = go(&base, &ours, &theirs);
            prop_assert_eq!(&s, &go(&base, &ours, &theirs));
            let b = apply(&base, &s.base_gone, &s.base);
            let o = apply(&ours, &s.ours_gone, &s.ours);
            let t = apply(&theirs, &s.theirs_gone, &s.theirs);
            prop_assert_eq!(
                (b.len(), o.len(), t.len()),
                (
                    base.len() - s.base_gone.len(),
                    ours.len() - s.ours_gone.len(),
                    theirs.len() - s.theirs_gone.len()
                )
            );
            let again = go(&b, &o, &t);
            prop_assert_eq!(again.all().count(), 0, "{:?} then {:?}", s, again);
            let synced: BTreeSet<NoteId> =
                base.values().flat_map(|file| file.1.iter().copied()).collect();
            for (path, mine) in &o {
                let Some(there) = t.get(path) else { continue };
                if mine.1.is_disjoint(&there.1) && !mine.1.is_empty() && !there.1.is_empty() {
                    let new = mine.1.is_disjoint(&synced) && there.1.is_disjoint(&synced);
                    prop_assert!(
                        new || going(mine, &base, &theirs) || going(there, &base, &ours),
                        "{} {:?}", path, s
                    );
                }
            }
            for (list, other) in [(&o, &theirs), (&t, &ours)] {
                let names: Vec<String> = list
                    .iter()
                    .filter(|(_, file)| !going(file, &base, other))
                    .map(|(path, _)| fold(path))
                    .collect();
                let one: BTreeSet<&String> = names.iter().collect();
                prop_assert_eq!(one.len(), names.len(), "{:?} {:?}", list, s);
            }
        }
    }
}
