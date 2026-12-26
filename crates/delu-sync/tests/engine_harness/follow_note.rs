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
/// Edits of one note on one device between two of its rounds: past that, a rename with them
/// would read as a new note ("The limit").
const EDITS: usize = 4;

#[derive(Debug, Clone)]
enum Op {
    New(usize, usize, bool),
    Edit(usize, usize),
    Rename(usize, usize, usize, bool),
    Capitals(usize, usize),
    Swap(usize, usize, usize),
    Delete(usize, usize),
    Round(usize),
    Together(usize, usize),
    Cut(usize, usize, bool),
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
        4 => d().prop_map(Op::Round),
        1 => (d(), d()).prop_map(|(a, b)| Op::Together(a, b)),
        2 => (d(), 0..24usize, any::<bool>()).prop_map(|(d, s, t)| Op::Cut(d, s, t)),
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

struct Run {
    w: World,
    /// The paths each note has had. A device that knows neither of two notes at exactly one
    /// path joins them (rule 4), whether made there or renamed there.
    born: Vec<BTreeSet<String>>,
    unsent: BTreeMap<usize, usize>,
    written: Vec<String>,
    /// Lines of a file a person deleted.
    deleted: BTreeSet<String>,
    /// Since a device's last round: names it deleted, and its edits of each note.
    gone: BTreeSet<(usize, String)>,
    edits: BTreeMap<(usize, usize), usize>,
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

    /// Whether the file at `path` was made here and has not been sent: it has no old text to
    /// be told by.
    fn fresh(&self, d: usize, path: &str) -> bool {
        marks(&self.w.read(d, path))
            .iter()
            .any(|mark| self.unsent.get(mark) == Some(&d))
    }

    fn renamed(&mut self, d: usize, from: &str, to: &str) {
        for mark in marks(&self.w.read(d, to)) {
            self.born[mark].insert(to.to_owned());
        }
        self.gone.insert((d, delu_sync::fold(from)));
    }

    fn synced(&mut self, d: usize) {
        self.unsent.retain(|_, maker| *maker != d);
        self.cut.remove(&d);
        self.gone.retain(|(at, _)| *at != d);
        self.edits.retain(|(at, _), _| *at != d);
    }

    // Reason: one arm for each thing a person or a device does.
    #[allow(clippy::too_many_lines)]
    fn step(&mut self, op: &Op) -> Result<(), TestCaseError> {
        let count = self.w.devices.len();
        match *op {
            Op::New(d, name, upper) => {
                let d = d % count;
                let path = spelled(NAMES[name], upper);
                let again = self.gone.contains(&(d, delu_sync::fold(&path)));
                if again
                    || self.files(d).contains(&path)
                    || self.w.devices[d].vault.get_string(&path).is_some()
                {
                    return Ok(());
                }
                let mark = self.born.len();
                let text: String = (0..6).map(|_| self.line(mark) + "\n").collect();
                self.w.write(d, &path, &text);
                self.born.push(BTreeSet::from([path]));
                self.unsent.insert(mark, d);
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
                let edits = self.edits.entry((d, mark)).or_default();
                if *edits == EDITS {
                    return Ok(());
                }
                *edits += 1;
                let line = self.line(mark);
                self.w.write(d, &path, &format!("{text}{line}\n"));
            }
            Op::Rename(d, pick, name, upper) => {
                let d = d % count;
                let Some(from) = self.picked(d, pick) else {
                    return Ok(());
                };
                let to = spelled(NAMES[name], upper);
                // A new note at the name a note has just left reads as that note rewritten.
                let again = self.fresh(d, &from) && self.gone.contains(&(d, delu_sync::fold(&to)));
                if from == to || self.taken(d, &to, &from) || again {
                    return Ok(());
                }
                move_file(&self.w, d, &from, &to);
                self.renamed(d, &from, &to);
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
                self.renamed(d, &from, &to);
            }
            Op::Swap(d, a, b) => {
                let d = d % count;
                let (Some(a), Some(b)) = (self.picked(d, a), self.picked(d, b)) else {
                    return Ok(());
                };
                // Notes a cut round brought have no base yet: swapped, they read as
                // rewritten.
                // Swapped with a new note, a note reads as rewritten too.
                if a == b || self.cut.contains(&d) || self.fresh(d, &a) != self.fresh(d, &b) {
                    return Ok(());
                }
                move_file(&self.w, d, &a, "aside.md");
                move_file(&self.w, d, &b, &a);
                move_file(&self.w, d, "aside.md", &b);
                self.renamed(d, &b, &a);
                self.renamed(d, &a, &b);
            }
            Op::Delete(d, pick) => {
                let d = d % count;
                let Some(path) = self.picked(d, pick) else {
                    return Ok(());
                };
                let text = self.w.read(d, &path);
                self.deleted.extend(text.lines().map(str::to_owned));
                let at = VaultPath::new(&path).expect("a path");
                futures::executor::block_on(self.w.devices[d].vault.remove(&at)).expect("deleted");
                self.gone.insert((d, delu_sync::fold(&path)));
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
                    self.cut.insert(d % count);
                }
            }
        }
        Ok(())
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
            let held: Vec<usize> = marks(&self.w.read(0, path)).into_iter().collect();
            for (at, a) in held.iter().enumerate() {
                for b in &held[at + 1..] {
                    prop_assert!(
                        !self.born[*a].is_disjoint(&self.born[*b]),
                        "{path} holds notes {a} and {b}: {}",
                        self.w.read(0, path)
                    );
                }
            }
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

proptest! {
    #![proptest_config(config())]

    #[test]
    fn every_edit_goes_with_its_own_note(
        devices in 3..=4usize,
        folding in 0..=4usize,
        ops in proptest::collection::vec(op(), 1..40),
    ) {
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
            edits: BTreeMap::new(),
            cut: BTreeSet::new(),
            lines: 0,
        };
        for op in &ops {
            run.step(op)?;
        }
        run.settled()?;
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
