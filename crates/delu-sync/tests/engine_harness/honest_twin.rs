//! With an honest server a new history changes nothing but who can read:
//! the same run, once with removals and once where the device removed only
//! stops, ends in the same files on every device left (§7.2 "Has seen").
//!
//! `TWIN_FIRST` and `TWIN_CASES` run other seeds.

use std::collections::BTreeMap;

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

    fn round(&mut self, d: usize) {
        let result = self.w.round(d);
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
                    remove(&self.w.devices[d].vault, &path);
                    reached.deletions += 1;
                }
                gone
            }
            // A note moved.
            7 => text.is_some_and(|text| {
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
        let before = self.w.round(by);
        if before.is_err() {
            return;
        }
        self.unsent[by] = false;
        self.log.push(format!("{by} removes {gone}"));
        self.here.retain(|d| *d != gone);
        self.removals += 1;
        reached.removals += 1;
        reached.offline += self.here.iter().filter(|d| self.unsent[**d]).count();
        if !self.twin {
            let gone = self.w.removed(gone);
            self.w
                .with(by, |e| {
                    futures::executor::block_on(e.remove_devices(&[gone]))
                })
                .unwrap_or_else(|e| panic!("{e:?}\n{}", self.log.join("\n")));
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

fn run(seed: u64, twin: bool, reached: &mut Reached) -> (Ends, Vec<String>) {
    let mut case = Case::new(seed, twin);
    for _ in 0..STEPS {
        case.step(reached);
    }
    (case.end(), case.log)
}

#[test]
fn a_new_history_ends_as_stopping_the_device_would() {
    let read = |name: &str| std::env::var(name).ok().and_then(|v| v.parse::<u64>().ok());
    let first = read("TWIN_FIRST").unwrap_or(0);
    let cases = read("TWIN_CASES").unwrap_or(24);
    let mut reached = Reached::default();
    for seed in first..first + cases {
        let (removed, log) = run(seed, false, &mut reached);
        let (stopped, _) = run(seed, true, &mut Reached::default());
        assert_eq!(removed.len(), stopped.len(), "{}", log.join("\n"));
        for ((d, files), (e, expected)) in removed.iter().zip(&stopped) {
            assert_eq!(d, e);
            assert_eq!(files, expected, "device {d}\n{}", log.join("\n"));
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
