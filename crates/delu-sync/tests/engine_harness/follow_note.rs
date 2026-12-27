//! Random runs of docs/spec/sync-protocol.md section 4: notes made, edited, renamed, swapped and
//! deleted on three or four devices that sync rarely, some rounds cut. No two notes end in one
//! file unless both were made at one path, no line written is lost, all devices hold the same
//! files, and no list has one name or one id twice.
//!
//! `PROPTEST_CASES` runs more than the 64 cases of a normal run.

use std::collections::{BTreeMap, BTreeSet};

use proptest::test_runner::FileFailurePersistence;

use super::*;

const NAMES: [&str; 5] = ["a.md", "b.md", "c.md", "dir/d.md", "dir/e.md"];
/// What every note made from the template starts as.
const PLAN: &str = "## Done\n## Doing\n## Blocked\n## Asks\n## News\n## Next\n";

#[derive(Debug, Clone)]
enum Op {
    New(usize, usize, bool),
    Edit(usize, usize),
    Rename(usize, usize, usize, bool),
    Capitals(usize, usize),
    Swap(usize, usize, usize),
    Delete(usize, usize),
    /// One note's text put at the end of another, and that note deleted.
    Paste(usize, usize, usize),
    /// A note from the template, with a line of its own or not, sometimes right after one made
    /// from it was deleted.
    Template(usize, usize, bool, bool),
    /// A note moved to another name and a new one written at the name it had.
    Aside(usize, usize, usize),
    Round(usize),
    Together(usize, usize),
    Cut(usize, usize, bool),
    /// A round in which the disk refuses one write, rename or removal, and goes on.
    Refused(usize, usize),
}

fn op() -> impl Strategy<Value = Op> {
    let d = || 0..4usize;
    let pick = || 0..8usize;
    let name = || 0..NAMES.len();
    prop_oneof![
        3 => (d(), name(), any::<bool>()).prop_map(|(d, n, u)| Op::New(d, n, u)),
        4 => (d(), pick()).prop_map(|(d, p)| Op::Edit(d, p)),
        3 => (d(), pick(), name(), any::<bool>()).prop_map(|(d, p, n, u)| Op::Rename(d, p, n, u)),
        1 => (d(), pick()).prop_map(|(d, p)| Op::Capitals(d, p)),
        1 => (d(), pick(), pick()).prop_map(|(d, a, b)| Op::Swap(d, a, b)),
        2 => (d(), pick()).prop_map(|(d, p)| Op::Delete(d, p)),
        1 => (d(), pick(), pick()).prop_map(|(d, a, b)| Op::Paste(d, a, b)),
        1 => (d(), name(), any::<bool>(), any::<bool>())
            .prop_map(|(d, n, own, after)| Op::Template(d, n, own, after)),
        2 => (d(), pick(), name()).prop_map(|(d, p, n)| Op::Aside(d, p, n)),
        4 => d().prop_map(Op::Round),
        1 => (d(), d()).prop_map(|(a, b)| Op::Together(a, b)),
        2 => (d(), 0..24usize, any::<bool>()).prop_map(|(d, s, t)| Op::Cut(d, s, t)),
        4 => (d(), 0..4usize).prop_map(|(d, nth)| Op::Refused(d, nth)),
    ]
}

/// The name with its first letter as written, or as a capital.
fn spelled(name: &str, upper: bool) -> String {
    let at = name.rfind('/').map_or(0, |slash| slash + 1);
    let (folder, leaf) = name.split_at(at);
    let mut letters = leaf.chars();
    match letters.next() {
        Some(first) if upper => {
            format!("{folder}{}{}", first.to_ascii_uppercase(), letters.as_str())
        }
        _ => name.to_owned(),
    }
}

fn marks(text: &str) -> BTreeSet<usize> {
    text.lines()
        .filter_map(|line| line.strip_prefix('m')?.split_once(' ')?.0.parse().ok())
        .collect()
}

/// The name without a number sync gave it.
fn unnumbered(path: &str) -> String {
    let name = path
        .split_once(" (")
        .map_or_else(|| path.to_owned(), |(stem, _)| format!("{stem}.md"));
    delu_sync::fold(&name)
}

struct Run {
    w: World,
    /// The paths each note has had. A device that knows neither of two notes at exactly one
    /// path joins them (rule 4), whether made there or renamed there.
    born: Vec<BTreeSet<String>>,
    unsent: BTreeMap<usize, usize>,
    written: Vec<String>,
    /// Lines of a file a person deleted.
    deleted: BTreeSet<String>,
    /// Names a device deleted since its last round.
    gone: BTreeSet<(usize, String)>,
    /// Notes a person put in one file.
    joined: BTreeSet<(usize, usize)>,
    /// Notes whose text a person moved into another.
    pasted: BTreeSet<usize>,
    /// New notes each device wrote at a name it moved a note from, since its last round.
    aside: BTreeSet<(usize, usize)>,
    /// Those that may read as the moved note rewritten: the device deleted one before it
    /// synced, which leaves a delete and a new file at that name (limit 2).
    replaced: BTreeSet<usize>,
    renamed: BTreeSet<usize>,
    /// How many times a note was given each name.
    wanted: BTreeMap<String, usize>,
    /// The names a note with no line of its own, such as one from the template, was moved
    /// between: what joins two notes by name can reach them through it.
    carried: Vec<(String, String)>,
    /// Devices whose last round was cut.
    cut: BTreeSet<usize>,
    lines: usize,
}

impl Run {
    fn files(&self, d: usize) -> Vec<String> {
        files_in(&self.w.devices[d].vault)
            .into_iter()
            // The notes nothing happens to keep a few deletes from looking like a disk
            // that went missing.
            .filter(|path| !path.starts_with(".delu/") && !path.starts_with("still"))
            .collect()
    }

    fn picked(&self, d: usize, pick: usize) -> Option<String> {
        let files = self.files(d);
        files.get(pick % files.len().max(1)).cloned()
    }

    fn taken(&self, d: usize, path: &str, except: &str) -> bool {
        self.files(d)
            .iter()
            .any(|at| at != except && delu_sync::fold(at) == delu_sync::fold(path))
    }

    fn line(&mut self, mark: usize) -> String {
        self.lines += 1;
        let line = format!("m{mark} line number {} of this note", self.lines);
        self.written.push(line.clone());
        line
    }

    fn renamed(&mut self, d: usize, to: &str) {
        for mark in marks(&self.w.read(d, to)) {
            self.born[mark].insert(to.to_owned());
            self.renamed.insert(mark);
        }
        *self.wanted.entry(delu_sync::fold(to)).or_default() += 1;
    }

    /// Whether no new file can go at `path`: one is there, or one deleted since the last round
    /// was, and the new one would read as that note rewritten.
    fn held(&self, d: usize, path: &str) -> bool {
        self.gone.contains(&(d, delu_sync::fold(path)))
            || self.taken(d, path, "")
            || self.w.devices[d].vault.get_string(path).is_some()
    }

    /// A new file at `path`: `head`, then `own` lines of its own.
    fn make(&mut self, d: usize, path: String, head: &str, own: usize) {
        *self.wanted.entry(delu_sync::fold(&path)).or_default() += 1;
        let mark = self.born.len();
        let lines: String = (0..own).map(|_| self.line(mark) + "\n").collect();
        self.w.write(d, &path, &format!("{head}{lines}"));
        if own > 0 {
            self.born.push(BTreeSet::from([path]));
            self.unsent.insert(mark, d);
        }
    }

    fn delete(&mut self, d: usize, path: &str) {
        delete(&self.w, d, path);
        self.gone.insert((d, delu_sync::fold(path)));
        let new = self.aside.iter().filter(|(at, _)| *at == d);
        self.replaced.extend(new.map(|(_, mark)| *mark));
    }

    /// A round that was cut may leave a file it wrote with no record of it. Deleted elsewhere
    /// before this device's next round, it reads as a note made here, and one that another
    /// device edited meanwhile then stands beside it under a number.
    fn was_cut(&mut self, d: usize) {
        self.cut.insert(d);
        let state = self.w.saved_state(d);
        for path in self.files(d) {
            let made_here = marks(&self.w.read(d, &path))
                .iter()
                .any(|mark| self.unsent.get(mark) == Some(&d));
            if state["snapshot"].get(&path).is_none() && !made_here {
                *self.wanted.entry(delu_sync::fold(&path)).or_default() += 1;
            }
        }
    }

    /// Before a file moves from `from` to `to`.
    fn carries(&mut self, d: usize, from: &str, to: &str) {
        if marks(&self.w.read(d, from)).is_empty() {
            self.carried.push((unnumbered(from), unnumbered(to)));
        }
    }

    fn synced(&mut self, d: usize) {
        self.unsent.retain(|_, maker| *maker != d);
        self.cut.remove(&d);
        self.gone.retain(|(at, _)| *at != d);
        self.aside.retain(|(at, _)| *at != d);
    }

    // Reason: one arm for each thing a person or a device does.
    #[allow(clippy::too_many_lines)]
    fn step(&mut self, op: &Op) -> Result<(), TestCaseError> {
        let count = self.w.devices.len();
        match *op {
            Op::New(d, name, upper) => {
                let d = d % count;
                let path = spelled(NAMES[name], upper);
                if !self.held(d, &path) {
                    self.make(d, path, "", 6);
                }
            }
            Op::Edit(d, pick) => {
                let d = d % count;
                let Some(path) = self.picked(d, pick) else {
                    return Ok(());
                };
                let text = self.w.read(d, &path);
                let Some(mark) = marks(&text).first().copied() else {
                    return Ok(());
                };
                let line = self.line(mark);
                self.w.write(d, &path, &format!("{text}{line}\n"));
            }
            Op::Rename(d, pick, name, upper) => {
                let d = d % count;
                let Some(from) = self.picked(d, pick) else {
                    return Ok(());
                };
                let to = spelled(NAMES[name], upper);
                if from == to || self.taken(d, &to, &from) {
                    return Ok(());
                }
                self.carries(d, &from, &to);
                move_file(&self.w, d, &from, &to);
                self.renamed(d, &to);
            }
            Op::Capitals(d, pick) => {
                let d = d % count;
                let Some(from) = self.picked(d, pick) else {
                    return Ok(());
                };
                let upper = spelled(&from, true);
                let to = if upper == from {
                    from.to_lowercase()
                } else {
                    upper
                };
                if from == to || self.taken(d, &to, &from) {
                    return Ok(());
                }
                move_file(&self.w, d, &from, &to);
                self.renamed(d, &to);
            }
            Op::Swap(d, a, b) => {
                let d = d % count;
                let (Some(a), Some(b)) = (self.picked(d, a), self.picked(d, b)) else {
                    return Ok(());
                };
                // Notes a cut round brought have no base yet: swapped, they read as
                // rewritten.
                if a == b || self.cut.contains(&d) {
                    return Ok(());
                }
                self.carries(d, &a, &b);
                self.carries(d, &b, &a);
                move_file(&self.w, d, &a, "aside.md");
                move_file(&self.w, d, &b, &a);
                move_file(&self.w, d, "aside.md", &b);
                self.renamed(d, &a);
                self.renamed(d, &b);
            }
            Op::Delete(d, pick) => {
                let d = d % count;
                let Some(path) = self.picked(d, pick) else {
                    return Ok(());
                };
                let text = self.w.read(d, &path);
                self.deleted.extend(text.lines().map(str::to_owned));
                self.delete(d, &path);
            }
            Op::Paste(d, into, from) => {
                let d = d % count;
                let (Some(into), Some(from)) = (self.picked(d, into), self.picked(d, from)) else {
                    return Ok(());
                };
                // Into a note that can be told again: one with a mark.
                if into == from || marks(&self.w.read(d, &into)).is_empty() {
                    return Ok(());
                }
                let (kept, moved) = (self.w.read(d, &into), self.w.read(d, &from));
                let both = format!("{kept}{moved}");
                let all: Vec<usize> = marks(&both).into_iter().collect();
                for (at, a) in all.iter().enumerate() {
                    self.joined.extend(all[at + 1..].iter().map(|b| (*a, *b)));
                }
                self.pasted.extend(marks(&moved));
                self.w.write(d, &into, &both);
                self.delete(d, &from);
            }
            Op::Template(d, name, own, after) => {
                let d = d % count;
                let path = NAMES[name].to_owned();
                if self.held(d, &path) {
                    return Ok(());
                }
                let used = self
                    .files(d)
                    .into_iter()
                    .find(|at| self.w.read(d, at).starts_with(PLAN));
                if let Some(used) = used.filter(|_| after) {
                    let text = self.w.read(d, &used);
                    self.deleted.extend(text.lines().map(str::to_owned));
                    self.delete(d, &used);
                }
                self.make(d, path, PLAN, usize::from(own));
            }
            Op::Aside(d, pick, name) => {
                let d = d % count;
                let Some(from) = self.picked(d, pick) else {
                    return Ok(());
                };
                let to = NAMES[name].to_owned();
                if self.taken(d, &to, "") || self.gone.contains(&(d, delu_sync::fold(&from))) {
                    return Ok(());
                }
                self.carries(d, &from, &to);
                move_file(&self.w, d, &from, &to);
                self.renamed(d, &to);
                self.aside.insert((d, self.born.len()));
                self.make(d, from, "", 6);
            }
            Op::Round(d) => {
                let d = d % count;
                let round = self.w.round(d);
                prop_assert!(round.is_ok(), "device {d}: {round:?}");
                self.synced(d);
            }
            Op::Together(a, b) => {
                let (a, b) = (a % count, b % count);
                if a == b {
                    return Ok(());
                }
                let key = format!("state/{}", self.w.vault_id);
                let cursor = self.w.saved_state(b)["cursor"].clone();
                let since = self.w.last_seq();
                let first = self.w.round(a);
                prop_assert!(first.is_ok(), "device {a}: {first:?}");
                let rows: Vec<_> = self.w.rows_after(since).iter().map(|(_, id)| *id).collect();
                let sent = rows.len();
                self.w.h.server.lock().unwrap().hidden_rows.extend(rows);
                let second = self.w.round(b);
                self.w.h.server.lock().unwrap().hidden_rows.clear();
                // A device that sends nothing of its own would read past the first one's change
                // and never ask again, which no server does: it reads from where it was.
                if self.w.rows_after(since).len() == sent {
                    let mut state = self.w.saved_state(b);
                    state["cursor"] = cursor;
                    let bytes = serde_json::to_vec(&state).expect("state encodes");
                    let put = self.w.devices[b].state.put(&key, &bytes);
                    futures::executor::block_on(put).expect("state saves");
                }
                prop_assert!(second.is_ok(), "device {b}: {second:?}");
                self.synced(a);
                self.synced(b);
            }
            Op::Cut(d, step, stops) => {
                let fuse = Fuse::after(step, stops);
                let _ = cut_round(&mut self.w, d % count, &fuse, None);
                if fuse.blown.load(Ordering::SeqCst) {
                    self.was_cut(d % count);
                }
            }
            Op::Refused(d, nth) => {
                let fuse = Fuse::after(nth, false);
                let rest = Fuse::after(usize::MAX, false);
                let _ = faulty_round(&mut self.w, d % count, &fuse, &rest, None);
                if fuse.blown.load(Ordering::SeqCst) {
                    self.was_cut(d % count);
                }
            }
        }
        Ok(())
    }

    /// The names, unnumbered, that lead to the note with mark `n`.
    fn names_of(&self, n: usize) -> BTreeSet<String> {
        let mut names: BTreeSet<String> =
            self.born[n].iter().map(|path| unnumbered(path)).collect();
        let mut had = 0;
        while had != names.len() {
            had = names.len();
            for (from, to) in &self.carried {
                if names.contains(from) || names.contains(to) {
                    names.extend([from.clone(), to.clone()]);
                }
            }
        }
        names
    }

    fn settled(&mut self) -> Result<(), TestCaseError> {
        let count = self.w.devices.len();
        for _ in 0..6 {
            let sent = self.w.last_seq();
            for d in 0..count {
                let round = self.w.round(d);
                prop_assert!(round.is_ok(), "device {d}: {round:?}");
            }
            if self.w.last_seq() == sent {
                break;
            }
        }
        let sent = self.w.last_seq();
        let files = self.files(0);
        let all = self.w.all_of(0);
        for d in 0..count {
            let round = self.w.round(d);
            prop_assert!(round.is_ok(), "device {d}: {round:?}");
            prop_assert_eq!(self.w.last_seq(), sent, "device {} still sends", d);
            prop_assert_eq!(&self.files(d), &files, "device {}", d);
            prop_assert_eq!(&self.w.all_of(d), &all, "device {}", d);
            let state = self.w.saved_state(d);
            let list = state["snapshot"].as_object().expect("a list");
            let names: BTreeSet<String> = list.keys().map(|path| delu_sync::fold(path)).collect();
            prop_assert_eq!(names.len(), list.len(), "one name twice: {:?}", list.keys());
            let ids: Vec<&str> = list
                .values()
                .filter_map(|entry| entry["n"].as_array())
                .flatten()
                .filter_map(|id| id.as_str())
                .collect();
            let once: BTreeSet<&&str> = ids.iter().collect();
            prop_assert_eq!(once.len(), ids.len(), "one id twice: {:?}", list);
        }
        for path in &files {
            // One file's notes hang together: each was given a path another had, or a person
            // put them in one file. The one that links two may since be deleted.
            let mut apart = marks(&self.w.read(0, path));
            let mut unseen: BTreeSet<usize> = (0..self.born.len()).collect();
            let mut reached: Vec<usize> = apart.pop_first().into_iter().collect();
            unseen.retain(|b| !reached.contains(b));
            while let Some(a) = reached.pop() {
                unseen.retain(|&b| {
                    let pair = (a.min(b), a.max(b));
                    // Sync numbers a note on its own, and another can then be made at that name.
                    let near = !self.names_of(a).is_disjoint(&self.names_of(b))
                        || self.joined.contains(&pair);
                    reached.extend(near.then_some(b));
                    !near
                });
            }
            apart.retain(|b| unseen.contains(b));
            prop_assert!(
                apart.is_empty(),
                "{path} holds the notes {apart:?} beside others: {}",
                self.w.read(0, path)
            );
        }
        for path in &files {
            // A number only where two notes were given the name without it.
            let name = unnumbered(path);
            prop_assert!(
                name == delu_sync::fold(path)
                    || self.wanted.contains_key(&delu_sync::fold(path))
                    || self.wanted.get(&name).is_some_and(|times| *times > 1),
                "{path} is numbered: {files:?}"
            );
        }
        for (mark, born) in self.born.iter().enumerate() {
            if self.renamed.contains(&mark)
                || self.pasted.contains(&mark)
                || self.replaced.contains(&mark)
            {
                continue;
            }
            let at: Vec<&String> = files
                .iter()
                .filter(|path| marks(&self.w.read(0, path)).contains(&mark))
                .collect();
            // Its own name, numbered or not.
            let own = |path: &&String| born.iter().any(|n| unnumbered(n) == unnumbered(path));
            // Another note given its name may be one with it, and renamed (rule 4).
            let shared = born
                .iter()
                .any(|name| self.wanted[&delu_sync::fold(name)] > 1);
            prop_assert!(
                shared || at.is_empty() || at.iter().any(own),
                "note {mark} left {born:?}: {at:?}"
            );
        }
        for line in &self.written {
            prop_assert!(
                // A clash of one paragraph puts its markers on a line, before it or after. Each
                // line ends in its own number, so none is part of another.
                all.contains(line) || self.deleted.iter().any(|gone| gone.contains(line)),
                "lost: {line}: {files:?} {all}"
            );
        }
        Ok(())
    }
}

fn config() -> ProptestConfig {
    let mut config = ProptestConfig::default();
    if std::env::var_os("PROPTEST_CASES").is_none() {
        config.cases = 64;
    }
    config.failure_persistence = Some(Box::new(FileFailurePersistence::Direct(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/engine_harness/follow_note.proptest-regressions"
    ))));
    config
}

/// `ops` on `devices` that have synced, `folding` of them on a disk that folds names.
fn replay(devices: usize, folding: usize, ops: &[Op]) -> Result<(), TestCaseError> {
    let mut w = world(devices, folding.min(devices));
    w.ballast();
    for device in (0..devices).chain(0..devices) {
        prop_assert!(w.round(device).is_ok());
    }
    let mut run = Run {
        w,
        born: Vec::new(),
        unsent: BTreeMap::new(),
        written: Vec::new(),
        deleted: BTreeSet::new(),
        gone: BTreeSet::new(),
        joined: BTreeSet::new(),
        pasted: BTreeSet::new(),
        aside: BTreeSet::new(),
        replaced: BTreeSet::new(),
        renamed: BTreeSet::new(),
        wanted: BTreeMap::new(),
        carried: Vec::new(),
        cut: BTreeSet::new(),
        lines: 0,
    };
    // The notes the world starts with get a line of their own too, so that what joins them is
    // seen.
    for path in run.files(0) {
        let text = run.w.read(0, &path);
        run.make(0, path, &text, 1);
    }
    for device in (0..devices).chain(0..devices) {
        prop_assert!(run.w.round(device).is_ok());
        run.synced(device);
    }
    for op in ops {
        run.step(op)?;
    }
    run.settled()
}

proptest! {
    #![proptest_config(config())]

    #[test]
    fn every_edit_goes_with_its_own_note(
        devices in 3..=4usize,
        folding in 0..=4usize,
        ops in proptest::collection::vec(op(), 1..40),
    ) {
        replay(devices, folding, &ops)?;
    }
}

/// Runs that failed once, kept as steps: a saved seed means another run when the steps change.
#[test]
#[rustfmt::skip]
fn the_runs_that_failed_once_hold() {
    use Op::{Aside, Capitals, Cut, Delete, Edit, New, Rename, Round, Swap, Together};
    let runs: [(usize, &[Op]); 5] = [
        (4, &[Rename(2, 3, 1, true), New(0, 0, false), New(1, 0, false), Round(2),
            New(0, 2, false), Round(0), New(0, 2, false), Round(3), Rename(0, 0, 1, false),
            New(3, 0, true), New(3, 1, false)]),
        (4, &[Delete(1, 1), Delete(3, 4), Delete(1, 5), New(1, 1, false), Delete(1, 2),
            New(1, 0, false), Delete(1, 2), Rename(0, 0, 0, false), Rename(2, 2, 0, false),
            Together(2, 3), Together(0, 1)]),
        (3, &[New(0, 1, true), New(0, 0, true), New(0, 3, false), New(0, 0, false), Round(0),
            Round(2), New(0, 0, true), Delete(2, 3), Rename(0, 3, 2, true), Edit(3, 2),
            New(2, 2, true)]),
        (4, &[New(3, 3, false), Round(3), Rename(2, 0, 0, false), Round(1), New(3, 4, true),
            Rename(1, 4, 4, true), Round(0), Delete(3, 1), Round(1), Together(2, 3),
            Edit(2, 5), Capitals(2, 3), Round(2), New(0, 0, false), Delete(2, 2)]),
        (3, &[Rename(0, 2, 2, false), Swap(1, 3, 4), Delete(0, 1), Round(2), Edit(3, 2),
            Swap(3, 2, 1), Together(3, 1), Aside(2, 7, 0), New(2, 2, false), Cut(2, 17, false),
            New(0, 0, false)]),
    ];
    for (devices, ops) in runs {
        replay(devices, 0, ops).unwrap_or_else(|e| panic!("{ops:?}: {e}"));
    }
}

fn delete(w: &World, device: usize, path: &str) {
    let at = VaultPath::new(path).expect("a path");
    futures::executor::block_on(w.devices[device].vault.remove(&at)).expect("deleted");
}

/// Two devices with `files`, written on the first and synced.
fn shared(files: &[(&str, &str)]) -> World {
    let mut w = world(2, 0);
    w.ballast();
    for (path, text) in files {
        w.write(0, path, text);
    }
    for device in [0, 1, 0, 1] {
        w.round(device).expect("syncs");
    }
    w
}

fn sync_from(w: &mut World, first: usize) {
    for device in [first, 1 - first, first, 1 - first] {
        w.round(device).expect("syncs");
    }
}

#[test]
fn a_note_put_into_another_leaves_that_one_its_name() {
    let mut w = shared(&[("a.md", "a1\n\na2\n"), ("c.md", "c1\nc2\nc3\nc4\n")]);
    w.write(0, "a.md", "a1\n\na2\n\nc1\nc2\nc3\nc4\n");
    delete(&w, 0, "c.md");
    w.write(1, "a.md", "phone\n\na1\n\na2\n");
    sync_from(&mut w, 1);
    for device in 0..2 {
        assert!(w.devices[device].vault.get_string("a (2).md").is_none());
        let a = w.read(device, "a.md");
        assert!(a.contains("phone") && a.contains("c4"), "{a}");
    }
}

const TEMPLATE: &str = "## Done\n## Doing\n## Blocked\n## Asks\n## News\n## Next\n";

#[test]
fn a_note_from_a_template_is_not_the_deleted_one() {
    let used = format!("{TEMPLATE}did x\n");
    let mut w = shared(&[("s25.md", &used)]);
    delete(&w, 0, "s25.md");
    w.write(0, "s26.md", TEMPLATE);
    w.write(1, "s25.md", &format!("{used}phone\n"));
    sync_from(&mut w, 1);
    for device in 0..2 {
        let kept = w.devices[device].vault.get_string("s25.md");
        assert!(
            kept.is_some_and(|text| text.contains("phone")),
            "device {device}"
        );
        assert_eq!(w.read(device, "s26.md"), TEMPLATE, "device {device}");
    }
}

const NOTE: &str = "alpha\n\nbeta\n\ngamma\n";
const MORE: &str = "alpha\n\nbeta\n\ngamma\n\nmore\n";

fn rename(vault: &MemoryVault, from: &str, to: &str) {
    let name = |name| VaultPath::new(name).expect("a path");
    // Also while a round runs, where no other executor may start.
    let renamed = futures::FutureExt::now_or_never(vault.rename(&name(from), &name(to)));
    renamed.expect("in memory").expect("renamed");
}

/// Every device's notes, by path, but the ones nothing happens to.
fn notes(w: &World) -> Vec<(String, String)> {
    let of = |device: usize| -> Vec<(String, String)> {
        files_in(&w.devices[device].vault)
            .into_iter()
            .filter(|path| !path.starts_with(".delu/") && !path.starts_with("still"))
            // The notes every world starts with.
            .filter(|path| !["dir/second.md", "dir/trial.md", "z.md"].contains(&path.as_str()))
            .map(|path| (path.clone(), w.read(device, &path)))
            .collect()
    };
    let first = of(0);
    for device in 1..w.devices.len() {
        assert_eq!(of(device), first, "device {device}");
    }
    first
}

fn held(files: &[(&str, &str)]) -> Vec<(String, String)> {
    files
        .iter()
        .map(|&(path, text)| (path.to_owned(), text.to_owned()))
        .collect()
}

#[test]
fn a_note_written_at_the_name_of_one_moved_aside_is_new() {
    let mut w = shared(&[("a.md", NOTE)]);
    rename(&w.devices[0].vault, "a.md", "b.md");
    w.write(0, "a.md", "new\n");
    w.write(1, "a.md", MORE);
    sync_from(&mut w, 0);
    assert_eq!(notes(&w), held(&[("a.md", "new\n"), ("b.md", MORE)]));
}

#[test]
fn a_note_that_just_arrived_is_followed_when_renamed() {
    let mut w = shared(&[]);
    w.write(0, "a.md", NOTE);
    w.round(0).expect("sends");
    w.round(1).expect("takes");
    rename(&w.devices[1].vault, "a.md", "b.md");
    w.write(0, "a.md", MORE);
    sync_from(&mut w, 0);
    assert_eq!(notes(&w), held(&[("b.md", MORE)]));
}

#[test]
fn a_note_just_sent_for_the_first_time_is_followed_when_renamed() {
    let mut w = shared(&[]);
    w.write(0, "a.md", NOTE);
    w.round(0).expect("sends");
    w.round(1).expect("takes");
    rename(&w.devices[0].vault, "a.md", "b.md");
    w.write(1, "a.md", MORE);
    sync_from(&mut w, 1);
    assert_eq!(notes(&w), held(&[("b.md", MORE)]));
}

#[test]
fn a_host_id_that_changes_in_place_changes_nothing() {
    let mut w = shared(&[("a.md", NOTE)]);
    let was = w.devices[0].vault.numbers()["a.md"].clone();
    let history = &w.devices[0].history;
    history
        .renamed_ids
        .lock()
        .unwrap()
        .insert(was, "another".to_owned());
    w.write(0, "a.md", MORE);
    sync_from(&mut w, 0);
    assert_eq!(notes(&w), held(&[("a.md", MORE)]));
    // The new id is the one a rename is told by now.
    rename(&w.devices[0].vault, "a.md", "b.md");
    w.write(1, "a.md", "first\n\nalpha\n\nbeta\n\ngamma\n\nmore\n");
    sync_from(&mut w, 0);
    assert_eq!(
        notes(&w),
        held(&[("b.md", "first\n\nalpha\n\nbeta\n\ngamma\n\nmore\n")])
    );
}

#[test]
fn a_rename_between_the_scan_and_the_answer_waits() {
    for swap in [false, true] {
        let mut w = shared(&[("a.md", NOTE), ("c.md", "see\n")]);
        w.write(0, "d.md", "something to tell\n");
        let vault = w.devices[0].vault.clone();
        *w.devices[0].history.meanwhile.lock().unwrap() = Some(Box::new(move || {
            if swap {
                rename(&vault, "a.md", "aside.md");
                rename(&vault, "c.md", "a.md");
                rename(&vault, "aside.md", "c.md");
            } else {
                rename(&vault, "a.md", "b.md");
            }
        }));
        sync_from(&mut w, 0);
        let expected: &[(&str, &str)] = if swap {
            &[
                ("a.md", "see\n"),
                ("c.md", NOTE),
                ("d.md", "something to tell\n"),
            ]
        } else {
            &[
                ("b.md", NOTE),
                ("c.md", "see\n"),
                ("d.md", "something to tell\n"),
            ]
        };
        assert_eq!(notes(&w), held(expected), "swap: {swap}");
    }
}

/// A library lists the notes of a folder it ignores without looking whether they are there.
/// Such a name is no move: the delete goes out, and the rounds go on.
#[test]
fn a_name_the_host_has_and_the_disk_does_not_is_not_a_move() {
    let mut w = shared(&[("drafts/a.md", NOTE), ("c.md", "see\n")]);
    let said = w.devices[0].vault.numbers();
    *w.devices[0].history.answers.lock().unwrap() = Some(said);
    delete(&w, 0, "drafts/a.md");
    w.round(0).expect("the round succeeds");
    w.write(0, "d.md", "something to tell\n");
    sync_from(&mut w, 0);
    let expected = [("c.md", "see\n"), ("d.md", "something to tell\n")];
    assert_eq!(notes(&w), held(&expected));
}

/// The host names a note by a spelling it no longer has, or by a name the walk skips: each
/// round succeeds.
#[test]
fn a_stale_name_from_the_host_never_stops_the_rounds() {
    for stale in ["a.md", "a\u{1}.md"] {
        let mut w = shared(&[("a.md", NOTE), ("c.md", "see\n")]);
        let mut said = w.devices[0].vault.numbers();
        let id = said.remove("a.md").expect("numbered");
        said.insert(stale.to_owned(), id);
        rename(&w.devices[0].vault, "a.md", "A.md");
        *w.devices[0].history.answers.lock().unwrap() = Some(said);
        for round in 0..2 {
            w.round(0)
                .unwrap_or_else(|e| panic!("{stale:?}, round {round}: {e}"));
        }
        w.round(1).expect("reads");
        let there = w.all_of(1);
        assert!(there.contains(NOTE), "{stale:?}: {there:?}");
    }
}

#[test]
fn a_host_that_does_not_know_goes_by_path() {
    let mut w = shared(&[("a.md", NOTE)]);
    for device in &mut w.devices {
        device.history.numbers = None;
        device.history.unknowing = true;
    }
    rename(&w.devices[0].vault, "a.md", "b.md");
    w.write(1, "a.md", MORE);
    sync_from(&mut w, 0);
    assert_eq!(notes(&w), held(&[("a.md", MORE), ("b.md", NOTE)]));
}

/// Git or iCloud brought the rename too.
#[test]
fn a_file_that_came_another_way_is_their_note() {
    for renamer_last in [false, true] {
        let mut w = shared(&[("a.md", NOTE)]);
        rename(&w.devices[0].vault, "a.md", "b.md");
        rename(&w.devices[1].vault, "a.md", "b.md");
        sync_from(&mut w, usize::from(renamer_last));
        assert_eq!(notes(&w), held(&[("b.md", NOTE)]), "{renamer_last}");
    }
}

#[test]
fn a_round_with_no_change_does_not_ask() {
    let mut w = shared(&[("a.md", NOTE)]);
    let asked = |w: &World| *w.devices[0].history.asked.lock().unwrap();
    let was = asked(&w);
    w.round(0).expect("syncs");
    assert_eq!(asked(&w), was);
    w.write(0, "a.md", MORE);
    w.round(0).expect("syncs");
    assert!(asked(&w) > was);
}
