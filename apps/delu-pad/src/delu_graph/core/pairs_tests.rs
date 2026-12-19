//! Random walks over three notes, on the real core: finds, picks and Undo, header lines and
//! links written by hand, "Not related", an older build's Confirm, and restarts. After every
//! step the cards must say what the headers say, from both notes, and a fresh read of the
//! folder must give the same cards as the updated graph. Seeded, so a failure repeats.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use delu_graph::{
    Actor, Card, CardSource, CardWord, EdgeId, EdgeType, NoteKey, Origin, Pick, RelationEvent,
};

use super::tests::build;
use super::{GraphCore, basis};
use crate::delu_graph::build::tests::temp;
use crate::delu_graph::prefs::GraphPrefs;

const NOTES: [&str; 3] = ["A", "B", "C"];
const KEYS: [(&str, EdgeType); 5] = [
    ("supports", EdgeType::Supports),
    ("expands_on", EdgeType::ExpandsOn),
    ("pulls_against", EdgeType::PullsAgainst),
    ("contradicts", EdgeType::PullsAgainst),
    ("same_question", EdgeType::SameQuestion),
];
const RUNS: u64 = 80;
const STEPS: usize = 10;

struct Rng(u64);

impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        usize::try_from((z ^ (z >> 31)) % n as u64).unwrap()
    }

    /// Two different notes.
    fn pair(&mut self) -> (usize, usize) {
        let a = self.below(3);
        (a, (a + 1 + self.below(2)) % 3)
    }
}

fn path(n: usize) -> String {
    format!("{}.md", NOTES[n])
}

fn key(n: usize) -> NoteKey {
    NoteKey::new(path(n)).unwrap()
}

fn sentence(n: usize) -> String {
    format!(
        "{} says that parking rules make the rent dearer for every tenant here.",
        NOTES[n]
    )
}

fn read(dir: &Path, n: usize) -> String {
    std::fs::read_to_string(dir.join(path(n))).unwrap()
}

struct Walk {
    dir: std::path::PathBuf,
    core: GraphCore,
    now: i64,
}

impl Walk {
    fn new(dir: std::path::PathBuf) -> Self {
        for (n, name) in NOTES.iter().enumerate() {
            std::fs::write(dir.join(path(n)), format!("# {name}\n\n{}\n", sentence(n))).unwrap();
        }
        let core = fresh(&dir);
        Self {
            dir,
            core,
            now: 100,
        }
    }

    /// Takes a written note in, as the app does after a save.
    fn saved(&mut self, n: usize) {
        self.now += 1;
        let job = self
            .core
            .begin_update(
                vec![path(n)],
                &GraphPrefs::default(),
                None,
                &Default::default(),
                self.now,
            )
            .unwrap();
        if !self.core.finish_update(job.run()) {
            build(&mut self.core, None);
        }
    }

    fn write(&mut self, n: usize, text: &str) {
        std::fs::write(self.dir.join(path(n)), text).unwrap();
        self.saved(n);
    }

    /// The statements the header of `n` makes about `other`.
    fn stated(&self, n: usize, other: usize) -> BTreeSet<(String, String)> {
        let text = read(&self.dir, n);
        KEYS.iter()
            .filter(|(k, _)| {
                delu_md::frontmatter_links(&text, k)
                    .iter()
                    .any(|l| l == NOTES[other])
            })
            .map(|(k, _)| (path(n), (*k).to_owned()))
            .collect()
    }

    fn card(&self, open: usize, other: usize) -> Option<Card> {
        self.core
            .cards(&path(open), true)
            .into_iter()
            .find(|c| *c.other() == key(other))
    }

    fn toggle_line(&mut self, n: usize, other: usize, k: &str) {
        let text = read(&self.dir, n);
        let listed = delu_md::frontmatter_links(&text, k)
            .iter()
            .any(|l| l == NOTES[other]);
        let edit = if listed {
            delu_md::frontmatter_link_remove(&text, k, NOTES[other])
        } else {
            delu_md::frontmatter_link_add(&text, k, NOTES[other])
        };
        if let Ok(Some(edit)) = edit {
            self.write(n, &edit.apply(&text).unwrap());
        }
    }

    /// A find the way a check makes one. False when the check refuses it.
    fn find(&mut self, a: usize, b: usize, ty: EdgeType, confidence: &str) -> Option<EdgeId> {
        let (ka, kb) = (key(a), key(b));
        let texts = self.core.texts(&[&ka, &kb]);
        let raw = delu_graph::RawRelation {
            relation: ty.as_str().into(),
            from: Some("a".into()),
            quote_a: sentence(a),
            quote_b: sentence(b),
            reason: "Does the one rest on the other?".into(),
            confidence: confidence.into(),
        };
        self.now += 1;
        let id = self.core.new_id();
        let engine = self.core.engine()?;
        match delu_graph::check_relation(engine, &texts, &ka, &kb, &raw, "mock", &id, self.now) {
            delu_graph::CheckOutcome::Proposed(ev) => {
                let edge = ev.edge().clone();
                self.core.record(*ev).unwrap();
                Some(edge)
            }
            _ => None,
        }
    }

    /// An older build's Confirm: a line in the note and a record of it.
    fn old_confirm(&mut self, a: usize, b: usize, k: &str, ty: EdgeType) {
        let Some(edge) = self.find(a, b, ty, "high") else {
            return;
        };
        if self.stated(a, b).iter().all(|(_, have)| have != k) {
            self.toggle_line(a, b, k);
        }
        self.now += 1;
        let ev = RelationEvent::Confirmed {
            eid: self.core.new_id(),
            edge,
            ty,
            a: key(a),
            b: key(b),
            a_idea: None,
            b_idea: None,
            wrote: delu_graph::Wrote {
                note: key(a),
                key: k.to_owned(),
                target: NOTES[b].to_owned(),
            },
            by: Actor::User,
            at: self.now,
        };
        let _ = self.core.record(ev);
    }

    /// Presses one row of a card's menu, and sometimes its Undo.
    fn pick(&mut self, rng: &mut Rng, step: &str) {
        let (open, other) = rng.pair();
        let Some(card) = self.card(open, other) else {
            return;
        };
        let rows: Vec<Pick> = card
            .picks()
            .rows()
            .iter()
            .filter(|r| r.is_enabled())
            .map(|r| r.pick())
            .collect();
        if rows.is_empty() {
            return;
        }
        let pick = rows[rng.below(rows.len())];
        let before = [read(&self.dir, 0), read(&self.dir, 1), read(&self.dir, 2)];
        self.now += 1;
        let done = self.core.pick(&card, pick, self.now).unwrap();
        if done.written.is_some() {
            self.saved(open);
        }
        for n in (0..3).filter(|&n| n != open) {
            assert_eq!(
                read(&self.dir, n),
                before[n],
                "{step}: {pick:?} wrote another note"
            );
        }
        let wanted = match pick {
            Pick::Agrees => Some(EdgeType::Supports),
            Pick::Disagrees => Some(EdgeType::PullsAgainst),
            Pick::KeepRelation(delu_graph::RelationKey::ExpandsOn) => Some(EdgeType::ExpandsOn),
            Pick::KeepRelation(_) => Some(EdgeType::SameQuestion),
            _ => None,
        };
        let said: BTreeSet<EdgeType> = KEYS
            .iter()
            .filter(|(k, _)| self.stated(open, other).iter().any(|(_, have)| have == k))
            .map(|(_, ty)| *ty)
            .collect();
        assert_eq!(
            said,
            wanted.into_iter().collect(),
            "{step}: the open note after {pick:?}"
        );
        if let Some(ty) = wanted {
            // The other note's own word stays, and a tension comes first.
            let theirs = self.stated(other, open);
            let all = KEYS
                .iter()
                .filter(|(k, _)| theirs.iter().any(|(_, have)| have == k))
                .map(|(_, ty)| *ty)
                .chain([ty])
                .filter_map(CardWord::of_relation)
                .min_by_key(|w| CardWord::ALL.iter().position(|x| x == w));
            assert_eq!(
                self.card(open, other).map(|c| c.word()),
                all,
                "{step}: the card after {pick:?}"
            );
        }
        if rng.below(3) == 0 {
            self.now += 1;
            let written = self.core.undo_pick(&done.undo, self.now).unwrap();
            if written.is_some() {
                self.saved(open);
            }
            assert_eq!(
                read(&self.dir, open),
                before[open],
                "{step}: Undo of {pick:?}"
            );
        }
    }

    fn check(&self, step: &str) {
        let table = self.core.card_table();
        let data = self.core.petgraph().unwrap().data();
        // The Graph draws one line a card, and no relation off it.
        let mut lines = BTreeSet::new();
        for card in table.all() {
            assert!(!card.line().is_empty(), "{step}: {card:?} has a line");
            for (_, id) in card.line() {
                let drawn = data.edge(id).is_some_and(|e| e.status.is_visible());
                assert!(drawn, "{step}: the line of {card:?} is in the graph");
                lines.insert(id);
            }
        }
        for e in data.edges() {
            if e.status.is_visible()
                && e.origin != Origin::Computed
                && matches!(
                    e.ty,
                    EdgeType::Supports
                        | EdgeType::ExpandsOn
                        | EdgeType::PullsAgainst
                        | EdgeType::SameQuestion
                )
            {
                assert!(lines.contains(&e.id), "{step}: {e:?} is on no card's line");
            }
        }
        let tensions: Vec<&Card> = table.tensions().collect();
        for a in 0..3 {
            for b in (0..3).filter(|&b| b != a) {
                let card = self.card(a, b);
                let mut expected = self.stated(a, b);
                expected.extend(self.stated(b, a));
                let marked: BTreeSet<(String, String)> = card
                    .iter()
                    .flat_map(|c| c.sources())
                    .filter_map(|s| match s {
                        CardSource::Marked { note, key } => {
                            Some((note.as_str().to_owned(), key.as_str().to_owned()))
                        }
                        _ => None,
                    })
                    .collect();
                assert_eq!(marked, expected, "{step}: who says so for {a} and {b}");
                assert_eq!(
                    card.as_ref().map(Card::word),
                    self.card(b, a).map(|c| c.word()),
                    "{step}: one word from both notes, {a} and {b}"
                );
                if a < b {
                    let entries = tensions
                        .iter()
                        .filter(|c| *c.open() == key(a) && *c.other() == key(b))
                        .count();
                    let disagrees = card.is_some_and(|c| c.word() == CardWord::Disagrees);
                    assert_eq!(entries, usize::from(disagrees), "{step}: Tensions {a} {b}");
                }
            }
        }
        let again = fresh(&self.dir);
        for n in 0..3 {
            assert_eq!(
                said(&self.core, n),
                said(&again, n),
                "{step}: a fresh read says the same of {n}"
            );
        }
    }
}

/// Ids that do not repeat across restarts: the log folds events by id.
struct Unique;

impl delu_ports::IdGen for Unique {
    fn new_id(&self) -> String {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        format!("e{:08}", NEXT.fetch_add(1, Ordering::Relaxed))
    }
}

/// What the cards of `n` say. Of a find only that it stands: after two checks of one pair
/// the running graph and a fresh read may keep different passages of it.
fn said(core: &GraphCore, n: usize) -> Vec<(NoteKey, CardWord, bool, Vec<CardSource>)> {
    core.cards(&path(n), true)
        .iter()
        .map(|c| {
            let typed = c
                .sources()
                .iter()
                .filter(|s| !matches!(s, CardSource::Found(_)))
                .cloned()
                .collect();
            (c.other().clone(), c.word(), c.find().is_some(), typed)
        })
        .collect()
}

/// The folder read from nothing, as at a start. No embedder: an updated similar index is
/// fitted once, so its lines may differ from a fresh one's, and no statement rests on them.
fn fresh(dir: &Path) -> GraphCore {
    let mut core = GraphCore::new(
        dir.to_path_buf(),
        dir.join(".cache"),
        "lib",
        Box::new(Unique),
    );
    build(&mut core, None);
    core
}

/// Two notes that both say the word are two statements about one line. Taking one back
/// leaves the other, in the updated graph as in a fresh read.
#[test]
fn delu_removing_one_notes_line_leaves_the_others() {
    let dir = temp("pairs-both");
    let mut walk = Walk::new(dir.clone());
    walk.toggle_line(0, 1, "pulls_against");
    walk.toggle_line(1, 0, "pulls_against");
    let line = EdgeId::derive(EdgeType::PullsAgainst, &path(0), &path(1), "");
    let holders = |core: &GraphCore| {
        let data = core.petgraph().unwrap().data();
        data.edge(&line)
            .map(|e| {
                e.stated
                    .iter()
                    .filter_map(|s| data.note(s.note))
                    .map(|n| n.key.as_str().to_owned())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default()
    };
    for (gone, stays) in [(0, 1), (1, 0)] {
        assert_eq!(holders(&walk.core), [path(0), path(1)]);
        assert_eq!(holders(&fresh(&dir)), [path(0), path(1)]);
        walk.toggle_line(gone, stays, "pulls_against");
        assert_eq!(holders(&walk.core), [path(stays)]);
        assert_eq!(holders(&fresh(&dir)), [path(stays)]);
        walk.check(&format!("{} stays", path(stays)));
        walk.toggle_line(gone, stays, "pulls_against");
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn delu_cards_say_what_the_headers_say_through_any_walk() {
    for run in 0..RUNS {
        let dir = temp(&format!("pairs-{run}"));
        let mut walk = Walk::new(dir.clone());
        let mut rng = Rng(run);
        let mut trail = String::new();
        for _ in 0..STEPS {
            let (a, b) = rng.pair();
            let (k, ty) = KEYS[rng.below(KEYS.len())];
            let what = rng.below(14);
            trail.push_str(&format!(" {what}:{a}{b}:{k}"));
            let step = format!("run {run}:{trail}");
            match what {
                0 | 1 => {
                    let confidence = ["low", "medium", "high"][rng.below(3)];
                    walk.find(a, b, ty, confidence);
                }
                2..=4 => walk.pick(&mut rng, &step),
                5 | 6 | 12 | 13 => walk.toggle_line(a, b, k),
                7 => {
                    let text = read(&dir, a);
                    let link = format!("\nSee [[{}]].\n", NOTES[b]);
                    let text = match text.find(&link) {
                        Some(_) => text.replacen(&link, "", 1),
                        None => text + &link,
                    };
                    walk.write(a, &text);
                }
                8 => {
                    let made = basis(delu_graph::content_hash(&sentence(a)), 7);
                    walk.now += 1;
                    walk.core
                        .dismiss_passage(&key(a), &key(b), made, walk.now)
                        .unwrap();
                }
                9 => {
                    // A margin note's "Not related": the find is answered by its line.
                    let line = EdgeId::derive(ty, &path(a), &path(b), "");
                    walk.now += 1;
                    let _ = walk.core.dismiss(&line, walk.now);
                }
                10 => walk.old_confirm(a, b, k, ty),
                _ => walk.core = fresh(&dir),
            }
            walk.check(&step);
        }
        let _ = std::fs::remove_dir_all(dir);
    }
}
