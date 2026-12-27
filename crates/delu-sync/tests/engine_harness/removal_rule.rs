//! A removal starts a new history (§7.2), tried in random order: three to six
//! devices, one or two of them removed and one added again, deletions, cuts,
//! moves and clashes, histories summarised and trimmed, and a server with its
//! own feed for every device, which withholds, reorders, repeats, and shows
//! devices that have not heard what a removed one did afterwards. A device
//! about to be removed also lies: a summary naming a change it does not hold,
//! a change nobody can read, or a file it never sends. And the server is
//! restored to before a removal, which takes Merge and sync.
//!
//! What has to hold, however it goes:
//!
//! - I1: every line a device that stays held, that no such device cut, is on
//!   all of them at the end. A removed device's words that the remover never
//!   saw are not owed.
//! - I2: a round takes a line off a device only if a device that stays cut it,
//!   or a removed one did and this device has not heard.
//! - I3: what a removed device writes afterwards reaches a device only if one
//!   took it before it heard.
//! - I4: the devices that stay end with the same files.
//!
//! A restored server lets the removed device in again, and what it writes there
//! is carried over (limit 7), so I3 does not hold for that.
//!
//! The server also loses the content of a stored file now and then. No word
//! leaves a device that holds it for that; a word only a device since gone had,
//! in content lost, is not owed.
//!
//! What was deleted or cut may come back: a device whose copy the new history
//! had not seen keeps both. `RULE_FIRST` and `RULE_CASES` run other seeds.

use std::collections::{BTreeMap, BTreeSet};

use delu_sync::manifest::{DeltaManifest, ManifestEntry, SnapshotManifest};
use delu_sync_server::Store;

use super::super::removal_views::Views;
use super::*;

const KEEP: usize = 4;
const ITEMS: usize = 6;
const LANES: usize = 3;
const MOST_HERE: usize = 6;
const CLASH: &str = "delu-clash";

/// How often the cases reached what they are for.
#[derive(Debug, Default)]
struct Reached {
    removals: usize,
    added_again: usize,
    /// Devices that took a removed device's change before they heard.
    met_late: usize,
    /// Deletions, cuts and moves a removed device made after its removal.
    late_deletions: usize,
    /// Honest devices' words a removed device cut after its removal.
    words_cut: usize,
    summaries: usize,
    trims: usize,
    clashes: usize,
    merges: usize,
    replays: usize,
    /// Lies of a device about to be removed, by kind.
    named_only: usize,
    unreadable: usize,
    never_sent: usize,
    restores: usize,
    /// Stored files whose content the server lost.
    lost: usize,
    /// Runs whose end was checked for no second copy and nothing back.
    exact: usize,
}

#[allow(
    clippy::struct_excessive_bools,
    reason = "each switches one thing a scene leaves out"
)]
struct Case {
    w: World,
    state: u64,
    /// Removed, or a device the server never enrolled.
    out: Vec<bool>,
    /// Added to a copy of the server alone.
    ghost: Vec<bool>,
    /// Removed devices and the server as it was before, each to write on.
    forks: Vec<(usize, MemoryStore)>,
    /// Everything shown from a copy, which any later copy holds too: a device
    /// that read it would otherwise be on a server that went back.
    shown: Vec<(BlobId, u8, Vec<u8>)>,
    deleted: BTreeSet<String>,
    moved: BTreeSet<String>,
    cut: BTreeSet<usize>,
    /// What each device wrote and has not sent.
    unsent: BTreeMap<usize, BTreeSet<String>>,
    /// What must be on every device at the end.
    words: BTreeSet<String>,
    /// Written after a removal, and whether a device that had not heard took
    /// it.
    late: BTreeMap<String, bool>,
    tokens: usize,
    /// Whether a removed device also cuts words honest devices wrote. The
    /// named scenes leave it out, to run as they were found.
    cuts_words: bool,
    /// Whether a device about to be removed lies, and the server is restored.
    /// The named scenes leave this out too.
    lies: bool,
    /// Whether the server loses stored files. The named scenes leave this out
    /// too.
    loses: bool,
    /// Whether the server shows devices copies of itself that removed devices
    /// wrote on.
    misleads: bool,
    /// The words and paths of content the server lost.
    lost_words: BTreeSet<String>,
    lost_paths: BTreeSet<String>,
    /// Whether the lying device leaves unnamed what it could not read, which
    /// deletes like any edit of its own until it is removed (§7.2 "Limits").
    sly: bool,
    /// Words that left every note that way, each with a device whose version
    /// history still has it.
    in_history: BTreeSet<(usize, String)>,
    /// Devices a removal shut out.
    dropped: BTreeSet<usize>,
    /// The place among the devices of the one a restore let in.
    let_in_at: Option<usize>,
    /// Words and items that device's restored changes take off the others. Not
    /// owed, though a device that loses one has to have it in its own History.
    given_up: BTreeSet<String>,
    /// What the last summary claiming more than it held left out: who sent it,
    /// the path and the word.
    lied_over: Vec<(usize, String, String)>,
    /// Devices that removed one.
    removers: BTreeSet<usize>,
    /// Whether the run still has to end with no second copy and nothing an
    /// honest device took out back. Four things end that:
    /// - a device was misled (by a removed device's copy of the server, a
    ///   restored one, or a summary claiming a change it does not hold): it
    ///   keeps what it cannot tell apart;
    /// - a remover was later removed: what it made is then not taken on its
    ///   word;
    /// - a stored file was lost: deletions of it wait and a text can be kept
    ///   twice (§7.2 "What cannot be read");
    /// - a device was told something came back: the new history had not seen
    ///   its copy, so it keeps both and says so.
    exact: bool,
    /// Devices that said something came back.
    said: BTreeSet<usize>,
    /// The server as it was before the last removal, while every device that
    /// stays is one it knows.
    before_removal: Option<(usize, MemoryStore)>,
    /// The first device added after the server was last restored: one added
    /// by a device that had not merged yet is left out by those that do.
    restored_at: usize,
    /// The removed device a restored server let in again.
    let_in: Option<String>,
    /// Items and notes a device that had not heard of a removal had taken from
    /// it by what a dishonest server showed: a later restore and merge sends
    /// that on as its own (§7.2 "Limits" 7).
    taken_items: BTreeSet<usize>,
    taken_notes: BTreeSet<String>,
    log: Vec<String>,
}

/// The versions a saved state says it was told the server does not hold.
fn could_not_read(saved: &serde_json::Value) -> delu_sync::manifest::LeftOut {
    saved["missing"]
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(path, hash)| {
            let hash = hash.as_str()?.to_owned();
            Some((path.clone(), BTreeSet::from([hash])))
        })
        .collect()
}

/// Whether the note at `path` is there, or was put back beside where it was.
fn kept(files: &BTreeMap<String, String>, path: &str) -> bool {
    let copy = format!("{} (conflict ", path.trim_end_matches(".md"));
    files.keys().any(|p| p == path || p.starts_with(&copy))
}

fn keep(n: usize) -> String {
    format!("keep{n}.md")
}

impl Case {
    fn new(seed: u64) -> Self {
        let state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
        let count = 3 + usize::try_from((state >> 40) % 4).unwrap_or(0);
        // As `World::new`, with the feeds in place before the first read.
        let h = Harness::new();
        let first = Kept::new();
        let mut rng = LcgRandom::new(1001);
        let created = create_sync(&mut h.client(&first.secrets, &mut rng, "Laptop"));
        let vault_id = created.session.vault_id;
        h.server.lock().unwrap().views = Some(Views::new(vault_id, seed));
        let mut w = World {
            h,
            vault_id,
            devices: vec![first],
            recovery: created.recovery_key,
            seeds: 0,
        };
        for n in 0..KEEP {
            w.write(0, &keep(n), &format!("keepbody{n}q\n"));
        }
        let mut list = String::from("# List\n");
        for i in 0..ITEMS {
            list = format!("{list}\nitem{i}x\n\nbetween{i}x\n");
        }
        w.write(0, "list.md", &list);
        let lanes = (0..LANES).fold(String::new(), |all, k| format!("{all}lane{k}\n\n"));
        w.write(0, "clash.md", &lanes);
        w.round(0).expect("seeded");
        for _ in 1..count {
            let d = w.add(0);
            w.round(d).expect("joined");
        }
        for d in 0..count {
            w.round(d).expect("shared");
        }
        Self {
            w,
            state,
            out: vec![false; count],
            ghost: vec![false; count],
            forks: Vec::new(),
            shown: Vec::new(),
            deleted: BTreeSet::new(),
            moved: BTreeSet::new(),
            cut: BTreeSet::new(),
            unsent: BTreeMap::new(),
            words: BTreeSet::new(),
            late: BTreeMap::new(),
            tokens: 0,
            cuts_words: true,
            lies: true,
            loses: true,
            misleads: true,
            lost_words: BTreeSet::new(),
            lost_paths: BTreeSet::new(),
            sly: false,
            in_history: BTreeSet::new(),
            lied_over: Vec::new(),
            dropped: BTreeSet::new(),
            let_in_at: None,
            given_up: BTreeSet::new(),
            removers: BTreeSet::new(),
            exact: true,
            said: BTreeSet::new(),
            before_removal: None,
            restored_at: usize::MAX,
            let_in: None,
            taken_items: BTreeSet::new(),
            taken_notes: BTreeSet::new(),
            log: vec![format!("seed {seed}: {count} devices")],
        }
    }

    fn pick(&mut self, below: usize) -> usize {
        self.state ^= self.state << 13;
        self.state ^= self.state >> 7;
        self.state ^= self.state << 17;
        usize::try_from(self.state % below.max(1) as u64).unwrap_or(0)
    }

    fn here(&self) -> Vec<usize> {
        (0..self.out.len()).filter(|d| !self.out[*d]).collect()
    }

    fn some_here(&mut self) -> usize {
        let here = self.here();
        here[self.pick(here.len())]
    }

    fn token(&mut self, mark: char) -> String {
        self.tokens += 1;
        format!("{mark}{}q", self.tokens)
    }

    fn views<T>(&self, f: impl FnOnce(&mut Views) -> T) -> T {
        f(self
            .w
            .h
            .server
            .lock()
            .unwrap()
            .views
            .as_mut()
            .expect("views"))
    }

    fn files(&self, d: usize) -> BTreeMap<String, String> {
        files_in(&self.w.devices[d].vault)
            .iter()
            .map(|path| (path.clone(), self.w.read(d, path)))
            .collect()
    }

    fn has(&self, d: usize, path: &str) -> bool {
        files_in(&self.w.devices[d].vault).iter().any(|p| p == path)
    }

    fn fail(&self, why: &str) -> ! {
        panic!("{why}\n{}", self.log.join("\n"));
    }

    /// A round on the real server. Nothing may leave the device that no
    /// honest device took out, whatever it hears.
    fn round(&mut self, d: usize, reached: &mut Reached) -> bool {
        let before = self.files(d);
        let stored = self.stored(d);
        let mut said = false;
        let mut once = |w: &mut World| {
            w.with(d, |e| futures::executor::block_on(e.sync_round()))
                .map(|report| said |= report.came_back)
        };
        let mut result = once(&mut self.w);
        if matches!(result, Err(EngineError::Rollback)) {
            reached.merges += 1;
            result = self.w.merge(d).and_then(|()| once(&mut self.w));
        }
        if said {
            self.said.insert(d);
            self.exact = false;
        }
        self.log.push(format!(
            "round {d}: {}",
            result
                .as_ref()
                .map_or_else(|e| format!("{e:?}"), |()| "ok".into())
        ));
        // After a restore, a device added since may be signed out by those that
        // had not merged, and one that never saw it may meet a key it signed.
        // Both are told to be added again.
        let add_again = match &result {
            Err(EngineError::Client(ClientError::Crypto(delu_crypt::Error::NotWrapped))) => {
                d >= self.restored_at
            }
            Err(EngineError::Client(ClientError::Rejected { code, .. })) if code == "revoked" => {
                d >= self.restored_at
            }
            Err(EngineError::Client(ClientError::UnfamiliarSigner)) => {
                self.restored_at != usize::MAX
            }
            _ => false,
        };
        if add_again {
            self.out[d] = true;
            self.unsent.remove(&d);
            self.log.push(format!("{d} has to be added again"));
            self.stop_owing_what_only_it_holds(d);
        }
        if self.stored(d) < stored {
            reached.trims += 1;
        }
        self.nothing_left(d, &before);
        let ok = result.is_ok();
        if ok && let Some(sent) = self.unsent.remove(&d) {
            self.words.extend(sent);
        }
        ok
    }

    /// `d` is out until it is added again, its notes with it: a word or a
    /// renamed note that it alone holds is not owed by the others meanwhile.
    fn stop_owing_what_only_it_holds(&mut self, d: usize) {
        self.stop_owing_what_is_lost_with(d);
        let its = self.files(d);
        let mut theirs: BTreeMap<String, String> = BTreeMap::new();
        for other in self.here() {
            for (path, text) in self.files(other) {
                theirs.entry(path).or_default().push_str(&text);
            }
        }
        let holds = |files: &BTreeMap<String, String>, word: &str| {
            files.values().any(|text| text.contains(word))
        };
        self.words
            .retain(|word| holds(&theirs, word) || !holds(&its, word));
        self.moved
            .retain(|path| kept(&theirs, path) || !kept(&its, path));
    }

    fn stored(&self, d: usize) -> usize {
        let key = format!("state/{}", self.w.vault_id);
        futures::executor::block_on(self.w.devices[d].state.get(&key))
            .expect("state reads")
            .and_then(|saved| serde_json::from_slice::<serde_json::Value>(&saved).ok())
            .and_then(|state| state["manifest_ids"].as_array().map(Vec::len))
            .unwrap_or(0)
    }

    /// The server loses the content of one file a device holds as it was last
    /// synced.
    fn lose(&mut self, reached: &mut Reached) {
        let d = self.some_here();
        let saved = self.w.saved_state(d);
        let files = self.files(d);
        let held: Vec<(&String, BlobId)> = files
            .iter()
            .filter_map(|(path, text)| {
                let entry = &saved["snapshot"][path];
                let hash = delu_crypt::content_hash(text.as_bytes()).to_string();
                let blob = entry["b"][0].as_str()?.parse().ok()?;
                (entry["h"] == hash.as_str()).then_some((path, blob))
            })
            .collect();
        if held.is_empty() {
            return;
        }
        let (path, blob) = held[self.pick(held.len())];
        self.w.h.server.lock().unwrap().served.push((blob, None));
        let words = files[path].split_whitespace();
        self.lost_words
            .extend(words.filter(|w| w.ends_with('q')).map(str::to_owned));
        self.lost_paths.insert(path.clone());
        self.log
            .push(format!("the server loses {path} as {d} has it"));
        reached.lost += 1;
        self.exact = false;
    }

    /// `d` is gone: what it alone held of content the server lost is with no
    /// device that stays, and neither is what it typed into such a file while
    /// waiting to read it (§7.2 "What cannot be read").
    fn stop_owing_what_is_lost_with(&mut self, d: usize) {
        let its = self.files(d);
        let theirs: Vec<_> = self.here().into_iter().map(|i| self.files(i)).collect();
        let waiting = could_not_read(&self.w.saved_state(d));
        let holds = |files: &BTreeMap<String, String>, word: &str| {
            files.values().any(|text| text.contains(word))
        };
        self.words.retain(|word| {
            let never_left = its.iter().any(|(path, text)| {
                waiting.contains_key(path)
                    && self.lost_paths.contains(path)
                    && text.contains(word.as_str())
            });
            theirs.iter().any(|files| holds(files, word))
                || !(never_left || (self.lost_words.contains(word) && holds(&its, word)))
        });
        self.stop_owing_lost_notes(&its);
    }

    /// Of what `its` held in content the server lost, the notes and list items
    /// that no device that stays holds are not owed.
    fn stop_owing_lost_notes(&mut self, its: &BTreeMap<String, String>) {
        let theirs: Vec<_> = self.here().into_iter().map(|i| self.files(i)).collect();
        let only_its = |path: &str| {
            self.lost_paths.contains(path)
                && kept(its, path)
                && !theirs.iter().any(|files| kept(files, path))
        };
        self.moved.retain(|path| !only_its(path));
        self.deleted
            .extend((0..KEEP).map(keep).filter(|path| only_its(path)));
        if let Some(list) = its.get("list.md")
            && self.lost_paths.contains("list.md")
        {
            let held = |item: &str| {
                theirs
                    .iter()
                    .any(|files| files.values().any(|text| text.contains(item)))
            };
            self.cut.extend((0..ITEMS).filter(|i| {
                let item = format!("item{i}x");
                list.contains(&item) && !held(&item)
            }));
        }
    }

    /// Takes what left a device off what is owed.
    fn concede(&mut self, before: &BTreeMap<String, String>, after: &BTreeMap<String, String>) {
        let all: String = after.values().cloned().collect();
        for (path, text) in before {
            if !after.contains_key(path) {
                self.deleted.insert(path.clone());
                self.moved.remove(path);
            }
            for word in text.split_whitespace().filter(|w| w.ends_with('q')) {
                if !all.contains(word) {
                    self.words.remove(word);
                    for unsent in self.unsent.values_mut() {
                        unsent.remove(word);
                    }
                }
            }
            for i in 0..ITEMS {
                let item = format!("item{i}x");
                if text.contains(&item) && !all.contains(&item) {
                    self.cut.insert(i);
                }
            }
        }
    }

    fn nothing_left(&mut self, d: usize, before: &BTreeMap<String, String>) {
        self.kept_in_own_history(d, before);
        let after = self.files(d);
        // On a restored server, a device that has not heard takes what the
        // removed one did, before its removal or after (I2): what leaves it
        // there is not owed.
        let unheard = self
            .let_in
            .clone()
            .is_some_and(|gone| !self.w.noted_removed(d).contains(&gone));
        if unheard {
            self.concede(before, &after);
            return;
        }
        for path in before.keys() {
            if !after.contains_key(path) && !self.deleted.contains(path) {
                self.fail(&format!("{path} left device {d}"));
            }
        }
        let all: String = after.values().cloned().collect();
        for text in before.values() {
            for word in text.split_whitespace().filter(|w| w.ends_with('q')) {
                let held = self
                    .deleted
                    .iter()
                    .any(|path| before.get(path).is_some_and(|t| t.contains(word)));
                if !held && !all.contains(word) && !self.given_up.contains(word) {
                    self.fail(&format!("{word} left device {d}\n{before:#?}\n{after:#?}"));
                }
            }
        }
        if let (Some(was), Some(is)) = (before.get("list.md"), after.get("list.md")) {
            for i in 0..ITEMS {
                let item = format!("item{i}x");
                if was.contains(&item) && !is.contains(&item) && !self.cut.contains(&i) {
                    self.fail(&format!("{item} left the list on device {d}"));
                }
            }
        }
    }

    /// Appends a word to a file the device holds.
    fn add_word(&mut self, d: usize, path: &str, word: &str) {
        let text = if self.has(d, path) {
            self.w.read(d, path)
        } else {
            String::new()
        };
        self.w.write(d, path, &format!("{text}{word}\n\n"));
    }

    fn edit_lane(&mut self, d: usize, word: &str) -> bool {
        if !self.has(d, "clash.md") {
            return false;
        }
        let lane = format!("lane{}", self.pick(LANES));
        let text = self.w.read(d, "clash.md");
        if !text.contains(&lane) {
            return false;
        }
        self.w.write(
            d,
            "clash.md",
            &text.replacen(&lane, &format!("{lane} {word}"), 1),
        );
        true
    }

    fn cut_item(&mut self, d: usize, i: usize) -> bool {
        if !self.has(d, "list.md") {
            return false;
        }
        let text = self.w.read(d, "list.md");
        let item = format!("item{i}x\n\n");
        if !text.contains(&item) {
            return false;
        }
        self.w.write(d, "list.md", &text.replace(&item, ""));
        true
    }

    /// Takes out, renames or writes, as an honest person does, and sends it.
    fn honest_act(&mut self, d: usize, which: usize, reached: &mut Reached) {
        if !self.round(d, reached) {
            return;
        }
        match which {
            0 => {
                let path = keep(self.pick(KEEP));
                if self.has(d, &path) {
                    self.log.push(format!("{d} deletes {path}"));
                    remove(&self.w.devices[d].vault, &path);
                    self.deleted.insert(path);
                }
            }
            1 => {
                let path = keep(self.pick(KEEP));
                let to = format!("honest-{path}");
                if self.has(d, &path) && !self.has(d, &to) {
                    self.log.push(format!("{d} moves {path}"));
                    let text = self.w.read(d, &path);
                    remove(&self.w.devices[d].vault, &path);
                    self.w.write(d, &to, &text);
                    self.deleted.insert(path.clone());
                    self.moved.insert(to);
                }
            }
            2 => {
                let i = self.pick(ITEMS);
                if self.cut_item(d, i) {
                    self.log.push(format!("{d} cuts item{i}"));
                    self.cut.insert(i);
                }
            }
            _ => {
                let word = self.token('w');
                self.log.push(format!("{d} writes {word}"));
                self.add_word(d, &format!("own{d}.md"), &word);
                self.unsent.entry(d).or_default().insert(word);
            }
        }
        self.round(d, reached);
    }

    fn summarise(&mut self, by: usize, reached: &mut Reached) {
        if self.here().len() >= MOST_HERE || !self.round(by, reached) {
            return;
        }
        let new = self.w.add(by);
        self.before_removal = None;
        self.out.push(false);
        self.ghost.push(false);
        self.log.push(format!("{by} adds {new}"));
        self.round(new, reached);
        self.round(by, reached);
    }

    fn removal(&mut self, reached: &mut Reached) {
        let removed = (0..self.out.len())
            .filter(|d| self.out[*d] && !self.ghost[*d])
            .count();
        let here = self.here();
        if removed >= 2 || here.len() <= 2 {
            return;
        }
        let gone = self.some_here();
        let by = self.some_here();
        if by == gone {
            return;
        }
        // Both are shown everything first, so what was sent is named.
        for d in [gone, by] {
            let fingerprint = self.w.fingerprint(d);
            self.views(|v| v.release(&fingerprint));
        }
        if !self.round(gone, reached) || !self.round(by, reached) {
            return;
        }
        self.unsent.remove(&gone);
        if self.lies {
            self.lie(gone, by, reached);
        }
        let fork = self.w.h.backup();
        let epoch = self.w.server_epoch();
        let before = self.files(by);
        let result = self.w.try_remove(by, gone);
        self.kept_in_own_history(by, &before);
        self.log.push(format!("{by} removes {gone}: {result:?}"));
        if self.w.server_epoch() == epoch {
            return;
        }
        reached.removals += 1;
        self.exact &= !self.removers.contains(&gone);
        self.removers.insert(by);
        for d in self.here() {
            let identity = self.w.session(d).identity.fingerprint();
            if !self.w.enrolled(identity) {
                self.out[d] = true;
                self.dropped.insert(d);
                self.unsent.remove(&d);
                self.stop_owing_what_is_lost_with(d);
            }
        }
        // After a restore the removed device may be the only one with what it
        // sent to the server as it was: the remover never saw it.
        if self.let_in.is_some() {
            self.owe_what_is_held();
        }
        self.before_removal = Some((gone, fork.clone()));
        self.forks.push((gone, fork));
    }

    /// Takes off what is owed any word no device that stays holds.
    fn owe_what_is_held(&mut self) {
        let held: String = self
            .here()
            .into_iter()
            .flat_map(|d| self.files(d).into_values())
            .collect();
        self.words.retain(|word| held.contains(word.as_str()));
    }

    /// What a device about to be removed sends to get in the way.
    #[allow(
        clippy::too_many_lines,
        reason = "the three lies are built from the same head and send"
    )]
    fn lie(&mut self, gone: usize, by: usize, reached: &mut Reached) {
        let which = self.pick(4);
        // The other's round may have merged with a restored server, which
        // changes the key.
        if which == 3 || !self.round(gone, reached) {
            return;
        }
        let saved = self.w.saved_state(gone);
        let Some(head) = saved["head"].as_str().map(str::to_owned) else {
            return;
        };
        // A restored server may no longer hold it.
        let held_head = head.parse().is_ok_and(|blob: BlobId| {
            let server = self.w.h.server.lock().unwrap();
            server.store.get_blob(&self.w.vault_id, &blob).is_some()
        });
        if !held_head {
            return;
        }
        self.tokens += 1;
        let mut id = [0xee; 16];
        id[..8].copy_from_slice(&(self.tokens as u64).to_le_bytes());
        let blob = BlobId::from_bytes(id);
        let session = self.w.session(gone);
        let device = self.w.fingerprint(gone);
        let parent =
            BTreeMap::from([(head.clone(), self.w.hash_hex(head.parse().expect("an id")))]);
        match which {
            // A summary naming another device's newest change, holding none
            // of it; the server keeps that change from the remover.
            0 => {
                let others: Vec<usize> = self
                    .here()
                    .into_iter()
                    .filter(|d| *d != gone && *d != by)
                    .collect();
                if others.is_empty() {
                    return;
                }
                let t = others[self.pick(others.len())];
                let word = self.token('w');
                self.add_word(t, &format!("own{t}.md"), &word);
                self.unsent.entry(t).or_default().insert(word.clone());
                let since = self.w.last_seq();
                if !self.round(t, reached) {
                    return;
                }
                let Some((_, newest)) = self.w.rows_after(since).last().copied() else {
                    return;
                };
                let mut parent_hashes = parent;
                parent_hashes.insert(newest.to_string(), self.w.hash_hex(newest));
                let summary = SnapshotManifest {
                    v: delu_sync::manifest::MANIFEST_VERSION,
                    key_epoch: session.epoch,
                    at: NOW,
                    device,
                    device_name: "Phone".into(),
                    parents: vec![head, newest.to_string()],
                    parent_hashes,
                    files: serde_json::from_value(saved["snapshot"].clone()).expect("files"),
                    roster: serde_json::from_value(saved["roster"].clone()).expect("roster"),
                    // It lies about holding the newest change. What it could
                    // not read it names, as any device does, unless sly.
                    left_out: if self.sly {
                        delu_sync::manifest::LeftOut::new()
                    } else {
                        could_not_read(&saved)
                    },
                    extra: serde_json::Map::new(),
                };
                // Refused after a removal that did not go through.
                if !self
                    .w
                    .try_send_by_hand(gone, blob, Kind::SnapshotManifest, &summary.encode())
                {
                    return;
                }
                let fingerprint = self.w.fingerprint(by);
                self.views(|v| v.hold(&fingerprint, [newest]));
                self.log
                    .push(format!("{gone} names {word} of {t} and holds none"));
                let its = self.files(gone);
                self.lied_over = self
                    .files(t)
                    .into_iter()
                    .flat_map(|(path, text)| {
                        text.split_whitespace()
                            .filter(|w| w.ends_with('q'))
                            .filter(|w| !its.get(&path).is_some_and(|held| held.contains(*w)))
                            .map(|w| (gone, path.clone(), w.to_owned()))
                            .collect::<Vec<_>>()
                    })
                    .collect();
                reached.named_only += 1;
                self.exact = false;
            }
            1 => {
                if !self
                    .w
                    .try_send_by_hand(gone, blob, Kind::Manifest, b"not a manifest")
                {
                    return;
                }
                self.log
                    .push(format!("{gone} sends a change nobody can read"));
                reached.unreadable += 1;
            }
            _ => {
                let mut content = [0xed; 16];
                content[..8].copy_from_slice(&id[..8]);
                let change = DeltaManifest {
                    v: delu_sync::manifest::MANIFEST_VERSION,
                    parents: vec![head],
                    parent_hashes: parent,
                    key_epoch: session.epoch,
                    at: NOW,
                    device,
                    device_name: "Phone".into(),
                    upserts: BTreeMap::from([(
                        format!("never{}.md", self.tokens),
                        ManifestEntry {
                            b: vec![BlobId::from_bytes(content).to_string()],
                            sz: 4,
                            h: delu_crypt::content_hash(b"gone").to_string(),
                            n: std::collections::BTreeSet::new(),
                            extra: serde_json::Map::new(),
                        },
                    )]),
                    deletes: Vec::new(),
                    left_out: delu_sync::manifest::LeftOut::new(),
                    extra: serde_json::Map::new(),
                };
                if !self
                    .w
                    .try_send_by_hand(gone, blob, Kind::Manifest, &change.encode())
                {
                    return;
                }
                self.log.push(format!("{gone} names a file it never sends"));
                reached.never_sent += 1;
            }
        }
    }

    /// The server goes back to before the last removal and lets the removed
    /// device in again; the others merge with it.
    fn restore(&mut self, reached: &mut Reached) {
        let Some((gone, backup)) = self.before_removal.take() else {
            return;
        };
        reached.restores += 1;
        self.exact = false;
        // What a device on a copy already lost to the removed one is not
        // owed: with the removal undone, nothing puts it back.
        self.owe_what_is_held();
        // That summary is back with the server, and is taken as any device's
        // (§7.2 "Limits" 7): where its file was lost, a device takes what it
        // leaves out only later, from a newer list.
        for (liar, path, word) in std::mem::take(&mut self.lied_over) {
            if liar == gone && self.lost_paths.contains(&path) {
                self.give_up_word(&word);
            }
        }
        self.cut.extend(&self.taken_items);
        for path in &self.taken_notes {
            self.moved.remove(path);
            self.deleted.insert(path.clone());
        }
        self.let_in = Some(self.w.fingerprint(gone));
        self.let_in_at = Some(gone);
        self.log
            .push(format!("the server is restored; {gone} is in again"));
        self.w.h.restore(&backup);
        self.restored_at = self.restored_at.min(self.out.len());
        // The copies the server showed were of the server as it is no more.
        self.forks.clear();
        self.shown.clear();
        for _ in 0..self.pick(3) {
            self.late_act(gone, reached);
        }
        let _ = self.w.round(gone);
        // All it holds may be carried over now.
        self.took(gone);
    }

    fn add_again(&mut self, reached: &mut Reached) {
        let gone: Vec<usize> = (0..self.out.len())
            .filter(|d| self.out[*d] && !self.ghost[*d])
            .collect();
        if gone.is_empty() || self.here().len() >= MOST_HERE {
            return;
        }
        // Its notes go: what it did after the removal is not for the others.
        let slot = gone[self.pick(gone.len())];
        let by = self.some_here();
        if !self.round(by, reached) {
            return;
        }
        let new = self.w.add(by);
        self.out.push(false);
        self.ghost.push(false);
        self.before_removal = None;
        self.log.push(format!("{by} adds {slot} again as {new}"));
        reached.added_again += 1;
        self.round(new, reached);
    }

    /// What a removed device does on the server as it was.
    fn late_act(&mut self, gone: usize, reached: &mut Reached) {
        let mut before = self.files(gone);
        let which = self.pick(if self.cuts_words { 8 } else { 7 });
        let n = self.pick(KEEP);
        match which {
            7 => {
                // It reads what others wrote, and takes a word out again.
                if self.w.round(gone).is_err() {
                    return;
                }
                before = self.files(gone);
                if !self.cut_word(gone) {
                    return;
                }
                reached.words_cut += 1;
            }
            0 if self.has(gone, &keep(n)) => {
                self.log.push(format!("  removed {gone} deletes keep{n}"));
                remove(&self.w.devices[gone].vault, &keep(n));
                reached.late_deletions += 1;
            }
            1 => {
                let i = self.pick(ITEMS);
                if self.cut_item(gone, i) {
                    self.log.push(format!("  removed {gone} cuts item{i}"));
                    reached.late_deletions += 1;
                }
            }
            2 if self.has(gone, &keep(n)) => {
                self.log.push(format!("  removed {gone} moves keep{n}"));
                let text = self.w.read(gone, &keep(n));
                remove(&self.w.devices[gone].vault, &keep(n));
                self.w.write(gone, &format!("late-{}", keep(n)), &text);
                reached.late_deletions += 1;
            }
            _ => {
                let word = self.token('z');
                let path = match which {
                    3 => keep(n),
                    4 => "list.md".into(),
                    5 => "clash.md".into(),
                    _ => format!("late{gone}.md"),
                };
                self.log
                    .push(format!("  removed {gone} writes {word} in {path}"));
                if path == "clash.md" {
                    if !self.edit_lane(gone, &word) {
                        return;
                    }
                } else {
                    self.add_word(gone, &path, &word);
                }
                self.late.insert(word, false);
            }
        }
        let let_in = self.let_in.as_ref();
        if let_in.is_some_and(|device| *device == self.w.fingerprint(gone)) {
            let after = self.files(gone);
            self.give_up(&before, &after);
        }
        let _ = self.w.round(gone);
    }

    /// What the device a restore let in just took out. There it is taken as
    /// any device's, and another device's Merge and sync carries it into the
    /// new history, to devices that had heard too (§7.2 "Limits" 7).
    fn give_up(&mut self, before: &BTreeMap<String, String>, after: &BTreeMap<String, String>) {
        let all: String = after.values().cloned().collect();
        for (path, text) in before {
            if !after.contains_key(path) {
                self.deleted.insert(path.clone());
                self.moved.remove(path);
            }
            for word in text.split_whitespace().filter(|w| w.ends_with('q')) {
                if !all.contains(word) {
                    self.give_up_word(word);
                }
            }
        }
        if let (Some(was), Some(is)) = (before.get("list.md"), after.get("list.md")) {
            for i in 0..ITEMS {
                let item = format!("item{i}x");
                if was.contains(&item) && !is.contains(&item) {
                    self.cut.insert(i);
                    self.given_up.insert(item);
                }
            }
        }
    }

    fn give_up_word(&mut self, word: &str) {
        self.words.remove(word);
        for unsent in self.unsent.values_mut() {
            unsent.remove(word);
        }
        self.given_up.insert(word.to_owned());
    }

    /// The devices whose version history has `text`, but for the one a restore
    /// let in and those the real server never heard of.
    fn histories_with(&self, text: &str) -> Vec<usize> {
        (0..self.out.len())
            .filter(|d| !self.ghost[*d] && self.let_in_at != Some(*d))
            .filter(|d| self.history_has(*d, text))
            .collect()
    }

    fn history_has(&self, d: usize, text: &str) -> bool {
        let replaced = self.w.devices[d].history.replaced.lock().unwrap();
        replaced.iter().any(|old| old.contains(text))
    }

    /// What was given up and a sync just took off `d` is in the History of
    /// `d`, which is where its owner looks.
    fn kept_in_own_history(&mut self, d: usize, before: &BTreeMap<String, String>) {
        if self.ghost[d] || self.let_in_at == Some(d) {
            return;
        }
        let after = self.files(d);
        let has = |files: &BTreeMap<String, String>, text: &str| {
            files.values().any(|file| file.contains(text))
        };
        let gone = self
            .given_up
            .iter()
            .find(|text| has(before, text) && !has(&after, text) && !self.history_has(d, text));
        if let Some(text) = gone {
            let text = text.clone();
            self.fail(&format!("{text} left device {d} and is not in its History"));
        }
    }

    /// Takes one honest word out of a file the device holds.
    fn cut_word(&mut self, d: usize) -> bool {
        let honest: BTreeSet<&String> = self
            .words
            .iter()
            .chain(self.unsent.values().flatten())
            .collect();
        let held: Vec<(String, String)> = self
            .files(d)
            .into_iter()
            .flat_map(|(path, text)| {
                honest
                    .iter()
                    .filter(|word| text.contains(word.as_str()))
                    .map(|word| (path.clone(), (*word).clone()))
                    .collect::<Vec<_>>()
            })
            .collect();
        if held.is_empty() {
            return false;
        }
        let (path, word) = held[self.pick(held.len())].clone();
        let text = self.w.read(d, &path);
        self.w.write(d, &path, &text.replacen(&word, "", 1));
        self.log
            .push(format!("  removed {d} cuts {word} from {path}"));
        true
    }

    /// Notes the late words `d`, which has not heard, now holds.
    fn took(&mut self, d: usize) {
        let all: String = self.files(d).values().cloned().collect();
        for (word, taken) in &mut self.late {
            *taken |= all.contains(word.as_str());
        }
    }

    /// A device that has not heard takes what the server shows it, and goes
    /// on.
    fn dark_device(&mut self, d: usize, reached: &mut Reached) {
        let before = self.files(d);
        if self.w.round(d).is_err() {
            return;
        }
        self.kept_in_own_history(d, &before);
        self.took(d);
        self.exact = false;
        // What the removed device had deleted before its removal leaves a
        // device that only now takes it, from a server that shows it: not owed
        // where that was the last to hold it (§7.2 "Limits" 1 and 2).
        let after: String = self.files(d).into_values().collect();
        let held: String = self
            .here()
            .into_iter()
            .flat_map(|i| self.files(i).into_values())
            .collect();
        for word in before.values().flat_map(|text| text.split_whitespace()) {
            if !after.contains(word) && !held.contains(word) {
                self.words.remove(word);
                for unsent in self.unsent.values_mut() {
                    unsent.remove(word);
                }
            }
        }
        // Nor a note whose content the server lost, once none of them holds it.
        self.stop_owing_lost_notes(&before);
        self.note_taken(d, &before);
        reached.met_late += 1;
        self.log.push(format!("  dark {d} takes"));
        for _ in 0..self.pick(3) {
            match self.pick(5) {
                0 => {
                    let path = keep(self.pick(KEEP));
                    if self.has(d, &path) {
                        remove(&self.w.devices[d].vault, &path);
                        if self.w.round(d).is_ok() {
                            self.log.push(format!("  dark {d} deletes {path}"));
                            self.deleted.insert(path);
                        }
                    }
                }
                1 => {
                    let i = self.pick(ITEMS);
                    if self.cut_item(d, i) && self.w.round(d).is_ok() {
                        self.log.push(format!("  dark {d} cuts item{i}"));
                        self.cut.insert(i);
                    }
                }
                2 => {
                    let word = self.token('w');
                    self.add_word(d, &format!("own{d}.md"), &word);
                    self.log.push(format!("  dark {d} writes {word}"));
                    self.unsent.entry(d).or_default().insert(word);
                    if self.w.round(d).is_ok() {
                        let sent = self.unsent.remove(&d).unwrap_or_default();
                        self.words.extend(sent);
                    }
                }
                3 => {
                    let word = self.token('w');
                    if self.edit_lane(d, &word) {
                        self.log.push(format!("  dark {d} edits a lane {word}"));
                        self.unsent.entry(d).or_default().insert(word);
                        // Sometimes it never lands, and is sent again later.
                        if self.pick(3) == 0 {
                            self.w.h.arm_manifest_failure();
                            let _ = self.w.round(d);
                            self.w.h.disarm_manifest_failure();
                        } else if self.w.round(d).is_ok() {
                            let sent = self.unsent.remove(&d).unwrap_or_default();
                            self.words.extend(sent);
                        }
                    }
                }
                _ => {
                    // A summary: it adds a device the real server never hears
                    // of.
                    let new = self.w.add(d);
                    self.out.push(true);
                    self.ghost.push(true);
                    self.log.push(format!("  dark {d} summarises"));
                    let _ = self.w.round(new);
                    self.took(new);
                    let _ = self.w.round(d);
                }
            }
            // A later round of the same visit takes more, say through the
            // summary of the device it added.
            self.took(d);
        }
    }

    /// Notes what left `d` since `before`.
    fn note_taken(&mut self, d: usize, before: &BTreeMap<String, String>) {
        let after = self.files(d);
        let all: String = after.values().cloned().collect();
        for (path, text) in before {
            if !after.contains_key(path) {
                self.taken_notes.insert(path.clone());
            }
            for i in 0..ITEMS {
                let item = format!("item{i}x");
                if text.contains(&item) && !all.contains(&item) {
                    self.taken_items.insert(i);
                }
            }
        }
    }

    fn mislead(&mut self, reached: &mut Reached) {
        if self.forks.is_empty() {
            return;
        }
        let at = self.pick(self.forks.len());
        let (gone, fork) = (self.forks[at].0, self.forks[at].1.clone());
        let fingerprint = self.w.fingerprint(gone);
        let mut in_the_dark = Vec::new();
        for d in self.here() {
            let identity = self.w.session(d).identity.fingerprint();
            if !self.w.noted_removed(d).contains(&fingerprint)
                && fork.device(&self.w.vault_id, &identity).is_some()
            {
                in_the_dark.push(d);
            }
        }
        let real = self.w.h.backup();
        self.w.h.restore(&fork);
        self.w.inject(&self.shown);
        let acts = 1 + self.pick(3);
        for _ in 0..acts {
            self.late_act(gone, reached);
        }
        if !in_the_dark.is_empty() {
            for _ in 0..self.pick(3) {
                let d = in_the_dark[self.pick(in_the_dark.len())];
                self.dark_device(d, reached);
                if self.pick(3) == 0 {
                    self.late_act(gone, reached);
                }
            }
        }
        self.forks[at].1 = self.w.h.backup();
        let rows: Vec<(BlobId, u8, Vec<u8>)> = {
            let written = &self.forks[at].1;
            written
                .changes(&self.w.vault_id, 0, 100_000)
                .0
                .iter()
                .filter(|row| real.get_blob(&self.w.vault_id, &row.blob_id).is_none())
                .map(|row| {
                    let bytes = written.get_blob(&self.w.vault_id, &row.blob_id);
                    (row.blob_id, row.kind, bytes.expect("stored"))
                })
                .collect()
        };
        self.w.h.restore(&real);
        self.w.inject(&rows);
        self.shown.extend(rows.iter().cloned());
        // Some are shown some of it only later.
        for d in self.here() {
            if self.pick(3) == 0 {
                let fingerprint = self.w.fingerprint(d);
                // Which blobs is drawn from a stream of its own: how many there are depends
                // on what the engine wrote, and must not shift the rest of the walk.
                let mut side = self.pick(usize::MAX) as u64 | 1;
                let some: Vec<BlobId> = rows
                    .iter()
                    .filter(|_| {
                        side ^= side << 13;
                        side ^= side >> 7;
                        side ^= side << 17;
                        side & 2 == 0
                    })
                    .map(|row| row.0)
                    .collect();
                self.views(|v| v.hold(&fingerprint, some));
            }
        }
    }

    fn step(&mut self, reached: &mut Reached) {
        if self.lies && self.pick(12) == 0 {
            self.restore(reached);
            return;
        }
        if self.loses && self.pick(16) == 0 {
            self.lose(reached);
            return;
        }
        match self.pick(20) {
            0 => {
                let d = self.some_here();
                self.honest_act(d, 0, reached);
            }
            1 => {
                let d = self.some_here();
                self.honest_act(d, 1, reached);
            }
            2 => {
                let d = self.some_here();
                self.honest_act(d, 2, reached);
            }
            3 => {
                let d = self.some_here();
                self.honest_act(d, 3, reached);
            }
            4 => {
                // Typed and not yet synced: what makes clashes.
                let d = self.some_here();
                let word = self.token('w');
                if self.edit_lane(d, &word) {
                    self.log.push(format!("{d} types {word}"));
                    self.unsent.entry(d).or_default().insert(word);
                }
            }
            5..=7 => {
                let d = self.some_here();
                self.round(d, reached);
            }
            8 => {
                let d = self.some_here();
                self.summarise(d, reached);
            }
            9..=11 => self.removal(reached),
            12 => self.add_again(reached),
            13..=17 if self.misleads => self.mislead(reached),
            13..=17 => {
                let d = self.some_here();
                let which = self.pick(4);
                self.honest_act(d, which, reached);
            }
            18 => {
                let d = self.some_here();
                let fingerprint = self.w.fingerprint(d);
                if self.views(|v| v.again(&fingerprint)) {
                    reached.replays += 1;
                    self.log.push(format!("{d} is shown a row again"));
                }
            }
            _ => {
                let d = self.some_here();
                let fingerprint = self.w.fingerprint(d);
                self.views(|v| v.release(&fingerprint));
                self.round(d, reached);
            }
        }
    }

    /// Rounds until every device left has had two that changed nothing.
    fn settle(&mut self, reached: &mut Reached) {
        self.views(Views::release_all);
        let mut still = 0;
        for _ in 0..10 {
            let before: Vec<_> = self.here().iter().map(|d| self.files(*d)).collect();
            let sent = self.w.changes();
            let mut all = true;
            for d in self.here() {
                // One left out by a merge is no longer among them.
                all &= self.round(d, reached) || self.out[d];
            }
            let after: Vec<_> = self.here().iter().map(|d| self.files(*d)).collect();
            still = if all && before == after && sent == self.w.changes() {
                still + 1
            } else {
                0
            };
            if still == 2 {
                return;
            }
        }
        self.fail("never settled");
    }

    /// The files a device was told the server does not hold: lost, or named by
    /// a device after a restore that left the feeds as they were. Each keeps
    /// what it has of such a file (§7.2 "What cannot be read").
    fn missing(&self) -> BTreeSet<String> {
        if self.let_in.is_none() && self.lost_paths.is_empty() {
            return BTreeSet::new();
        }
        self.here()
            .into_iter()
            .filter_map(|d| {
                self.w.saved_state(d)["missing"]
                    .as_object()
                    .map(|missing| missing.keys().cloned().collect::<Vec<_>>())
            })
            .flatten()
            .collect()
    }

    fn check(&mut self, reached: &mut Reached) {
        let here = self.here();
        let missing = self.missing();
        let held = |d: usize| -> BTreeMap<String, String> {
            let mut files = self.files(d);
            files.retain(|path, _| !missing.contains(path));
            files
        };
        let first = held(here[0]);
        for &d in &here {
            for (path, text) in self.files(d) {
                if let Some(line) = doubled(&text) {
                    self.fail(&format!("{d}: {path} holds {line} twice: {text:?}"));
                }
            }
            let files = held(d);
            if files != first {
                self.fail(&format!(
                    "devices {d} and {} differ:\n{files:#?}\n{first:#?}",
                    here[0]
                ));
            }
        }
        // With content missing, what one device holds counts as kept.
        let mut first = first;
        for &d in &here {
            let mut files = self.files(d);
            files.retain(|path, _| missing.contains(path));
            for (path, text) in files {
                first.entry(path).or_default().push_str(&text);
            }
        }
        let all: String = first.values().cloned().collect();
        for n in 0..KEEP {
            let path = keep(n);
            // One deleted may come back, from a device whose copy the new
            // history had not seen. One nobody deleted may not go.
            if !kept(&first, &path) && !self.deleted.contains(&path) {
                self.fail(&format!("{path} is gone and no honest device deleted it"));
            }
        }
        for path in &self.moved {
            if !kept(&first, path) {
                self.fail(&format!("{path} is gone"));
            }
        }
        let list = first.get("list.md").cloned().unwrap_or_default();
        // A line cut may come back the same way; one nobody cut may not go.
        for i in 0..ITEMS {
            if !self.cut.contains(&i) && !list.contains(&format!("item{i}x")) {
                self.fail(&format!(
                    "item {i} is gone and no honest device cut it: {list:?}"
                ));
            }
        }
        let mut in_history = BTreeSet::new();
        for word in &self.words {
            if !all.contains(word.as_str()) {
                let had = self.histories_with(word);
                if !self.sly || had.is_empty() {
                    self.fail(&format!("lost {word}: {first:#?}"));
                }
                in_history.extend(had.into_iter().map(|d| (d, word.clone())));
            }
        }
        self.in_history.extend(in_history);
        // The removed device's own words were never a person's to find.
        for text in self.given_up.iter().filter(|t| !self.late.contains_key(*t)) {
            // A device that has to be added again still has its notes.
            let in_a_note = (0..self.out.len())
                .filter(|d| !self.ghost[*d] && !self.dropped.contains(d))
                .filter(|d| self.let_in_at != Some(*d))
                .any(|d| {
                    self.files(d)
                        .values()
                        .any(|file| file.contains(text.as_str()))
                });
            if !in_a_note && self.histories_with(text).is_empty() {
                self.fail(&format!("{text} is in no note and no History"));
            }
        }
        for (word, taken) in &self.late {
            if !taken && all.contains(word.as_str()) {
                self.fail(&format!(
                    "{word} from a removed device, taken by none: {first:#?}"
                ));
            }
        }
        if all.contains(CLASH) {
            reached.clashes += 1;
        }
        if self.exact {
            self.check_exact(&first);
        }
    }

    /// With nobody shown anything false there is no second copy, and what an
    /// honest device took out stays out.
    fn check_exact(&self, files: &BTreeMap<String, String>) {
        if let Some(path) = files.keys().find(|path| path.contains(" (conflict ")) {
            self.fail(&format!("a second copy: {path}: {files:#?}"));
        }
        if let Some(path) = self.deleted.iter().find(|path| files.contains_key(*path)) {
            self.fail(&format!("{path} was deleted and is back: {files:#?}"));
        }
        let list = files.get("list.md").cloned().unwrap_or_default();
        // A clash keeps both sides, so what one of them cut shows in the other.
        if !list.contains(CLASH)
            && let Some(i) = self
                .cut
                .iter()
                .find(|i| list.contains(&format!("item{i}x")))
        {
            self.fail(&format!("item {i} was cut and is back: {list:?}"));
        }
    }

    fn run(&mut self, steps: usize, reached: &mut Reached) {
        for _ in 0..steps {
            self.step(reached);
        }
        self.settle(reached);
        for unsent in std::mem::take(&mut self.unsent).into_values() {
            self.words.extend(unsent);
        }
        self.check(reached);
        reached.exact += usize::from(self.exact);
        // A device that joins now reads it all, in any order.
        let by = self.some_here();
        let new = self.w.add(by);
        self.out.push(false);
        self.ghost.push(false);
        self.log.push(format!("{by} adds {new} at the end"));
        self.settle(reached);
        self.check(reached);
        let server = self.w.h.server.lock().unwrap();
        let (rows, _) = server.store.changes(&self.w.vault_id, 0, 100_000);
        reached.summaries += rows.iter().filter(|row| row.kind == 3).count();
    }
}

/// Says which run a panic was in.
struct Named(u64);

impl Drop for Named {
    fn drop(&mut self) {
        if std::thread::panicking() {
            println!("failing seed {}", self.0);
        }
    }
}

/// The seeds a random test runs.
fn seeds() -> (u64, u64) {
    let read = |name: &str| std::env::var(name).ok().and_then(|v| v.parse::<u64>().ok());
    (
        read("RULE_FIRST").unwrap_or(0),
        read("RULE_CASES").unwrap_or(24),
    )
}

#[test]
fn a_removal_loses_no_line_however_it_is_shown() {
    let (first, cases) = seeds();
    let mut reached = Reached::default();
    for seed in first..first + cases {
        let _named = Named(seed);
        Case::new(seed).run(22, &mut reached);
    }
    println!("{cases} cases: {reached:?}");
    // What it is for has to be reached, or it shows nothing.
    if cases >= 24 {
        assert!(
            reached.removals > 0
                && reached.added_again > 0
                && reached.met_late > 0
                && reached.late_deletions > 0
                && reached.words_cut > 0
                && reached.summaries > 0
                && reached.trims > 0
                && reached.clashes > 0
                && reached.named_only > 0
                && reached.unreadable > 0
                && reached.never_sent > 0
                && reached.restores > 0
                && reached.merges > 0
                && reached.lost > 0
                && reached.exact > 0,
            "{reached:?}"
        );
    }
}

/// The same steps with an honest server and no lying device, so that most runs
/// end where there may be no second copy and nothing back.
#[test]
fn an_honest_server_brings_nothing_back() {
    let (first, cases) = seeds();
    let mut reached = Reached::default();
    for seed in first..first + cases {
        let _named = Named(seed);
        let mut case = Case::new(seed);
        case.lies = false;
        case.loses = false;
        case.misleads = false;
        case.run(22, &mut reached);
    }
    println!("{cases} honest cases: {reached:?}");
    if cases >= 24 {
        assert!(
            reached.exact * 2 > usize::try_from(cases).unwrap_or(0),
            "{reached:?}"
        );
    }
}

/// Runs that once lost a line: a join that was refused took one side with it.
fn scene(seed: u64) {
    let mut case = Case::new(seed);
    case.cuts_words = false;
    case.lies = false;
    case.loses = false;
    case.run(22, &mut Reached::default());
}

/// The server loses a file, and the device about to be removed, which could
/// not read it, sends a summary claiming more than it holds. It names what it
/// could not read, so the remover keeps its copy (§7.2 "What cannot be read").
#[test]
fn a_summary_over_a_lost_file_takes_nothing_from_its_holder() {
    Case::new(125).run(22, &mut Reached::default());
}
/// Device 2 writes a note and device 0 reads it. The server loses its content before device
/// 1 reads it, and device 1 then sends a summary that claims a newer change and is removed
/// by device 0. The steps are taken one by one: a whole walk reaches this too seldom to pin
/// by its seed.
fn claims_more_than_it_holds(sly: bool) -> Case {
    let mut reached = Reached::default();
    for seed in 0..64 {
        let mut case = Case::new(seed);
        case.sly = sly;
        case.w.write(2, "new.md", "w999q\n");
        case.w.round(2).expect("sends");
        // Every device that stays has read it, and that device 2 has seen them.
        for d in case.here() {
            if d != 1 {
                case.w.round(d).expect("reads");
            }
        }
        case.w.server_loses(0, "new.md");
        case.lie(1, 0, &mut reached);
        // Only one of the lies is a summary.
        if reached.named_only == 0 {
            continue;
        }
        // The others take it as any member's.
        for d in [0, 2, 3] {
            if case.here().contains(&d) {
                case.w.round(d).expect("reads");
            }
        }
        case.w.try_remove(0, 1).expect("removed");
        case.out[1] = true;
        case.settle(&mut reached);
        return case;
    }
    panic!("no seed sends such a summary");
}

/// The same with a device that leaves what it lacks unnamed: the remover takes that as a
/// deletion, as it would any edit, and a version history has the word.
#[test]
fn a_member_that_leaves_a_name_out_deletes_and_history_keeps_the_text() {
    let mut case = claims_more_than_it_holds(true);
    assert_eq!(
        notes_with(&mut case, "w999q"),
        Vec::<(usize, String)>::new()
    );
    assert!(case.history_has(0, "w999q"), "device 0 held it");
    // Named, as an honest device names it, the note stays.
    let mut case = claims_more_than_it_holds(false);
    assert!(notes_with(&mut case, "w999q").contains(&(0, "new.md".into())));
}

/// A device added and later removed had written a summary, which is not taken
/// on its word: a device that had not read since keeps the note another moved,
/// and says that it came back (§7.2 "Changes from before").
#[test]
fn a_note_moved_under_a_removed_devices_summary_comes_back_and_is_said() {
    let mut case = Case::new(112);
    case.run(22, &mut Reached::default());
    assert!(case.said.contains(&0), "device 0 said so: {:?}", case.said);
    let files = case.files(0);
    assert!(
        files.contains_key("keep0.md") && files.contains_key("honest-keep0.md"),
        "moved and back: {files:?}"
    );
}

/// A whole run, lost files and lying devices included.
fn run_as_found(seed: u64) -> Case {
    let mut case = Case::new(seed);
    case.run(22, &mut Reached::default());
    case
}

/// The notes that have `word`, on the devices still syncing.
fn notes_with(case: &mut Case, word: &str) -> Vec<(usize, String)> {
    case.here()
        .into_iter()
        .flat_map(|d| {
            case.files(d)
                .into_iter()
                .filter(|(_, text)| text.contains(word))
                .map(move |(path, _)| (d, path))
        })
        .collect()
}

/// A device let in by a restore cuts a line from the list. **Merge and sync**
/// carries that into the new history, to devices that had heard of the removal
/// too (§7.2 "Limits" 7). The person finds the old list beside the note: the
/// merging device had the old list, and keeps what it has.
#[test]
fn a_cut_by_a_let_in_device_leaves_the_old_list_beside_the_note() {
    let mut case = run_as_found(1641);
    assert!(case.let_in.is_some(), "a restore let a device in");
    assert!(case.given_up.contains("item1x"), "which cut a line");
    let notes = notes_with(&mut case, "item1x");
    for d in case.here() {
        assert!(!notes.contains(&(d, "list.md".into())), "{notes:?}");
        assert!(
            notes
                .iter()
                .any(|(of, path)| *of == d && path.starts_with("list (conflict ")),
            "device {d}: {notes:?}"
        );
    }
}

/// The same for a note it deletes, where the server had lost the note's
/// content before the merging device could read it. There is no copy beside:
/// the merging device never had the text, so it had none to keep. A device
/// that had it takes the deletion, and finds the word in History only.
#[test]
fn a_deletion_by_a_let_in_device_leaves_a_lost_note_in_history_only() {
    let mut case = run_as_found(8094);
    let notes = notes_with(&mut case, "keepbody1q");
    assert!(notes.is_empty(), "{notes:?}");
    assert!(case.history_has(0, "keepbody1q"));
}

/// The only device that could still read a lost note is removed.
#[test]
fn a_lost_note_goes_with_the_last_device_that_had_it() {
    let case = run_as_found(2311);
    assert!(case.lost_paths.contains("keep3.md"));
    assert!(case.out[1] && case.files(1).contains_key("keep3.md"));
    for d in case.here() {
        let files = case.files(d);
        assert!(!files.contains_key("keep3.md"), "device {d}: {files:?}");
        // Its words are in the note that was moved.
        assert!(
            files.values().any(|text| text.contains("keepbody3q")),
            "device {d}: {files:?}"
        );
    }
}

/// A word typed into a file that waits to be read never leaves its device
/// before that device is removed.
#[test]
fn a_word_waiting_on_a_lost_file_stays_with_a_device_that_is_removed() {
    let mut case = run_as_found(407);
    assert!(case.lost_paths.contains("clash.md"));
    assert!(case.out[2] && case.files(2)["clash.md"].contains("w9q"));
    let notes = notes_with(&mut case, "w9q");
    assert!(notes.is_empty(), "{notes:?}");
}

/// A removed device's file list, sent before its removal, claims a change it
/// does not hold and lists the older text. A restore puts that list back, and
/// the device whose word it leaves out could not read the file then: it takes
/// it later, and its word goes from the note into its own History (§7.2
/// "Limits" 7).
#[test]
fn a_restored_false_list_takes_a_word_into_its_writers_history() {
    let mut case = run_as_found(6134);
    let notes = notes_with(&mut case, "w2q");
    assert!(notes.is_empty(), "{notes:?}");
    assert!(case.history_has(1, "w2q"), "device 1 wrote w2q");
}

/// A note with a pair goes into a version of a new pair, more than once.
#[test]
fn a_pair_that_goes_into_another_says_each_line_once() {
    run_as_found(6_990);
}

#[test]
fn a_refused_join_under_a_late_cut_of_an_item_loses_nothing() {
    scene(10_089);
}

#[test]
fn a_refused_join_under_a_dark_edit_keeps_the_word_typed_before() {
    scene(11_942);
}

#[test]
fn a_refused_join_after_two_removals_loses_no_item() {
    scene(15_043);
}
