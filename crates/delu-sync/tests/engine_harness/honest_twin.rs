//! With an honest server a new history changes nothing but who can read:
//! the same run, once with removals and once where the device removed only
//! stops, ends in the same files on every device left, unless a device says
//! notes may have come back: one that was behind a summary from the removed
//! device keeps both texts (§7.2 "Has seen").
//!
//! `TWIN_FIRST` and `TWIN_CASES` run other seeds.

use std::collections::{BTreeMap, BTreeSet};

use delu_annot::{Anchor, Annotation, Author, Event, to_jsonl};

use super::*;

const DEVICES: usize = 4;
const NOTES: usize = 4;
const STEPS: usize = 40;

/// Every file of every device left, by device.
type Ends = Vec<(usize, BTreeMap<String, Vec<u8>>)>;

/// How often the cases reached what they are for.
#[derive(Debug, Default)]
struct Reached {
    removals: usize,
    added: usize,
    /// Edits, deletions and moves a device had not sent when the key changed.
    offline: usize,
    deletions: usize,
    moves: usize,
    comments: usize,
    pictures: usize,
    clashes: usize,
    /// Devices that ended other than the twin's, and said so.
    kept_both: usize,
    /// Of those, devices where a deleted note stayed deleted because the edit
    /// that stood against it in the twin is in a copy.
    deletion_stood: usize,
}

struct Case {
    w: World,
    state: u64,
    /// The twin: a removal stops the device and nothing else.
    twin: bool,
    here: Vec<usize>,
    /// Devices with something typed, deleted or moved and not yet sent.
    unsent: Vec<bool>,
    removals: usize,
    words: usize,
    log: Vec<String>,
    /// A device said that notes may have come back.
    said: bool,
    /// Devices that sent a summary.
    summarised: BTreeSet<usize>,
    /// Whether one of those was removed after it did.
    removed_summary: bool,
    /// Notes and pictures a person deleted or moved away, and the words in
    /// the notes deleted.
    deleted: BTreeSet<String>,
    /// The notes moved, by number.
    renamed: BTreeSet<usize>,
    /// Who moved which note and has not synced since.
    moved_unsent: BTreeSet<(usize, usize)>,
    /// The notes whose old name the device that moved it wrote anew before it synced.
    rewritten: BTreeSet<usize>,
}

impl Case {
    fn new(seed: u64, twin: bool) -> Self {
        let w = World::new(DEVICES);
        for n in 0..NOTES {
            w.write(
                0,
                &note(n),
                &format!("---\ntags: [t{n}]\n---\n# Note {n}\n\nfirst\n\nsecond\n\nthird\n"),
            );
            let tag = u8::try_from(n).expect("few notes");
            put(&w, 0, &picture(n), &[0x89, b'P', b'N', b'G', 0, tag]);
        }
        w.write(0, "stays.md", "stays\n");
        w.write(0, &comments(0), &comment("seed", 1));
        let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
        state ^= state >> 29;
        let mut case = Self {
            w,
            state,
            twin,
            here: (0..DEVICES).collect(),
            unsent: vec![false; DEVICES],
            removals: 0,
            words: 0,
            log: vec![format!("seed {seed}")],
            said: false,
            summarised: BTreeSet::new(),
            removed_summary: false,
            deleted: BTreeSet::new(),
            renamed: BTreeSet::new(),
            moved_unsent: BTreeSet::new(),
            rewritten: BTreeSet::new(),
        };
        case.settle();
        case
    }

    fn pick(&mut self, below: usize) -> usize {
        self.state ^= self.state << 13;
        self.state ^= self.state >> 7;
        self.state ^= self.state << 17;
        usize::try_from(self.state % below.max(1) as u64).unwrap_or(0)
    }

    fn there(&self, d: usize, path: &str) -> bool {
        files_in(&self.w.devices[d].vault).iter().any(|p| p == path)
    }

    fn summaries(&self) -> usize {
        self.w.h.server.lock().unwrap().summaries
    }

    fn round(&mut self, d: usize) {
        let before = self.summaries();
        let result = self
            .w
            .with(d, |e| futures::executor::block_on(e.sync_round()));
        if self.summaries() > before {
            self.summarised.insert(d);
        }
        self.said |= result.as_ref().is_ok_and(|report| report.came_back);
        if result.is_ok() {
            self.moved_unsent.retain(|(of, _)| *of != d);
        }
        assert!(
            !result.as_ref().is_ok_and(|report| report.nothing_read),
            "an honest server is never unreadable"
        );
        if let Err(error) = &result {
            self.log.push(format!("round {d}: {error:?}"));
            assert!(
                matches!(error, EngineError::MassDeletePaused { .. }),
                "{}",
                self.log.join("\n")
            );
        } else {
            self.unsent[d] = false;
        }
    }

    fn settle(&mut self) {
        for _ in 0..3 {
            for d in self.here.clone() {
                self.round(d);
            }
        }
    }

    /// One thing a person does on a device, or a device does with the server.
    #[allow(
        clippy::too_many_lines,
        reason = "one arm a thing a person or a device does"
    )]
    fn step(&mut self, reached: &mut Reached) {
        let choice = self.pick(24);
        let at = self.pick(self.here.len());
        let d = self.here[at];
        let n = self.pick(NOTES);
        let path = note(n);
        let text = self.there(d, &path).then(|| self.w.read(d, &path));
        self.words += 1;
        let word = format!("w{}q", self.words);
        let did = match choice {
            // A line typed at the end, or a note written again.
            0..=3 => {
                if text.is_none() && self.moved_unsent.contains(&(d, n)) {
                    self.rewritten.insert(n);
                }
                let text = text.unwrap_or_else(|| format!("# Note {n}\n"));
                self.w.write(d, &path, &format!("{text}\n{word}\n"));
                true
            }
            // A paragraph changed, which is what makes clashes.
            4 => text.is_some_and(|text| {
                self.w.write(d, &path, &text.replacen("second", &word, 1));
                true
            }),
            // A paragraph taken out.
            5 => text.is_some_and(|text| {
                self.w.write(d, &path, &text.replacen("third\n", "", 1));
                true
            }),
            6 => {
                let gone = text.is_some();
                if gone {
                    let held = self.w.read(d, &path);
                    self.deleted.extend(typed(held.as_bytes()));
                    self.deleted.insert(path.clone());
                    remove(&self.w.devices[d].vault, &path);
                    reached.deletions += 1;
                }
                gone
            }
            // A note moved, never onto one that is there: that would be the
            // person writing over it.
            7 if self.there(d, &format!("moved/{n}.md")) => false,
            7 => text.is_some_and(|text| {
                self.renamed.insert(n);
                self.moved_unsent.insert((d, n));
                self.deleted.insert(path.clone());
                remove(&self.w.devices[d].vault, &path);
                self.w.write(d, &format!("moved/{n}.md"), &text);
                reached.moves += 1;
                true
            }),
            8 | 9 => {
                let log = comments(n);
                let held = if self.there(d, &log) {
                    self.w.read(d, &log)
                } else {
                    String::new()
                };
                let line = comment(&word, i64::try_from(self.words).unwrap_or(0));
                self.w.write(d, &log, &format!("{held}{line}"));
                reached.comments += 1;
                true
            }
            10 => {
                put(
                    &self.w,
                    d,
                    &picture(n),
                    &[&[0x89, b'P', b'N', b'G', 0][..], word.as_bytes()].concat(),
                );
                reached.pictures += 1;
                true
            }
            11 => {
                let gone = self.there(d, &picture(n));
                if gone {
                    self.deleted.insert(picture(n));
                    remove(&self.w.devices[d].vault, &picture(n));
                }
                gone
            }
            12..=20 => {
                self.log.push(format!("{d} syncs"));
                self.round(d);
                false
            }
            21 | 22 => {
                self.removal(d, reached);
                false
            }
            _ => {
                if self.unsent.len() < DEVICES + 2 {
                    self.round(d);
                    let new = self.w.add(d);
                    self.log.push(format!("{d} adds {new}"));
                    self.here.push(new);
                    self.unsent.push(false);
                    reached.added += 1;
                    self.round(new);
                }
                false
            }
        };
        if did {
            self.unsent[d] = true;
            self.log.push(format!("{d} does {choice} on {n} ({word})"));
        }
    }

    fn removal(&mut self, by: usize, reached: &mut Reached) {
        if self.here.len() < 3 || self.removals == 2 {
            return;
        }
        let others: Vec<usize> = self.here.iter().copied().filter(|d| *d != by).collect();
        let at = self.pick(others.len());
        let gone = others[at];
        // The app syncs, then removes.
        let sent = self.summaries();
        let before = self
            .w
            .with(by, |e| futures::executor::block_on(e.sync_round()));
        self.said |= before.as_ref().is_ok_and(|report| report.came_back);
        if self.summaries() > sent {
            self.summarised.insert(by);
        }
        if before.is_err() {
            return;
        }
        self.unsent[by] = false;
        self.removed_summary |= self.summarised.contains(&gone);
        self.log.push(format!("{by} removes {gone}"));
        self.here.retain(|d| *d != gone);
        self.removals += 1;
        reached.removals += 1;
        reached.offline += self.here.iter().filter(|d| self.unsent[**d]).count();
        if !self.twin {
            let gone = self.w.removed(gone);
            let sent = self.summaries();
            self.w
                .with(by, |e| {
                    futures::executor::block_on(e.remove_devices(&[gone]))
                })
                .unwrap_or_else(|e| panic!("{e:?}\n{}", self.log.join("\n")));
            // The root of the new history.
            if self.summaries() > sent {
                self.summarised.insert(by);
            }
        }
    }

    /// Every file of every device left, after all have synced.
    fn end(&mut self) -> Ends {
        self.settle();
        self.here
            .clone()
            .into_iter()
            .map(|d| {
                let vault = &self.w.devices[d].vault;
                let files = files_in(vault)
                    .into_iter()
                    .map(|path| {
                        let bytes = super::super::read(vault, &path).expect("a file");
                        (path, bytes)
                    })
                    .collect();
                (d, files)
            })
            .collect()
    }
}

/// How one run ended.
struct Run {
    ends: Ends,
    log: Vec<String>,
    said: bool,
    removed_summary: bool,
    deleted: BTreeSet<String>,
    renamed: BTreeSet<usize>,
    rewritten: BTreeSet<usize>,
}

fn run(seed: u64, twin: bool, reached: &mut Reached) -> Run {
    let mut case = Case::new(seed, twin);
    for _ in 0..STEPS {
        case.step(reached);
    }
    Run {
        ends: case.end(),
        log: case.log,
        said: case.said,
        removed_summary: case.removed_summary,
        deleted: case.deleted,
        renamed: case.renamed,
        rewritten: case.rewritten,
    }
}

/// The words people typed, and the comments they made, that these bytes hold.
fn typed(bytes: &[u8]) -> BTreeSet<String> {
    // Looked for anywhere: a merge may join a line to the one after it.
    String::from_utf8_lossy(bytes)
        .split('w')
        .skip(1)
        .filter_map(|rest| {
            let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
            (digits > 0 && rest[digits..].starts_with('q'))
                .then(|| format!("w{}q", &rest[..digits]))
        })
        .collect()
}

/// Whether the two differ only by old names of notes renamed in this run. With no removal a
/// rename is told by the note's id, and an edit made elsewhere follows it to the new name.
/// After a removal the history was not seen, files are matched by path, and that edit stays
/// under the old name. So the old name is accepted beside the new one, with every word typed
/// still there and no word that the twin's note does not have, and no other file differing.
fn only_old_names(
    ours: &BTreeMap<String, Vec<u8>>,
    theirs: &BTreeMap<String, Vec<u8>>,
    renamed: &BTreeSet<usize>,
) -> bool {
    let (mut ours, mut theirs) = (ours.clone(), theirs.clone());
    for n in renamed {
        let (old, new) = (note(*n), format!("moved/{n}.md"));
        if theirs.contains_key(&old) {
            continue;
        }
        let (Some(kept), Some(moved), Some(there)) =
            (ours.get(&old), ours.get(&new), theirs.get(&new))
        else {
            continue;
        };
        let (kept, mut here, there) = (typed(kept), typed(moved), typed(there));
        if !kept.is_subset(&there) {
            continue;
        }
        here.extend(kept);
        if !there.is_subset(&here) {
            continue;
        }
        ours.remove(&old);
        ours.remove(&new);
        theirs.remove(&new);
    }
    ours == theirs
}

/// The two without the files of the notes in `rewritten`, when every word typed into them on one
/// side is on the other. Sync sees files only: a note moved aside and written anew under its old
/// name before the device synced reads as that note rewritten, where ids tell it, and not where
/// a removal left only paths. Both keep every word, under different names.
fn without_rewritten(
    ours: &BTreeMap<String, Vec<u8>>,
    theirs: &BTreeMap<String, Vec<u8>>,
    rewritten: &BTreeSet<usize>,
) -> (BTreeMap<String, Vec<u8>>, BTreeMap<String, Vec<u8>>) {
    let (mut ours, mut theirs) = (ours.clone(), theirs.clone());
    for n in rewritten {
        let of_it = |path: &String| {
            *path == note(*n)
                || *path == format!("moved/{n}.md")
                || path.starts_with(&format!("moved/{n} ("))
        };
        let words = |files: &BTreeMap<String, Vec<u8>>| -> BTreeSet<String> {
            files
                .iter()
                .filter(|(path, _)| of_it(path))
                .flat_map(|(_, bytes)| typed(bytes))
                .collect()
        };
        if words(&ours) == words(&theirs) {
            ours.retain(|path, _| !of_it(path));
            theirs.retain(|path, _| !of_it(path));
        }
    }
    (ours, theirs)
}

/// What a device that kept both texts may hold besides what its twin holds:
/// more files and more text, and nothing less.
fn nothing_less(
    ours: &BTreeMap<String, Vec<u8>>,
    theirs: &BTreeMap<String, Vec<u8>>,
    deleted: &BTreeSet<String>,
) -> Result<(), String> {
    let held: BTreeSet<String> = ours.values().flat_map(|bytes| typed(bytes)).collect();
    for (path, bytes) in theirs {
        // One run may merge what the other keeps in a copy. What the copy says
        // is looked for below, wherever it stands.
        let copy = path.contains(" (conflict ");
        if !ours.contains_key(path) && !copy && !deleted.contains(path) {
            return Err(format!("{path} is gone"));
        }
        if path.starts_with("assets/") && !ours.values().any(|b| b == bytes) {
            return Err(format!("the picture {path} was replaced"));
        }
        for word in typed(bytes) {
            // A deletion that a text kept beside it no longer stands against
            // takes what the person who deleted saw.
            if !held.contains(&word) && !deleted.contains(&word) {
                return Err(format!("{word} of {path} is missing"));
            }
        }
    }
    Ok(())
}

#[test]
fn a_new_history_ends_as_stopping_the_device_would() {
    let read = |name: &str| std::env::var(name).ok().and_then(|v| v.parse::<u64>().ok());
    let first = read("TWIN_FIRST").unwrap_or(0);
    let cases = read("TWIN_CASES").unwrap_or(24);
    let mut reached = Reached::default();
    // In 4493 a removed note came back, to be moved a second time. In 5590 a
    // picture is deleted on one device and its newer version kept as a copy. In
    // 7717 a note is moved away beside a copy, and in 8453 only the twin needs
    // a copy.
    for seed in (first..first + cases).chain([4_493, 5_590, 7_717, 8_453]) {
        let removed = run(seed, false, &mut reached);
        let stopped = run(seed, true, &mut Reached::default());
        let log = removed.log.join("\n");
        if seed == 19 {
            // The story `without_rewritten` is for, as it ends today: note 3 was moved aside
            // and a new one written at its name. By id that is the old note rewritten.
            assert!(removed.rewritten.contains(&3), "{log}");
            for ((_, files), (_, expected)) in removed.ends.iter().zip(&stopped.ends) {
                assert!(files.contains_key(&note(3)), "{log}");
                assert!(!expected.contains_key(&note(3)), "{log}");
                assert!(expected.contains_key("moved/3 (2).md"), "{log}");
            }
        }
        assert_eq!(removed.ends.len(), stopped.ends.len(), "{log}");
        for ((d, files), (e, expected)) in removed.ends.iter().zip(&stopped.ends) {
            assert_eq!(d, e);
            let (ours, theirs) = without_rewritten(files, expected, &removed.rewritten);
            if ours != theirs && !only_old_names(&ours, &theirs, &removed.renamed) {
                // A removed device's summary that does not hold what a device
                // had counts for nothing: that device keeps both, and says so.
                assert!(removed.removed_summary, "device {d}\n{log}");
                assert!(removed.said, "device {d}\n{log}");
                if let Err(why) = nothing_less(files, expected, &removed.deleted) {
                    panic!("device {d}: {why}\n{log}");
                }
                reached.kept_both += 1;
                reached.deletion_stood +=
                    usize::from(expected.keys().any(|p| !files.contains_key(p)));
            }
            if files
                .values()
                .any(|b| b.windows(10).any(|w| w == b"delu-clash"))
            {
                reached.clashes += 1;
            }
        }
    }
    println!("{cases} cases: {reached:?}");
    // What it is for has to be reached, or it shows nothing.
    if cases >= 24 {
        assert!(
            reached.removals > 0
                && reached.added > 0
                && reached.offline > 0
                && reached.deletions > 0
                && reached.moves > 0
                && reached.comments > 0
                && reached.pictures > 0
                && reached.clashes > 0,
            "{reached:?}"
        );
    }
}

fn note(n: usize) -> String {
    format!("note{n}.md")
}

fn picture(n: usize) -> String {
    format!("assets/p{n}.png")
}

fn comments(n: usize) -> String {
    format!(".delu/annotations/n{n}.jsonl")
}

fn put(w: &World, device: usize, path: &str, bytes: &[u8]) {
    seed(&w.devices[device].vault, path, bytes);
}

/// One line of a comment log.
pub(super) fn comment(id: &str, at: i64) -> String {
    let annotation = Annotation::new(
        id,
        "n",
        delu_annot::Kind::Comment,
        Author::User,
        Anchor::from_range("hello world", 0, 5),
        at,
    );
    to_jsonl(&[Event::Created {
        event_id: format!("ev-{id}").into(),
        at,
        annotation,
    }])
    .expect("serialise")
}
