//! The shared folder (Android) against a model of the phone: the real `write_back`, `rescan` and
//! `plan`, a folder another app writes, the app's mirror and its Trash, and kills at any step.
//!
//! The rule under test: every word a person wrote is in the shared file, the mirror (a conflict
//! copy is a mirror file) or the Trash. The other app adds to what it holds, and may also save an
//! old buffer, move one file over another or write unrelated text; in an order where it did one of
//! those, History counts too. The folder's volume may be full: writes fail while removes work.

use std::collections::{BTreeMap, BTreeSet};

use delu_sync::shared::{
    Manifest, PULL_COUNT_LIMIT, PULL_SIZE_LIMIT, Phone, Sent, SharedFolder, Stamp, is_temp, rescan,
    write_back,
};
use proptest::prelude::*;

/// A file is the words written into it, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
struct File {
    words: Vec<u32>,
    stamp: Stamp,
}

type Files = BTreeMap<String, File>;

/// What a person or another app does.
#[derive(Debug, Clone, Copy)]
enum Act {
    /// The person types into a note, or makes it.
    Save(usize),
    /// The person deletes a note.
    Delete(usize),
    /// The person renames a note.
    Rename(usize),
    /// The other app adds to a file, or makes it.
    Theirs(usize),
    /// The other app deletes a file.
    TheyDelete(usize),
    /// The other app renames a file.
    TheyRename(usize),
    /// The other app reads a file into its buffer.
    TheyOpen(usize),
    /// The other app saves the buffer it read earlier, with a word added.
    TheySaveOld(usize),
    /// The other app renames a file over another (its stamp goes along).
    TheyMoveOver(usize),
    /// The other app puts unrelated text under a name.
    TheyRewrite(usize),
    /// The folder's volume fills up, or has room again.
    Full,
    /// The app's access to the folder is gone, or back.
    AccessLost,
    /// The person chooses the same folder again.
    ChooseAgain,
    /// The person chooses another folder; the one before stays where it is.
    ChooseOther,
    /// The mirror is no longer where the list says (an older build let the folder be renamed).
    FolderGone,
}

#[derive(Debug, Default)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent facts about the model's two sides"
)]
struct World {
    shared: Files,
    /// `None`: there is no mirror directory.
    mirror: Option<Files>,
    trash: Vec<u32>,
    /// How often the app was asked to trash.
    batches: usize,
    /// The texts kept in History before a pull replaced them.
    history: Vec<Vec<u32>>,
    /// History cannot be written.
    history_full: bool,
    /// Mirrors moved aside whole.
    aside: Vec<u32>,
    /// Words the other app destroyed itself.
    gone_by_them: BTreeSet<u32>,
    /// What the other app deleted or renamed, so that making the name again brings its text back.
    their_bin: BTreeMap<String, Vec<u32>>,
    /// What the other app read and may save again.
    their_buffer: BTreeMap<String, Vec<u32>>,
    /// The other app has written over text with something that does not hold it.
    overwrote: bool,
    /// Words the other app deleted while the app's mirror still held them: once a folder with an
    /// older text is chosen, that text takes the name and these are in History.
    deleted_under_us: BTreeSet<u32>,
    /// Nothing more can be written to the folder.
    full: bool,
    /// The folder can be neither listed nor changed.
    lost_access: bool,
    /// The folder not chosen just now: what it holds is still on the phone.
    other: Files,
    /// The record of the last sync, as on disk.
    record: String,
    words: u32,
    clock: u64,
    /// The provider renames; without it a file is written over in place.
    renames: bool,
    /// Steps left before the process is killed.
    fuel: Option<u8>,
    /// Calls the app has made on the phone, and what happens between them.
    calls: u8,
    meanwhile: Vec<(u8, Act)>,
}

const NAMES: [&str; 3] = ["a.md", "b.md", "d/c.md"];

impl World {
    fn new() -> Self {
        Self {
            mirror: Some(Files::new()),
            renames: true,
            ..Self::default()
        }
    }

    fn stamped(&mut self, words: Vec<u32>) -> File {
        self.clock += 1;
        let stamp = Stamp::new(self.clock, words.len() as u64);
        File { words, stamp }
    }

    /// One of the names in play; the first three are always [`NAMES`].
    fn pick(&self, i: usize) -> String {
        let mut others: BTreeSet<&str> = self.shared.keys().map(String::as_str).collect();
        others.extend(self.mirror.iter().flatten().map(|(k, _)| k.as_str()));
        others.retain(|n| !NAMES.contains(n) && !is_temp(n));
        let names: Vec<&str> = NAMES.into_iter().chain(others).collect();
        names[i % names.len()].to_owned()
    }

    fn present(&self) -> BTreeSet<u32> {
        // A half-arrived copy is hidden: its words are not counted as kept.
        let mirror = self.mirror.iter().flatten().filter(|(k, _)| !is_temp(k));
        // What the other app saved over is in History once it is pulled.
        let history = self
            .history
            .iter()
            .flatten()
            .filter(|w| self.overwrote || self.deleted_under_us.contains(w));
        self.shared
            .values()
            .chain(self.other.values())
            .chain(mirror.map(|(_, f)| f))
            .flat_map(|f| f.words.iter())
            .chain(&self.trash)
            .chain(&self.aside)
            .chain(history)
            .copied()
            .collect()
    }

    /// The other app wrote over `old`: what was nowhere else is gone by its hand.
    /// With no file there now, what it writes may still stand where one was deleted.
    fn they_wrote_over(&mut self, old: Option<File>) {
        self.overwrote = true;
        let Some(old) = old else { return };
        let present = self.present();
        let gone = old.words.iter().filter(|w| !present.contains(w));
        self.gone_by_them.extend(gone);
    }

    fn lost(&self) -> Vec<u32> {
        let present = self.present();
        (0..self.words)
            .filter(|w| !present.contains(w) && !self.gone_by_them.contains(w))
            .collect()
    }

    fn write(&mut self, mut words: Vec<u32>) -> File {
        words.push(self.words);
        self.words += 1;
        self.stamped(words)
    }

    fn act(&mut self, act: Act) {
        match act {
            Act::Save(i) => {
                let name = self.pick(i);
                let Some(mirror) = &self.mirror else { return };
                let words = mirror.get(&name).map_or_default(|f| f.words.clone());
                let file = self.write(words);
                self.mirror.get_or_insert_default().insert(name, file);
            }
            Act::Delete(i) => {
                let name = self.pick(i);
                if let Some(f) = self.mirror.as_mut().and_then(|m| m.remove(&name)) {
                    self.trash.extend(f.words);
                }
            }
            Act::Rename(i) => {
                let (from, to) = (self.pick(i), self.pick(i / 7));
                let Some(mirror) = &mut self.mirror else {
                    return;
                };
                if !mirror.contains_key(&to)
                    && let Some(f) = mirror.remove(&from)
                {
                    mirror.insert(to, f);
                }
            }
            Act::Theirs(i) => {
                let name = self.pick(i);
                let words = match self.shared.get(&name) {
                    Some(f) => f.words.clone(),
                    None => self.their_bin.get(&name).cloned().unwrap_or_default(),
                };
                let file = self.write(words);
                self.shared.insert(name, file);
            }
            Act::TheyDelete(i) => {
                let name = self.pick(i);
                let Some(f) = self.shared.remove(&name) else {
                    return;
                };
                let present = self.present();
                let gone = f.words.iter().filter(|w| !present.contains(w));
                self.gone_by_them.extend(gone);
                self.deleted_under_us.extend(&f.words);
                self.their_bin.insert(name, f.words);
            }
            Act::TheyRename(i) => {
                let name = self.pick(i);
                if let Some(f) = self.shared.remove(&name) {
                    self.their_bin.insert(name, f.words.clone());
                    self.clock += 1;
                    self.shared.insert(format!("m{}.md", self.clock), f);
                }
            }
            Act::TheyOpen(i) => {
                let name = self.pick(i);
                if let Some(f) = self.shared.get(&name) {
                    self.their_buffer.insert(name, f.words.clone());
                }
            }
            Act::TheySaveOld(i) => {
                let name = self.pick(i);
                if let Some(words) = self.their_buffer.get(&name).cloned() {
                    let file = self.write(words);
                    let old = self.shared.insert(name, file);
                    self.they_wrote_over(old);
                }
            }
            Act::TheyMoveOver(i) => {
                let (to, from) = (self.pick(i), self.pick(i / 7));
                if to != from
                    && let Some(f) = self.shared.remove(&from)
                {
                    let old = self.shared.insert(to, f);
                    self.they_wrote_over(old);
                }
            }
            Act::TheyRewrite(i) => {
                let name = self.pick(i);
                let file = self.write(Vec::new());
                let old = self.shared.insert(name, file);
                self.they_wrote_over(old);
            }
            Act::Full => self.full = !self.full,
            Act::AccessLost => self.lost_access = !self.lost_access,
            Act::ChooseAgain => self.choose(),
            Act::ChooseOther => {
                std::mem::swap(&mut self.shared, &mut self.other);
                self.choose();
            }
            Act::FolderGone => {
                // The record is in the mirror and goes with it.
                self.record.clear();
                for f in self.mirror.take().into_iter().flatten().map(|(_, f)| f) {
                    self.aside.extend(f.words);
                }
            }
        }
    }

    /// `android::link`: the record is forgotten before anything reads the folder.
    fn choose(&mut self) {
        self.lost_access = false;
        let local = self.scan().unwrap_or_default();
        self.record = Manifest::parse(&self.record).forgotten(&local).to_string();
    }

    /// A call from the app: what happens meanwhile happens first.
    fn call(&mut self) {
        self.calls = self.calls.wrapping_add(1);
        let due: Vec<Act> = self
            .meanwhile
            .iter()
            .filter(|(at, _)| *at == self.calls)
            .map(|(_, a)| *a)
            // A folder is chosen under the same lock as a run (`android::scan_lock`): never
            // in the middle of one.
            .filter(|a| !matches!(a, Act::ChooseAgain | Act::ChooseOther))
            .collect();
        for act in due {
            self.act(act);
        }
    }

    /// One change to the disk. False once the process is dead.
    fn step(&mut self) -> bool {
        match &mut self.fuel {
            Some(0) => false,
            Some(n) => {
                *n -= 1;
                true
            }
            None => true,
        }
    }

    fn scan(&self) -> Option<BTreeMap<String, Stamp>> {
        let mirror = self.mirror.as_ref()?;
        Some(
            mirror
                .iter()
                .filter(|(k, _)| !is_temp(k))
                .map(|(k, f)| (k.clone(), f.stamp))
                .collect(),
        )
    }

    fn start(&mut self, kill: Option<u8>, meanwhile: &[(u8, Act)]) {
        self.fuel = kill;
        self.calls = 0;
        self.meanwhile = meanwhile.to_vec();
    }

    fn end(&mut self) {
        self.fuel = None;
        self.meanwhile.clear();
    }

    /// `saf::write_back`.
    fn write_back(&mut self, kill: Option<u8>, meanwhile: &[(u8, Act)]) {
        let Some(local) = self.scan() else { return };
        let mut manifest = Manifest::parse(&self.record);
        self.start(kill, meanwhile);
        write_back(self, &local, &mut manifest);
        self.end();
    }

    /// `saf::rescan`.
    fn rescan(&mut self, kill: Option<u8>, meanwhile: &[(u8, Act)]) {
        // The listing fails, so nothing else happens.
        if self.lost_access {
            return;
        }
        let remote = self
            .shared
            .iter()
            .map(|(k, f)| (k.clone(), f.stamp))
            .collect();
        let local = self.scan().unwrap_or_default();
        let mut manifest = Manifest::parse(&self.record);
        self.start(kill, meanwhile);
        let done = rescan(self, &remote, &local, &mut manifest, "2026-12-24");
        if done.is_ok() && self.step() {
            self.mirror.get_or_insert_default();
        }
        self.end();
        // The rule, after every run nothing disturbed that left nothing to do.
        if kill.is_none()
            && meanwhile.is_empty()
            && done.is_ok_and(|r| r.failed == 0 && r.kept == 0)
        {
            self.assert_same_text();
        }
    }

    /// Every note has the same text on both sides.
    fn assert_same_text(&self) {
        let text = |files: &Files| -> BTreeMap<String, Vec<u32>> {
            files
                .iter()
                .filter(|(k, _)| !is_temp(k))
                .map(|(k, f)| (k.clone(), f.words.clone()))
                .collect()
        };
        let mirror = self.mirror.as_ref().map_or_default(text);
        assert_eq!(mirror, text(&self.shared), "app and folder differ");
    }
}

impl SharedFolder for World {
    fn send(&mut self, rel: &str, over: Option<Stamp>) -> Sent {
        self.call();
        if self.shared.get(rel).is_some_and(|f| Some(f.stamp) != over) {
            return Sent::Kept;
        }
        // The phone's storage takes two cases of a name for one file: a second one does not
        // get the name it asks for.
        let twin = |k: &String| k != rel && k.eq_ignore_ascii_case(rel);
        if self.full || self.lost_access || self.shared.keys().any(twin) {
            return Sent::Failed;
        }
        let Some(words) = self
            .mirror
            .as_ref()
            .and_then(|m| m.get(rel))
            .map(|f| f.words.clone())
        else {
            return Sent::Failed;
        };
        // The temporary document; then the old one goes and it takes the name.
        if !self.step() || !self.step() {
            return Sent::Failed;
        }
        if self.renames {
            self.shared.remove(rel);
        } else {
            let cut = self.stamped(Vec::new());
            self.shared.insert(rel.to_owned(), cut);
        }
        if !self.step() {
            return Sent::Failed;
        }
        let file = self.stamped(words);
        let stamp = file.stamp;
        self.shared.insert(rel.to_owned(), file);
        Sent::Landed(stamp)
    }

    fn remove(&mut self, rel: &str, over: Stamp) -> bool {
        self.call();
        if self.lost_access || self.shared.get(rel).is_some_and(|f| f.stamp != over) {
            return false;
        }
        if !self.step() {
            return false;
        }
        self.shared.remove(rel);
        true
    }

    fn keep(&mut self, manifest: &Manifest) -> bool {
        self.step() && {
            self.mirror.get_or_insert_default();
            self.record = manifest.to_string();
            true
        }
    }
}

impl Phone for World {
    fn stamp(&mut self, rel: &str) -> Option<Stamp> {
        self.call();
        self.mirror.as_ref()?.get(rel).map(|f| f.stamp)
    }

    fn fetch(&mut self, rel: &str, to: &str) -> Option<Stamp> {
        self.call();
        // A long name must still have room for the name it arrives under.
        assert!(to.len() <= rel.len() + ".delu-part".len(), "{to}");
        if self.lost_access {
            return None;
        }
        let words = self.shared.get(rel)?.words.clone();
        if !self.step() {
            return None;
        }
        let file = self.stamped(words);
        let stamp = file.stamp;
        self.mirror
            .get_or_insert_default()
            .insert(to.to_owned(), file);
        Some(stamp)
    }

    fn place(&mut self, from: &str, to: &str, over: Option<Stamp>) -> bool {
        self.call();
        let now = self
            .mirror
            .as_ref()
            .and_then(|m| m.get(to))
            .map(|f| f.stamp);
        if now != over || !self.step() {
            return false;
        }
        let Some(mirror) = &mut self.mirror else {
            return false;
        };
        let Some(f) = mirror.remove(from) else {
            return false;
        };
        mirror.insert(to.to_owned(), f);
        true
    }

    fn copy(&mut self, rel: &str, to: &str) -> Option<Stamp> {
        self.call();
        let words = self.mirror.as_ref()?.get(rel)?.words.clone();
        if self.mirror.as_ref()?.contains_key(to) || !self.step() {
            return None;
        }
        let file = self.stamped(words);
        let stamp = file.stamp;
        self.mirror
            .get_or_insert_default()
            .insert(to.to_owned(), file);
        Some(stamp)
    }

    fn remember(&mut self, rel: &str) -> bool {
        self.call();
        if self.history_full || !self.step() {
            return false;
        }
        let Some(f) = self.mirror.as_ref().and_then(|m| m.get(rel)) else {
            return false;
        };
        self.history.push(f.words.clone());
        true
    }

    fn same(&mut self, a: &str, b: &str) -> bool {
        self.call();
        let words = |rel| self.mirror.as_ref()?.get(rel).map(|f| &f.words);
        words(a).is_some() && words(a) == words(b)
    }

    fn discard(&mut self, rel: &str) {
        self.call();
        if self.step()
            && let Some(mirror) = &mut self.mirror
        {
            mirror.remove(rel);
        }
    }

    fn trash(&mut self, rels: &[&str]) -> Vec<bool> {
        self.call();
        self.batches += 1;
        // One file at a time, so that a kill can fall between two.
        rels.iter()
            .map(|&rel| {
                if !self.step() {
                    return false;
                }
                let Some(f) = self.mirror.as_mut().and_then(|m| m.remove(rel)) else {
                    return false;
                };
                self.trash.extend(f.words);
                true
            })
            .collect()
    }
}

// `NAMES` by number.
const A: usize = 0;
const B: usize = 1;

/// A folder with these files, picked and read once.
fn picked(names: &[usize]) -> World {
    let mut w = World::new();
    for &n in names {
        w.act(Act::Theirs(n));
    }
    w.rescan(None, &[]);
    w
}

fn words(files: &Files, name: &str) -> Vec<u32> {
    files.get(name).map_or_default(|f| f.words.clone())
}

fn in_mirror(w: &World, name: &str) -> Vec<u32> {
    words(w.mirror.as_ref().expect("a mirror"), name)
}

#[test]
fn a_missing_mirror_pulls_again_and_deletes_nothing() {
    for kill in [None, Some(0), Some(1), Some(2), Some(3)] {
        let mut w = picked(&[A, B]);
        w.act(Act::FolderGone);
        w.write_back(None, &[]);
        w.rescan(kill, &[]);
        w.rescan(None, &[]);
        assert_eq!(w.shared.len(), 2, "killed after {kill:?}");
        assert_eq!(w.mirror.as_ref().map(Files::len), Some(2), "{kill:?}");
    }
}

/// Both changed `a.md`: what each wrote, before the app has looked.
fn both_changed() -> (World, Vec<u32>, Vec<u32>) {
    let mut w = picked(&[A]);
    w.act(Act::Theirs(A));
    w.act(Act::Save(A));
    let (ours, theirs) = (in_mirror(&w, "a.md"), words(&w.shared, "a.md"));
    (w, ours, theirs)
}

/// The folder holds this text under some name.
fn shared_holds(w: &World, text: &[u32]) -> bool {
    w.shared.values().any(|f| f.words == text)
}

#[test]
fn a_conflict_sends_ours_once_theirs_is_in_the_folder() {
    let (mut w, ours, theirs) = both_changed();
    w.rescan(None, &[]);
    assert_eq!(words(&w.shared, "a.md"), ours);
    assert_eq!(in_mirror(&w, "a.md"), ours);
    assert_eq!(w.shared.len(), 2);
    assert!(shared_holds(&w, &theirs), "the copy is in the folder");
    // Both are agreed on: nothing is left to send.
    w.write_back(None, &[]);
    w.rescan(None, &[]);
    assert_eq!((w.shared.len(), words(&w.shared, "a.md")), (2, ours));

    // Killed at any step, the folder never stops holding theirs.
    for (renames, kill) in (0..12).flat_map(|k| [(true, k), (false, k)]) {
        let (mut w, _, theirs) = both_changed();
        w.renames = renames;
        w.rescan(Some(kill), &[]);
        assert!(shared_holds(&w, &theirs), "renames {renames}, {kill} steps");
        assert_eq!(w.lost(), [0u32; 0]);
    }
}

/// At a first sync nothing says ours was typed since: it may be old text, so theirs has the name
/// on both sides and ours is beside it on both.
#[test]
fn a_first_sync_conflict_sends_nothing_over_theirs() {
    let (mut w, ours, theirs) = both_changed();
    w.record.clear();
    w.rescan(None, &[]);
    w.write_back(None, &[]);
    assert_eq!(words(&w.shared, "a.md"), theirs);
    assert_eq!(in_mirror(&w, "a.md"), theirs);
    assert_eq!(w.shared.len(), 2);
    assert!(shared_holds(&w, &ours), "ours is in the folder too");
    let mirror = w.mirror.as_ref().expect("a mirror");
    assert!(mirror.values().any(|f| f.words == ours), "and still here");
}

#[test]
fn a_conflict_is_remembered_until_ours_is_sent() {
    // The folder takes nothing while the conflict is found, so ours waits.
    let conflict = || {
        let (mut w, ours, _) = both_changed();
        w.act(Act::Full);
        w.rescan(None, &[]);
        w.act(Act::Full);
        (w, ours)
    };
    // The other app writes again, with nothing typed here.
    let (mut w, ours) = conflict();
    w.act(Act::Theirs(A));
    let newer = words(&w.shared, "a.md");
    w.rescan(None, &[]);
    assert_eq!(in_mirror(&w, "a.md"), ours);
    assert_eq!(words(&w.shared, "a.md"), ours);
    assert!(shared_holds(&w, &newer));
    assert_eq!(w.lost(), [0u32; 0]);
    // It deletes the file: ours goes back, since it was never there.
    let (mut w, ours) = conflict();
    w.shared.remove("a.md");
    w.rescan(None, &[]);
    assert_eq!(words(&w.shared, "a.md"), ours);
    assert_eq!(in_mirror(&w, "a.md"), ours);
}

#[test]
fn a_copy_never_takes_a_name_that_exists() {
    let mut w = picked(&[A]);
    for round in 0..3 {
        w.act(Act::Theirs(A));
        w.act(Act::Save(A));
        w.rescan(None, &[]);
        // Each conflict of the day has a copy of its own.
        assert_eq!(w.mirror.as_ref().map(Files::len), Some(round + 2));
        w.act(Act::Save(A));
        w.write_back(None, &[]);
        assert_eq!(w.lost(), [0u32; 0]);
    }
}

#[test]
fn a_save_during_a_rescan_is_not_pulled_over() {
    // The save lands before each call the rescan makes in turn.
    for at in 1..8 {
        let mut w = picked(&[A]);
        w.act(Act::Theirs(A));
        w.rescan(None, &[(at, Act::Save(A))]);
        w.write_back(None, &[]);
        w.rescan(None, &[]);
        assert_eq!(w.lost(), [0u32; 0], "a save before call {at}");
    }
}

#[test]
fn a_file_deleted_elsewhere_goes_to_the_trash() {
    let mut w = picked(&[A, B]);
    let was = in_mirror(&w, "a.md");
    w.shared.remove("a.md");
    w.rescan(None, &[]);
    assert!(!w.mirror.as_ref().unwrap().contains_key("a.md"));
    assert_eq!(w.trash, was);
}

#[test]
fn files_deleted_elsewhere_go_to_the_trash_in_one_go() {
    // Stopped after none, one or both of them: the next rescan takes the rest.
    for kill in [None, Some(0), Some(1), Some(2)] {
        let mut w = picked(&[A, B]);
        let was = [in_mirror(&w, "a.md"), in_mirror(&w, "b.md")].concat();
        w.shared.remove("a.md");
        w.shared.remove("b.md");
        // The other app keeps one file: a folder listing nothing deletes nothing.
        w.act(Act::Theirs(2));
        w.batches = 0;
        w.rescan(kill, &[]);
        assert_eq!(w.batches, 1, "killed after {kill:?}");
        assert_eq!(w.lost(), [0u32; 0], "killed after {kill:?}");
        w.rescan(None, &[]);
        assert_eq!(w.trash, was, "killed after {kill:?}");
        assert_eq!(names(&w.shared), ["d/c.md"]);
    }
}

#[test]
fn a_note_cut_off_between_delete_and_rename_is_put_back() {
    let mut w = picked(&[A]);
    w.act(Act::Save(A));
    // The record is marked, the temporary document made, the old one removed, and the
    // process dies.
    w.write_back(Some(3), &[]);
    assert!(w.shared.is_empty());
    w.rescan(None, &[]);
    assert_eq!(words(&w.shared, "a.md"), in_mirror(&w, "a.md"));
}

#[test]
fn a_kill_after_the_folder_changed_leaves_nothing_agreed_on() {
    for kill in 1..8 {
        for by_rescan in [false, true] {
            let mut w = picked(&[A]);
            rename(&mut w, "a.md", "b.md");
            if by_rescan {
                w.rescan(Some(kill), &[]);
            } else {
                w.write_back(Some(kill), &[]);
            }
            // The person renames back (a file with the stamp the record held), the other app
            // drops what was sent and writes the old name anew.
            rename(&mut w, "b.md", "a.md");
            w.shared.remove("b.md");
            w.shared.remove("a.md");
            w.act(Act::Theirs(A));
            w.rescan(None, &[]);
            assert_eq!(
                w.lost(),
                [0u32; 0],
                "killed after {kill}, rescan {by_rescan}"
            );
        }
    }
}

#[test]
fn what_the_person_deletes_is_still_deleted() {
    let mut w = picked(&[A, B]);
    w.act(Act::Delete(A));
    w.write_back(None, &[]);
    assert_eq!(w.shared.keys().collect::<Vec<_>>(), ["b.md"]);
    // And the last one, at the next rescan.
    let mut w = picked(&[A]);
    w.act(Act::Delete(A));
    w.rescan(None, &[]);
    assert!(w.shared.is_empty());
}

fn rename(w: &mut World, from: &str, to: &str) {
    let mirror = w.mirror.as_mut().expect("a mirror");
    let f = mirror.remove(from).expect("the note");
    mirror.insert(to.to_owned(), f);
}

fn names(files: &Files) -> Vec<&str> {
    files.keys().map(String::as_str).collect()
}

#[test]
fn a_rename_keeps_the_old_name_until_the_new_one_is_written() {
    for by_rescan in [false, true] {
        let mut w = picked(&[A]);
        rename(&mut w, "a.md", "b.md");
        w.full = true;
        if by_rescan {
            w.rescan(None, &[]);
        } else {
            w.write_back(None, &[]);
        }
        assert_eq!(names(&w.shared), ["a.md"], "rescan {by_rescan}");
        w.full = false;
        w.rescan(None, &[]);
        assert_eq!(names(&w.shared), ["b.md"]);
    }
}

#[test]
fn a_rename_onto_a_name_the_other_app_made_leaves_ours_beside_it() {
    let mut w = picked(&[A]);
    let ours = in_mirror(&w, "a.md");
    rename(&mut w, "a.md", "b.md");
    w.act(Act::Theirs(B));
    let theirs = words(&w.shared, "b.md");
    // Ours cannot get out: the old name stays.
    w.full = true;
    w.rescan(None, &[]);
    assert_eq!(words(&w.shared, "a.md"), ours);
    w.full = false;
    // Once the folder has ours under the copy's name, the old name goes.
    w.rescan(None, &[]);
    assert_eq!(words(&w.shared, "b.md"), theirs);
    assert!(!w.shared.contains_key("a.md"));
    assert!(shared_holds(&w, &ours));
    w.assert_same_text();
}

#[test]
fn a_change_of_case_is_carried_out_in_one_go() {
    for by_rescan in [false, true] {
        let mut w = picked(&[A]);
        rename(&mut w, "a.md", "A.md");
        if by_rescan {
            w.rescan(None, &[]);
        } else {
            w.write_back(None, &[]);
        }
        assert_eq!(names(&w.shared), ["A.md"], "rescan {by_rescan}");
    }
}

#[test]
fn a_mirror_made_again_removes_nothing() {
    // An older build let a folder be renamed, then made the listed one anew and was stopped
    // while removing from the shared folder, its own record still listing every file.
    let mut w = picked(&[A, B]);
    let there = w.shared.clone();
    w.act(Act::FolderGone);
    w.mirror = Some(Files::new());
    w.write_back(None, &[]);
    w.rescan(None, &[]);
    assert_eq!(w.shared, there, "emptied");
    assert_eq!(
        names(w.mirror.as_ref().expect("a mirror")),
        ["a.md", "b.md"]
    );

    // The same folder holding what that build pulled since: a copy for what differs.
    let mut w = picked(&[A, B]);
    let there = w.shared.clone();
    w.act(Act::FolderGone);
    let same = w.stamped(words(&there, "a.md"));
    let other = w.stamped(vec![900]);
    w.mirror = Some(Files::from([
        ("a.md".to_owned(), same),
        ("b.md".to_owned(), other),
    ]));
    for _ in 0..2 {
        w.write_back(None, &[]);
        w.rescan(None, &[]);
    }
    assert_eq!(words(&w.shared, "a.md"), words(&there, "a.md"));
    assert_eq!(words(&w.shared, "b.md"), words(&there, "b.md"));
    assert_eq!(in_mirror(&w, "b.md"), words(&there, "b.md"));
    assert!(shared_holds(&w, &[900]), "what differed is in the folder");
    let mirror = w.mirror.as_ref().expect("a mirror");
    assert!(mirror.values().any(|f| f.words == [900]), "and here");
    assert_eq!(mirror.len(), 3, "{:?}", names(mirror));
    assert_eq!(w.trash, [] as [u32; 0]);
}

#[test]
fn a_stale_save_by_another_app_leaves_ours_in_history() {
    for history_full in [false, true] {
        let mut w = picked(&[A]);
        let stale = words(&w.shared, "a.md");
        w.act(Act::Save(A));
        let ours = in_mirror(&w, "a.md");
        w.write_back(None, &[]);
        // The other app saves what it had read before over what was sent.
        let file = w.stamped(stale.clone());
        w.shared.insert("a.md".to_owned(), file);
        w.history_full = history_full;
        w.rescan(None, &[]);
        if history_full {
            // What cannot be kept is not replaced.
            assert_eq!(in_mirror(&w, "a.md"), ours);
            assert_eq!(w.mirror.as_ref().map(Files::len), Some(1));
        } else {
            assert_eq!(in_mirror(&w, "a.md"), stale);
            assert_eq!(w.history, [ours]);
        }
    }
}

#[test]
fn a_file_too_large_to_copy_in_is_left_alone() {
    let mut w = picked(&[A]);
    // One new in the folder, and one already here that grows past the limit there.
    w.act(Act::Theirs(B));
    w.act(Act::Theirs(A));
    for f in w.shared.values_mut() {
        f.stamp.size = PULL_SIZE_LIMIT + 1;
    }
    let was = in_mirror(&w, "a.md");
    w.rescan(None, &[]);
    w.write_back(None, &[]);
    assert_eq!(w.shared.len(), 2);
    assert_eq!(w.mirror.as_ref().map(Files::len), Some(1));
    assert_eq!(in_mirror(&w, "a.md"), was);
    // With something typed here both sides changed: nothing is fetched and each stays.
    w.act(Act::Save(A));
    let (ours, theirs) = (in_mirror(&w, "a.md"), words(&w.shared, "a.md"));
    w.rescan(None, &[]);
    w.write_back(None, &[]);
    assert_eq!(in_mirror(&w, "a.md"), ours);
    assert_eq!(words(&w.shared, "a.md"), theirs);
    assert_eq!(w.mirror.as_ref().map(Files::len), Some(1));
    assert_eq!(w.trash, [] as [u32; 0]);
}

#[test]
fn files_past_the_count_are_left_in_the_folder() {
    let mut w = World::new();
    for n in 0..=PULL_COUNT_LIMIT {
        let file = w.write(Vec::new());
        w.shared.insert(format!("{n:05}.md"), file);
    }
    for _ in 0..2 {
        w.rescan(None, &[]);
        w.write_back(None, &[]);
        assert_eq!(w.shared.len(), PULL_COUNT_LIMIT + 1);
        assert_eq!(w.mirror.as_ref().map(Files::len), Some(PULL_COUNT_LIMIT));
        assert_eq!(w.trash, [] as [u32; 0]);
    }
    // A delete here still goes through, and makes room for the one that waited.
    let gone = w.mirror.as_mut().and_then(|m| m.remove("00000.md"));
    w.trash.extend(gone.into_iter().flat_map(|f| f.words));
    w.write_back(None, &[]);
    w.rescan(None, &[]);
    assert_eq!(w.shared.len(), PULL_COUNT_LIMIT);
    assert_eq!(w.mirror.as_ref().map(Files::len), Some(PULL_COUNT_LIMIT));
}

/// Words typed while the folder could not be reached.
fn typed_without_access(names: &[usize]) -> World {
    let mut w = picked(&[A]);
    w.act(Act::AccessLost);
    for &n in names {
        w.act(Act::Save(n));
    }
    w.write_back(None, &[]);
    w.rescan(None, &[]);
    assert_eq!(w.shared.len(), 1, "nothing reached the folder");
    w
}

fn settle(w: &mut World) {
    for _ in 0..2 {
        w.rescan(None, &[]);
        w.write_back(None, &[]);
    }
    assert_eq!(w.lost(), [0u32; 0]);
    assert_eq!(w.trash, [] as [u32; 0]);
}

#[test]
fn chosen_again_the_newer_text_here_goes_out_without_a_copy() {
    let mut w = typed_without_access(&[A]);
    let ours = in_mirror(&w, "a.md");
    w.act(Act::ChooseAgain);
    settle(&mut w);
    assert_eq!(words(&w.shared, "a.md"), ours);
    assert_eq!(names(&w.shared), ["a.md"]);
}

#[test]
fn chosen_again_a_file_changed_on_both_sides_is_kept_twice() {
    let mut w = typed_without_access(&[A]);
    w.act(Act::Theirs(A));
    let (ours, theirs) = (in_mirror(&w, "a.md"), words(&w.shared, "a.md"));
    w.act(Act::ChooseAgain);
    settle(&mut w);
    assert_eq!(words(&w.shared, "a.md"), ours);
    assert_eq!(w.shared.len(), 2);
    assert!(shared_holds(&w, &theirs));
}

#[test]
fn chosen_again_a_new_file_with_other_text_there_takes_the_name() {
    let mut w = typed_without_access(&[B]);
    w.act(Act::Theirs(B));
    let (ours, theirs) = (in_mirror(&w, "b.md"), words(&w.shared, "b.md"));
    w.act(Act::ChooseAgain);
    settle(&mut w);
    // Never agreed on: the folder's text keeps the name, ours is the copy, in the folder too.
    assert_eq!(words(&w.shared, "b.md"), theirs);
    assert_eq!(w.shared.len(), 3);
    assert!(shared_holds(&w, &ours));
    w.assert_same_text();
}

#[test]
fn chosen_again_a_file_changed_only_in_the_folder_comes_in() {
    let mut w = picked(&[A, B]);
    let old = in_mirror(&w, "b.md");
    w.act(Act::AccessLost);
    w.act(Act::Save(A));
    w.write_back(None, &[]);
    w.act(Act::Theirs(B));
    let (ours, theirs) = (in_mirror(&w, "a.md"), words(&w.shared, "b.md"));
    w.act(Act::ChooseAgain);
    // Chosen twice before anything is read: still nothing typed here.
    w.act(Act::ChooseAgain);
    settle(&mut w);
    assert_eq!(words(&w.shared, "a.md"), ours);
    assert_eq!(in_mirror(&w, "b.md"), theirs);
    assert_eq!(w.history, [old]);
    assert_eq!(names(&w.shared), ["a.md", "b.md"]);
}

#[test]
fn chosen_again_a_file_the_folder_lacks_is_sent() {
    let mut w = picked(&[A, B]);
    let b = in_mirror(&w, "b.md");
    w.shared.remove("b.md");
    w.act(Act::ChooseAgain);
    settle(&mut w);
    assert_eq!(words(&w.shared, "b.md"), b);
}

#[test]
fn a_note_deleted_between_choosing_and_reading_is_not_removed_from_the_folder() {
    let mut w = picked(&[A, B]);
    w.act(Act::ChooseAgain);
    w.act(Act::Delete(B));
    w.write_back(None, &[]);
    assert_eq!(names(&w.shared), ["a.md", "b.md"]);
    w.rescan(None, &[]);
    assert_eq!(in_mirror(&w, "b.md"), words(&w.shared, "b.md"));
}

#[test]
fn a_library_an_older_build_left_differing_is_put_right() {
    for chosen_again in [false, true] {
        // What that build left: ours under the name, marked unsent; theirs under it in the
        // folder, and as a copy on both sides.
        let mut w = picked(&[A]);
        let ours = in_mirror(&w, "a.md");
        w.act(Act::Theirs(A));
        let theirs = words(&w.shared, "a.md");
        let copy = w.stamped(theirs.clone());
        w.shared.insert("a (copy).md".to_owned(), copy);
        let mine = w.mirror.as_ref().expect("a mirror")["a.md"].stamp;
        let mut record = Manifest::default();
        record.set_unsent("a.md", w.shared["a.md"].stamp, mine);
        w.record = record.to_string();
        w.rescan(None, &[]);
        if chosen_again {
            w.act(Act::ChooseAgain);
        }
        settle(&mut w);
        w.assert_same_text();
        assert_eq!(words(&w.shared, "a.md"), theirs);
        assert!(shared_holds(&w, &ours));
    }
}

#[test]
fn ours_that_did_not_get_out_after_a_conflict_goes_at_the_next_run() {
    let mut w = typed_without_access(&[A]);
    w.act(Act::Theirs(A));
    w.act(Act::ChooseAgain);
    let ours = in_mirror(&w, "a.md");
    w.full = true;
    w.rescan(None, &[]);
    w.full = false;
    settle(&mut w);
    assert_eq!(words(&w.shared, "a.md"), ours);
    w.assert_same_text();
}

#[test]
fn another_folder_chosen_takes_everything_and_trashes_nothing() {
    let mut w = picked(&[A, B]);
    let (a, b) = (in_mirror(&w, "a.md"), in_mirror(&w, "b.md"));
    // A folder that holds one file of its own.
    let theirs = w.write(Vec::new());
    w.other.insert("d/c.md".to_owned(), theirs);
    w.act(Act::ChooseOther);
    settle(&mut w);
    assert_eq!(names(&w.shared), ["a.md", "b.md", "d/c.md"]);
    assert_eq!((words(&w.shared, "a.md"), words(&w.shared, "b.md")), (a, b));
}

#[derive(Debug, Clone)]
enum Op {
    Act(Act),
    WriteBack(Option<u8>, Vec<(u8, Act)>),
    Rescan(Option<u8>, Vec<(u8, Act)>),
}

fn act() -> impl Strategy<Value = Act> {
    let i = 0usize..64;
    prop_oneof![
        4 => i.clone().prop_map(Act::Save),
        1 => i.clone().prop_map(Act::Delete),
        1 => i.clone().prop_map(Act::Rename),
        4 => i.clone().prop_map(Act::Theirs),
        1 => i.clone().prop_map(Act::TheyDelete),
        1 => i.clone().prop_map(Act::TheyRename),
        1 => i.clone().prop_map(Act::TheyOpen),
        2 => i.clone().prop_map(Act::TheySaveOld),
        1 => i.clone().prop_map(Act::TheyMoveOver),
        1 => i.prop_map(Act::TheyRewrite),
        1 => Just(Act::Full),
        1 => Just(Act::FolderGone),
        1 => Just(Act::AccessLost),
        1 => Just(Act::ChooseAgain),
        1 => Just(Act::ChooseOther),
    ]
}

fn op() -> impl Strategy<Value = Op> {
    let kill = || proptest::option::weighted(0.25, 0u8..8);
    let meanwhile = || {
        prop_oneof![
            3 => Just(Vec::new()),
            1 => proptest::collection::vec((1u8..10, act()), 1..3),
        ]
    };
    prop_oneof![
        6 => act().prop_map(Op::Act),
        2 => (kill(), meanwhile()).prop_map(|(k, m)| Op::WriteBack(k, m)),
        2 => (kill(), meanwhile()).prop_map(|(k, m)| Op::Rescan(k, m)),
    ]
}

/// 2,000 orders in the suite; `PROPTEST_CASES` asks for more.
fn config() -> ProptestConfig {
    let mut config = ProptestConfig::default();
    if std::env::var_os("PROPTEST_CASES").is_none() {
        config.cases = 2000;
    }
    config
}

proptest! {
    #![proptest_config(config())]

    /// Any order of saves, outside edits, renames, deletes, rescans and kills loses no words.
    #[test]
    fn no_word_is_lost(renames: bool, ops in proptest::collection::vec(op(), 1..40)) {
        let mut w = World::new();
        w.renames = renames;
        for (n, op) in ops.iter().enumerate() {
            match op {
                Op::Act(a) => w.act(*a),
                Op::WriteBack(kill, meanwhile) => w.write_back(*kill, meanwhile),
                Op::Rescan(kill, meanwhile) => w.rescan(*kill, meanwhile),
            }
            prop_assert_eq!(w.lost(), Vec::<u32>::new(), "after step {} {:?}", n, op);
        }
        (w.full, w.lost_access, w.history_full) = (false, false, false);
        for _ in 0..3 {
            w.rescan(None, &[]);
            w.write_back(None, &[]);
        }
        prop_assert_eq!(w.lost(), Vec::<u32>::new(), "once settled");
    }
}
