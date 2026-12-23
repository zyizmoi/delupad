//! "What a removal takes back" (§7.2), tried from its six statements: three to
//! six devices, one or two of them removed and one added again, deletions,
//! cuts, moves and clashes, histories summarised and trimmed, and a server
//! that withholds, reorders and repeats, and shows devices that have not
//! heard what a removed one did afterwards.
//!
//! After every round nothing has left a device that no honest device took out.
//! At the end all who are left agree, the words honest devices wrote are
//! there, what they took out stayed out, and nothing a removed device did
//! afterwards is anywhere unless a device took it before it heard.
//!
//! `RULE_FIRST` and `RULE_CASES` run other seeds. Some past the default ones
//! reach the known fault that
//! `a_refused_join_of_two_honest_changes_loses_neither` shows.

use std::collections::{BTreeMap, BTreeSet};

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
    refused_deletions: usize,
    summaries: usize,
    trims: usize,
    clashes: usize,
    merges: usize,
    replays: usize,
}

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
    /// Cut after a removal, under an edit of the list a device that had not
    /// heard signed: the spec's limit, gone or back.
    either: BTreeSet<usize>,
    /// What each device wrote and has not sent.
    unsent: BTreeMap<usize, BTreeSet<String>>,
    /// What must be on every device at the end.
    words: BTreeSet<String>,
    /// Written after a removal, and whether a device that had not heard took
    /// it.
    late: BTreeMap<String, bool>,
    late_cuts: BTreeSet<usize>,
    /// First words of notes a device in the dark signed without them: the
    /// same limit, for a note a removed device emptied.
    emptied: BTreeSet<String>,
    tokens: usize,
    /// A person pressed Merge and sync, which deletes nothing.
    merged: bool,
    log: Vec<String>,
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
            either: BTreeSet::new(),
            unsent: BTreeMap::new(),
            words: BTreeSet::new(),
            late: BTreeMap::new(),
            late_cuts: BTreeSet::new(),
            emptied: BTreeSet::new(),
            tokens: 0,
            merged: false,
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
        let mut result = self.w.round(d);
        if matches!(result, Err(EngineError::Rollback)) {
            reached.merges += 1;
            self.merged = true;
            result = self.w.merge(d).and_then(|()| self.w.round(d));
        }
        self.log.push(format!(
            "round {d}: {}",
            result
                .as_ref()
                .map_or_else(|e| format!("{e:?}"), |()| "ok".into())
        ));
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

    fn stored(&self, d: usize) -> usize {
        let key = format!("state/{}", self.w.vault_id);
        futures::executor::block_on(self.w.devices[d].state.get(&key))
            .expect("state reads")
            .and_then(|saved| serde_json::from_slice::<serde_json::Value>(&saved).ok())
            .and_then(|state| state["manifest_ids"].as_array().map(Vec::len))
            .unwrap_or(0)
    }

    fn nothing_left(&self, d: usize, before: &BTreeMap<String, String>) {
        let after = self.files(d);
        for path in before.keys() {
            if !after.contains_key(path) && !self.deleted.contains(path) {
                self.fail(&format!("{path} left device {d}"));
            }
        }
        let all: String = after.values().cloned().collect();
        for text in before.values() {
            for word in text.split_whitespace().filter(|w| w.ends_with('q')) {
                let held = self.emptied.contains(word)
                    || self
                        .deleted
                        .iter()
                        .any(|path| before.get(path).is_some_and(|t| t.contains(word)));
                if !held && !all.contains(word) {
                    self.fail(&format!("{word} left device {d}\n{before:#?}\n{after:#?}"));
                }
            }
        }
        if let (Some(was), Some(is)) = (before.get("list.md"), after.get("list.md")) {
            for i in 0..ITEMS {
                let item = format!("item{i}x");
                if was.contains(&item)
                    && !is.contains(&item)
                    && !self.cut.contains(&i)
                    && !self.either.contains(&i)
                {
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
        let fork = self.w.h.backup();
        let epoch = self.w.server_epoch();
        let result = self.w.try_remove(by, gone);
        self.log.push(format!("{by} removes {gone}: {result:?}"));
        if self.w.server_epoch() == epoch {
            return;
        }
        reached.removals += 1;
        for d in self.here() {
            let identity = self.w.session(d).identity.fingerprint();
            if !self.w.enrolled(identity) {
                self.out[d] = true;
                self.unsent.remove(&d);
            }
        }
        self.forks.push((gone, fork));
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
        self.log.push(format!("{by} adds {slot} again as {new}"));
        reached.added_again += 1;
        self.round(new, reached);
    }

    /// What a removed device does on the server as it was.
    fn late_act(&mut self, gone: usize, reached: &mut Reached) {
        let which = self.pick(7);
        let n = self.pick(KEEP);
        match which {
            0 if self.has(gone, &keep(n)) => {
                self.log.push(format!("  removed {gone} deletes keep{n}"));
                remove(&self.w.devices[gone].vault, &keep(n));
                reached.refused_deletions += 1;
            }
            1 => {
                let i = self.pick(ITEMS);
                if self.cut_item(gone, i) {
                    self.log.push(format!("  removed {gone} cuts item{i}"));
                    self.late_cuts.insert(i);
                    reached.refused_deletions += 1;
                }
            }
            2 if self.has(gone, &keep(n)) => {
                self.log.push(format!("  removed {gone} moves keep{n}"));
                let text = self.w.read(gone, &keep(n));
                remove(&self.w.devices[gone].vault, &keep(n));
                self.w.write(gone, &format!("late-{}", keep(n)), &text);
                reached.refused_deletions += 1;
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
        let _ = self.w.round(gone);
    }

    /// A device that has not heard takes what the server shows it, and goes
    /// on.
    fn dark_device(&mut self, d: usize, reached: &mut Reached) {
        if self.w.round(d).is_err() {
            return;
        }
        let took: Vec<String> = {
            let all: String = self.files(d).values().cloned().collect();
            self.late
                .keys()
                .filter(|word| all.contains(word.as_str()))
                .cloned()
                .collect()
        };
        for word in took {
            self.late.insert(word, true);
        }
        reached.met_late += 1;
        self.log.push(format!("  dark {d} takes"));
        self.carries(d);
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
                        self.carries(d);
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
                    let _ = self.w.round(d);
                }
            }
        }
    }

    /// A device in the dark signs what it holds, so a cut it took may count
    /// from here on: the spec's limit.
    fn carries(&mut self, d: usize) {
        let mut files = self.files(d);
        for n in 0..KEEP {
            let body = format!("keepbody{n}q");
            if files
                .get(&keep(n))
                .is_some_and(|text| !text.contains(&body))
            {
                self.emptied.insert(body);
            }
        }
        let list = files.remove("list.md").unwrap_or_default();
        for i in &self.late_cuts {
            if !list.contains(&format!("item{i}x")) {
                self.either.insert(*i);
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
                let some: Vec<BlobId> = rows
                    .iter()
                    .filter(|_| self.pick(2) == 0)
                    .map(|row| row.0)
                    .collect();
                self.views(|v| v.hold(&fingerprint, some));
            }
        }
    }

    fn step(&mut self, reached: &mut Reached) {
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
            13..=17 => self.mislead(reached),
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
                all &= self.round(d, reached);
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

    fn check(&mut self, reached: &mut Reached) {
        let merged = self.merged;
        let here = self.here();
        let first = self.files(here[0]);
        for &d in &here {
            let files = self.files(d);
            if files != first {
                self.fail(&format!(
                    "devices {d} and {} differ:\n{files:#?}\n{first:#?}",
                    here[0]
                ));
            }
        }
        let all: String = first.values().cloned().collect();
        for n in 0..KEEP {
            let path = keep(n);
            // A removed device's words in it, taken before the news, are kept.
            let kept = first
                .get(&path)
                .is_some_and(|text| self.late.keys().any(|word| text.contains(word.as_str())));
            if first.contains_key(&path) == self.deleted.contains(&path) && !merged && !kept {
                self.fail(&format!(
                    "{path}: there {}, deleted {}",
                    first.contains_key(&path),
                    self.deleted.contains(&path)
                ));
            }
        }
        for path in &self.moved {
            if !first.contains_key(path) {
                self.fail(&format!("{path} is gone"));
            }
        }
        let list = first.get("list.md").cloned().unwrap_or_default();
        // A clash keeps both sides, so what one of them cut shows in the other.
        let clashed = list.contains(CLASH);
        for i in 0..ITEMS {
            let cut = self.cut.contains(&i);
            if if cut {
                clashed
            } else {
                self.either.contains(&i)
            } {
                continue;
            }
            if list.contains(&format!("item{i}x")) == cut && !merged {
                self.fail(&format!("item {i}, cut {cut}: {list:?}"));
            }
        }
        for word in &self.words {
            if !all.contains(word.as_str()) {
                self.fail(&format!("lost {word}: {first:#?}"));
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
    }

    fn run(mut self, steps: usize, reached: &mut Reached) {
        for _ in 0..steps {
            self.step(reached);
        }
        self.settle(reached);
        for unsent in std::mem::take(&mut self.unsent).into_values() {
            self.words.extend(unsent);
        }
        self.check(reached);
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

#[test]
fn a_removed_device_takes_back_nothing_however_it_is_shown() {
    let read = |name: &str| std::env::var(name).ok().and_then(|v| v.parse::<u64>().ok());
    let first = read("RULE_FIRST").unwrap_or(0);
    let cases = read("RULE_CASES").unwrap_or(24);
    let mut reached = Reached::default();
    for seed in first..first + cases {
        Case::new(seed).run(22, &mut reached);
    }
    println!("{cases} cases: {reached:?}");
    // What it is for has to be reached, or it shows nothing.
    if cases >= 24 {
        assert!(
            reached.removals > 0
                && reached.added_again > 0
                && reached.met_late > 0
                && reached.refused_deletions > 0
                && reached.summaries > 0
                && reached.trims > 0
                && reached.clashes > 0,
            "{reached:?}"
        );
    }
}
