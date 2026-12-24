//! Article 7 as a property, not a path (CONSTITUTION Article 7): the app never changes the content of
//! a note, damages its file or deletes it unless the person does it.
//!
//! The older tests each follow one path (a drag, a rename, a held key). This one runs a seeded random
//! series of actions over a small library with the mock AI, and after every step compares every note's
//! file with a model that only the person's own edits change. The model allows what the Constitution
//! allows and nothing else:
//!
//! - the person's edit (a typed word, its Undo, a rename of the note's title);
//! - the links in other notes that follow a rename (`[[Old]]` becomes `[[New]]`, in a front matter
//!   property too), however many times the note is renamed;
//! - the one `delu-id:` line, added only at the closed list of moments (`IdMoment` in the bridge: the
//!   first comment, answering, keeping or dismissing a comment) and never changed afterwards;
//! - the front-matter edge that Confirm writes when the person confirms a suggested relation (the body
//!   stays as it was), and its Undo, which puts the file back byte for byte.
//!
//! Everything else leaves every file byte for byte as it was: reading a note with the mock AI, comments
//! and their answers, Fair point, Dismiss, Pin, Undo of a dismissal, moving a note to another folder,
//! opening another note, "Not related" on a suggestion.
//!
//! Seeded as Zed's tests are (vendor/gpui `#[gpui::test(iterations = N)]`, the seed prints with a failure and
//! `SEED=n` replays it; `ITERATIONS=n` changes the count). The default is four short series, small enough for the
//! gate. A failure also prints the steps taken so far.
//!
//! `cargo test -p delu-pad --bin delu-pad notes_kept`

use super::*;
use crate::delu_reader::bridge::Action;
use rand::{Rng as _, rngs::StdRng};
use std::collections::BTreeMap;

/// Steps in one series.
const STEPS: usize = 36;
const SIZE: (f32, f32) = (1440., 900.);

/// The fixture library: every file is ASCII Markdown, and the links name their notes by file name.
/// Boots has front matter without an id, Habits has an id already, Parking and Newsletter have none.
fn library() -> Vec<(String, String)> {
    let parking = "# Parking\n\nCities copy the same parking quota from each other and nobody checks the numbers.\n\nA second paragraph says the quota is a habit and not a plan.\n\nSee [[Newsletter]] and [[Boots|the boots note]].\n";
    let newsletter = "# Newsletter\n\nA weekly letter about cities and their rules. Read [[Parking]] first.\n\n- one item\n- another item\n\n> A quoted line that stays exactly as it is.\n";
    let boots = "---\ncreated: 2026-09-19\ntags: [gear]\n---\n# Boots\n\nI sold the boots after a week because they were heavy.\n\n```rust\nfn keep() -> bool { true }\n```\n\nBack to [[Parking]].\n";
    let habits = "---\ndelu-id: 01QA7HABITS\n---\n# Habits\n\nI kept the tool for six weeks, then I stopped tracking it.\n\n1. first\n2. second\n";
    // two suggested relations in the decision log, as the graph tests write them
    let quote = |text: &str, exact: &str, note: &str| {
        let start = text.find(exact).expect("the quote stands in its note");
        serde_json::json!({
            "note": note, "block": 1,
            "anchor": {"exact": exact, "prefix": "", "suffix": "", "start": start, "end": start + exact.len()},
            "cut": false,
        })
    };
    let proposed = |eid: &str,
                    ty: &str,
                    tyv: delu_graph::EdgeType,
                    (a, ta, qa): (&str, &str, &str),
                    (b, tb, qb): (&str, &str, &str)| {
        serde_json::json!({
            "ev": "proposed", "eid": eid,
            "edge": delu_graph::EdgeId::derive(tyv, a, b, "").as_str(),
            "type": ty, "a": a, "b": b,
            "evidence": [quote(ta, qa, a), quote(tb, qb, b)],
            "by": "ai", "model": "mock", "reason": "The two notes pull against each other.",
            "confidence": 800,
            "basis": crate::delu_graph::build::passage_basis(
                delu_graph::content_hash(qa), delu_graph::content_hash(qb)),
            "at": 2,
        })
        .to_string()
    };
    let rel1 = proposed(
        "evp1",
        "pulls_against",
        delu_graph::EdgeType::PullsAgainst,
        (
            "Parking.md",
            parking,
            "Cities copy the same parking quota from each other",
        ),
        ("Essays/Boots.md", boots, "I sold the boots after a week"),
    );
    let rel2 = proposed(
        "evp2",
        "supports",
        delu_graph::EdgeType::Supports,
        ("Newsletter.md", newsletter, "A weekly letter about cities"),
        ("Essays/Habits.md", habits, "I kept the tool for six weeks"),
    );
    vec![
        ("Parking".to_owned(), parking.to_owned()),
        ("Newsletter".to_owned(), newsletter.to_owned()),
        ("Essays/Boots".to_owned(), boots.to_owned()),
        ("Essays/Habits".to_owned(), habits.to_owned()),
        (
            ".delu/graph/relations.jsonl".to_owned(),
            format!("{rel1}\n{rel2}\n"),
        ),
    ]
}

/// What only the person's own edits may change, per note (by its stable id in the library).
struct Model {
    /// The file as the model has it, without any `delu-id:` line.
    body: BTreeMap<String, String>,
    /// The id line each note carries, once it has one: never changed again.
    id_line: BTreeMap<String, Option<String>>,
    /// The file name (without `.md`) that the links to each note use.
    stem: BTreeMap<String, String>,
    /// The steps so far, printed with a failure.
    log: Vec<String>,
    /// The person's last typed word and the file before it: the one Undo that can follow it.
    typed: Option<(String, String)>,
    /// What Confirm changed (note, file before it): the one Undo that can follow it.
    confirmed: Vec<(String, String)>,
    /// The text (after the front matter) each note has had by the person's own typing, oldest first.
    texts: BTreeMap<String, Vec<String>>,
    /// A dismissed comment that can still be put back.
    dismissed: Option<String>,
    /// Names and words made so far, so each is new.
    made: usize,
}

fn strip_id(src: &str) -> String {
    delu_md::frontmatter_remove(src, "delu-id")
}

/// The text after the front matter, if there is one.
fn after_front_matter(src: &str) -> &str {
    let Some(rest) = src.strip_prefix("---\n") else {
        return src;
    };
    if let Some(after) = rest.strip_prefix("---\n") {
        return after;
    }
    rest.find("\n---\n").map_or(src, |i| &rest[i + 5..])
}

/// Every note of the library, by id.
fn note_ids(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<String> {
    ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .filter(|e| e.meta.folder.is_none())
            .map(|e| e.id.clone())
            .collect()
    })
}

fn file_of(ws: &Entity<Workspace>, cx: &mut VisualTestContext, id: &str) -> String {
    let path = ws.read_with(cx, |w, _| {
        w.store
            .file_path(&w.store.key(id))
            .unwrap_or_else(|| panic!("note {id} lost its file"))
    });
    String::from_utf8(std::fs::read(&path).unwrap_or_else(|e| panic!("{path:?} is gone: {e}")))
        .expect("a note stays text")
}

fn open_id(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> String {
    ws.read_with(cx, |w, _| w.current.clone().expect("a note is open"))
}

fn model_of(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> Model {
    let mut m = Model {
        body: BTreeMap::new(),
        id_line: BTreeMap::new(),
        stem: BTreeMap::new(),
        log: Vec::new(),
        typed: None,
        confirmed: Vec::new(),
        texts: BTreeMap::new(),
        dismissed: None,
        made: 0,
    };
    for id in note_ids(ws, cx) {
        let file = file_of(ws, cx, &id);
        m.body.insert(id.clone(), strip_id(&file));
        m.texts.insert(
            id.clone(),
            vec![after_front_matter(&strip_id(&file)).to_owned()],
        );
        m.id_line
            .insert(id.clone(), delu_md::frontmatter_get(&file, "delu-id"));
        let stem = ws.read_with(cx, |w, _| {
            let rel = &w
                .entries
                .iter()
                .find(|e| e.id == id)
                .expect("the note is listed")
                .meta
                .rel;
            rel.rsplit('/')
                .next()
                .unwrap_or(rel)
                .trim_end_matches(".md")
                .to_owned()
        });
        m.stem.insert(id, stem);
    }
    m
}

impl Model {
    fn trail(&self) -> String {
        self.log
            .iter()
            .enumerate()
            .map(|(i, s)| format!("  {i:>2}. {s}"))
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Every note's file equals the model; a new `delu-id:` line is fine only on `id_ok`.
    fn verify(&mut self, ws: &Entity<Workspace>, cx: &mut VisualTestContext, id_ok: Option<&str>) {
        for id in note_ids(ws, cx) {
            let file = file_of(ws, cx, &id);
            let want = &self.body[&id];
            assert!(
                strip_id(&file) == *want,
                "note {id} changed without the person:\n--- model ---\n{want}\n--- file ---\n{file}\n--- steps ---\n{}",
                self.trail()
            );
            let got = delu_md::frontmatter_get(&file, "delu-id");
            match (&self.id_line[&id], got) {
                (None, None) => {}
                (Some(a), Some(b)) => assert!(
                    *a == b,
                    "note {id}: its id line changed from {a} to {b}\n--- steps ---\n{}",
                    self.trail()
                ),
                (Some(a), None) => panic!(
                    "note {id}: its id line {a} was removed\n--- steps ---\n{}",
                    self.trail()
                ),
                (None, Some(b)) => {
                    assert!(
                        id_ok == Some(id.as_str()),
                        "note {id} got an id line ({b}) outside the closed list of moments\n--- steps ---\n{}",
                        self.trail()
                    );
                    self.id_line.insert(id.clone(), Some(b));
                }
            }
        }
    }
}

/// The settled reader: no run or reply in flight.
fn settle(ws: &Entity<Workspace>, cx: &mut VisualTestContext) {
    for _ in 0..60 {
        cx.run_until_parked();
        if ws.read_with(cx, |w, _| {
            w.reader.runs.is_empty() && w.reader.replies.is_empty()
        }) {
            break;
        }
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(250));
    }
    cx.run_until_parked();
}

fn save_now(ws: &Entity<Workspace>, cx: &mut VisualTestContext) {
    cx.executor().advance_clock(crate::app::SAVE_DELAY * 2);
    cx.run_until_parked();
    ws.update(cx, |w, cx| w.flush(cx));
    cx.run_until_parked();
}

/// Background writes (a move, a rename's link updates) land as the clock moves.
fn let_writes_land(ws: &Entity<Workspace>, cx: &mut VisualTestContext) {
    for _ in 0..6 {
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(1));
        cx.run_until_parked();
    }
    save_now(ws, cx);
    settle(ws, cx);
}

fn focus_editor(ws: &Entity<Workspace>, cx: &mut VisualTestContext) {
    ws.update_in(cx, |w, window, cx| {
        if let Some(ed) = w.editor.clone() {
            window.focus(&ed.read(cx).focus.clone(), cx);
        }
    });
    cx.run_until_parked();
    draw(cx, ws, SIZE);
}

/// One kind of step. `false` means it did not apply now (nothing to act on) and nothing was done.
#[derive(Clone, Copy, Debug)]
enum Kind {
    Open,
    Comment,
    CheckMe,
    Act,
    PutBack,
    Reply,
    Type,
    UndoTyping,
    Rename,
    Move,
    Confirm,
    UndoConfirm,
    NotRelated,
}

const KINDS: [Kind; 13] = [
    Kind::Open,
    Kind::Comment,
    Kind::CheckMe,
    Kind::Act,
    Kind::PutBack,
    Kind::Reply,
    Kind::Type,
    Kind::UndoTyping,
    Kind::Rename,
    Kind::Move,
    Kind::Confirm,
    Kind::UndoConfirm,
    Kind::NotRelated,
];

/// One step; a step that does not apply (`false`) leaves the Undo the previous step allowed still allowed.
fn step(
    kind: Kind,
    rng: &mut StdRng,
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    m: &mut Model,
) -> bool {
    let typed = m.typed.clone();
    let confirmed = m.confirmed.clone();
    let applied = apply(kind, rng, ws, cx, m);
    if !applied {
        m.typed = typed;
        m.confirmed = confirmed;
    }
    applied
}

fn apply(
    kind: Kind,
    rng: &mut StdRng,
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    m: &mut Model,
) -> bool {
    // what each step may leave behind it for the next: a typed word, a confirmation, a dismissal
    // typing in a row stays one Undo group while the person only moves the note about (a move is not an edit
    // of its text); anything else ends the group
    let typed = if matches!(kind, Kind::Move) {
        m.typed.clone()
    } else {
        m.typed.take()
    };
    let confirmed = std::mem::take(&mut m.confirmed);
    let open = open_id(ws, cx);
    match kind {
        Kind::Open => {
            let ids = note_ids(ws, cx);
            let id = ids[rng.random_range(0..ids.len())].clone();
            m.log.push(format!("open {id}"));
            ws.update_in(cx, |w, window, cx| w.open(&id, window, cx));
            cx.run_until_parked();
            draw(cx, ws, SIZE);
            m.verify(ws, cx, None);
            true
        }
        Kind::Comment => {
            focus_editor(ws, cx);
            let (block, len) = text_block(ws, cx);
            if len == 0 {
                return false;
            }
            m.made += 1;
            m.log.push(format!("comment on the first words of {open}"));
            select_text(ws, cx, block, 0, len.min(12));
            cx.simulate_keystrokes("cmd-shift-k");
            cx.run_until_parked();
            draw(cx, ws, SIZE);
            cx.simulate_input(&format!("my comment {}", m.made));
            cx.run_until_parked();
            draw(cx, ws, SIZE);
            full_return_press(ws, cx, SIZE);
            settle(ws, cx);
            save_now(ws, cx);
            m.verify(ws, cx, Some(&open));
            true
        }
        Kind::CheckMe => {
            m.log.push(format!("Check me on {open} (mock AI)"));
            ws.update(cx, |w, cx| w.reader_check_me(cx));
            settle(ws, cx);
            draw(cx, ws, SIZE);
            save_now(ws, cx);
            m.verify(ws, cx, Some(&open));
            true
        }
        Kind::Act => {
            let cards: Vec<String> = ws.read_with(cx, |w, _| {
                w.reader.cards.iter().map(|c| c.id.clone()).collect()
            });
            if cards.is_empty() {
                return false;
            }
            let id = cards[rng.random_range(0..cards.len())].clone();
            let action = [Action::Accept, Action::Dismiss, Action::Pin][rng.random_range(0..3)];
            m.log.push(format!("{action:?} on card {id} of {open}"));
            ws.update(cx, |w, cx| w.reader_act(&id, action, cx));
            settle(ws, cx);
            draw(cx, ws, SIZE);
            save_now(ws, cx);
            if action == Action::Dismiss {
                m.dismissed = Some(id);
            }
            m.verify(ws, cx, Some(&open));
            true
        }
        Kind::PutBack => {
            let Some(id) = m.dismissed.take() else {
                return false;
            };
            m.log.push(format!("Undo the dismissal of {id}"));
            ws.update(cx, |w, cx| w.reader_undo(&id, cx));
            settle(ws, cx);
            draw(cx, ws, SIZE);
            save_now(ws, cx);
            m.verify(ws, cx, Some(&open));
            true
        }
        Kind::Reply => {
            let cards: Vec<String> = ws.read_with(cx, |w, _| {
                w.reader.cards.iter().map(|c| c.id.clone()).collect()
            });
            if cards.is_empty() {
                return false;
            }
            m.made += 1;
            let id = cards[rng.random_range(0..cards.len())].clone();
            m.log.push(format!("answer card {id} of {open}"));
            let words = format!("I disagree, and here is why {}", m.made);
            ws.update(cx, |w, cx| {
                w.reader_reply(&id, &words, cx);
            });
            settle(ws, cx);
            draw(cx, ws, SIZE);
            save_now(ws, cx);
            m.verify(ws, cx, Some(&open));
            true
        }
        Kind::Type => {
            focus_editor(ws, cx);
            let (block, len) = text_block(ws, cx);
            m.made += 1;
            let word = format!(" zq{}", m.made);
            m.log
                .push(format!("type {word:?} at the end of a paragraph of {open}"));
            select_text(ws, cx, block, len, len);
            ws.update_in(cx, |w, window, cx| {
                let ed = w.editor.clone().expect("the note is open");
                ed.update(cx, |e, cx| {
                    gpui::EntityInputHandler::replace_text_in_range(e, None, &word, window, cx);
                });
            });
            save_now(ws, cx);
            let file = file_of(ws, cx, &open);
            let before = m.body[&open].clone();
            // the person's edit is exactly the word: take it out and the note is as it was
            assert!(
                strip_id(&file).replacen(&word, "", 1) == before && strip_id(&file) != before,
                "typing {word:?} changed more than the word:\n--- before ---\n{before}\n--- file ---\n{file}\n--- steps ---\n{}",
                m.trail()
            );
            m.body.insert(open.clone(), strip_id(&file));
            m.texts
                .entry(open.clone())
                .or_default()
                .push(after_front_matter(&strip_id(&file)).to_owned());
            m.typed = Some((open.clone(), before));
            m.verify(ws, cx, Some(&open));
            true
        }
        Kind::UndoTyping => {
            let Some((id, _)) = typed else {
                return false;
            };
            if id != open {
                return false;
            }
            m.log.push(format!("⌘Z right after typing in {open}"));
            focus_editor(ws, cx);
            cx.simulate_keystrokes("cmd-z");
            cx.run_until_parked();
            save_now(ws, cx);
            // Undo gives back words the person typed: how many it takes back at once is the editor's own
            // grouping (typing in a row is one group, whatever other steps came between), so the text must
            // be one the person had before, and everything else in the file is as it was
            let file = strip_id(&file_of(ws, cx, &open));
            let cut = file.len() - after_front_matter(&file).len();
            let (front, text) = file.split_at(cut);
            let had = &m.texts[&open];
            let now = after_front_matter(&m.body[&open]).to_owned();
            assert!(
                front == &m.body[&open][..m.body[&open].len() - now.len()]
                    && text != now
                    && had.iter().any(|t| t == text),
                "⌘Z after typing left {open} in a state the person never had:\n--- file ---\n{file}\n--- steps ---\n{}",
                m.trail()
            );
            m.body.insert(open.clone(), file);
            m.verify(ws, cx, Some(&open));
            true
        }
        Kind::Rename => {
            m.made += 1;
            let new = format!("Renamed {}", m.made);
            let old = m.stem[&open].clone();
            m.log.push(format!("rename {old} to {new}"));
            ws.update(cx, |w, cx| {
                if let Some(ed) = w.editor.clone() {
                    ed.update(cx, |e, cx| e.set_title(&new, cx));
                }
            });
            let_writes_land(ws, cx);
            // the title is the file's name: the note's own "# heading" is body text and stays as it is; the
            // links to it in the others follow its name (Article 7 allows exactly that)
            for (id, body) in &mut m.body {
                if *id != open {
                    // the `[[links]]` in the front matter (the relations a Confirm writes:
                    // `supports: - "[[Habits]]"`) follow too
                    *body = body
                        .replace(&format!("[[{old}]]"), &format!("[[{new}]]"))
                        .replace(&format!("[[{old}|"), &format!("[[{new}|"));
                    // the links in what the person typed before follow too
                    for t in m.texts.get_mut(id).into_iter().flatten() {
                        *t = t
                            .replace(&format!("[[{old}]]"), &format!("[[{new}]]"))
                            .replace(&format!("[[{old}|"), &format!("[[{new}|"));
                    }
                }
            }
            m.stem.insert(open.clone(), new);
            m.verify(ws, cx, None);
            true
        }
        Kind::Move => {
            let folder = ws.read_with(cx, |w, _| {
                w.entries
                    .iter()
                    .find(|e| e.meta.folder.is_some())
                    .map(|e| e.id.clone())
            });
            let in_folder = ws.read_with(cx, |w, _| {
                w.entries
                    .iter()
                    .find(|e| e.id == open)
                    .is_some_and(|e| e.meta.rel.contains('/'))
            });
            let target = if in_folder { None } else { folder };
            m.log.push(format!("move {open} to {target:?}"));
            ws.update(cx, |w, cx| {
                w.move_docs(std::slice::from_ref(&open), target.clone(), cx);
            });
            let_writes_land(ws, cx);
            // a link names its note by file name: a move leaves every file as it was
            m.verify(ws, cx, None);
            true
        }
        Kind::Confirm | Kind::NotRelated => {
            draw(cx, ws, SIZE);
            let cards_of = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| {
                let me = ws.read_with(cx, |w, _| w.reader.path.clone().expect("the open note"));
                let cards: Vec<_> = ws.read_with(cx, |w, cx| w.gx_cards(&me, cx).to_vec());
                (me, cards)
            };
            let (mut me, mut cards) = cards_of(ws, cx);
            if cards.is_empty() {
                // The person goes to a note that has cards, as the Open step does: a step that only
                // ever met a note with none would act on nothing and prove nothing.
                let ids = note_ids(ws, cx);
                let from = rng.random_range(0..ids.len());
                for k in 0..ids.len() {
                    let id = ids[(from + k) % ids.len()].clone();
                    m.log.push(format!("open {id} to find a card"));
                    ws.update_in(cx, |w, window, cx| w.open(&id, window, cx));
                    cx.run_until_parked();
                    draw(cx, ws, SIZE);
                    m.verify(ws, cx, None);
                    (me, cards) = cards_of(ws, cx);
                    if !cards.is_empty() {
                        break;
                    }
                }
            }
            if cards.is_empty() {
                return false;
            }
            let card = cards[rng.random_range(0..cards.len())].clone();
            if matches!(kind, Kind::NotRelated) {
                m.log.push(format!("Not related on a card for {me}"));
                ws.update_in(cx, |w, window, cx| {
                    w.gx_pick(&card, delu_graph::Pick::NotRelated, window, cx);
                });
                cx.run_until_parked();
                draw(cx, ws, SIZE);
                save_now(ws, cx);
                m.verify(ws, cx, None);
                return true;
            }
            m.log.push(format!("Agrees on a card for {me}"));
            ws.update_in(cx, |w, window, cx| {
                w.gx_pick(&card, delu_graph::Pick::Agrees, window, cx);
            });
            cx.run_until_parked();
            draw(cx, ws, SIZE);
            save_now(ws, cx);
            // Confirm writes the edge into the front matter, at the person's press: the text stays
            let mut changed = Vec::new();
            for id in note_ids(ws, cx) {
                let file = strip_id(&file_of(ws, cx, &id));
                let before = m.body[&id].clone();
                if file != before {
                    assert!(
                        after_front_matter(&file) == after_front_matter(&before),
                        "Confirm changed the text of {id}, not only its front matter:\n--- before ---\n{before}\n--- file ---\n{file}\n--- steps ---\n{}",
                        m.trail()
                    );
                    changed.push((id.clone(), before));
                    m.body.insert(id, file);
                }
            }
            m.confirmed = changed;
            m.verify(ws, cx, None);
            true
        }
        Kind::UndoConfirm => {
            if confirmed.is_empty() {
                return false;
            }
            m.log.push("Undo the confirmation".to_owned());
            ws.update_in(cx, |w, window, cx| w.gx_undo(window, cx));
            cx.run_until_parked();
            draw(cx, ws, SIZE);
            save_now(ws, cx);
            // the note goes back byte for byte
            for (id, before) in confirmed {
                m.body.insert(id, before);
            }
            m.verify(ws, cx, None);
            true
        }
    }
}

/// Article 7: after every step of a random series, each note is what the person made it.
#[gpui::test(iterations = 4)]
fn notes_never_change_unless_the_person_changes_them(cx: &mut TestAppContext, mut rng: StdRng) {
    let (ws, cx) = open_files(cx, &library());
    draw(cx, &ws, SIZE);
    let mut m = model_of(&ws, cx);
    let mut applied = 0;
    let mut seen = std::collections::BTreeSet::new();
    for _ in 0..STEPS {
        let kind = KINDS[rng.random_range(0..KINDS.len())];
        if step(kind, &mut rng, &ws, cx, &mut m) {
            applied += 1;
            seen.insert(format!("{kind:?}"));
        }
    }
    // Confirm and Not related are what writes a note's front matter and its decision log: a series
    // that never reached them has not tested Article 7 where it is most at risk, so each one that
    // chance left out is run once, and it must find a card to act on.
    for must in [Kind::Confirm, Kind::NotRelated] {
        if !seen.contains(&format!("{must:?}")) {
            assert!(
                step(must, &mut rng, &ws, cx, &mut m),
                "{must:?} found no card in any note of the fixture library, so it tests nothing\n{}",
                m.trail()
            );
            applied += 1;
            seen.insert(format!("{must:?}"));
        }
    }
    // a series that skipped most of its steps proves nothing
    assert!(
        applied >= STEPS / 3 && seen.len() >= 5,
        "only {applied} of {STEPS} steps applied, kinds {seen:?}\n{}",
        m.trail()
    );
}

/// A note renamed again and again in one session takes the links to it along each time, and back to
/// its first name (found by the series above, seeds 2 and later: the second rename left `[[Zed 1]]`
/// pointing at nothing).
#[gpui::test]
fn a_second_rename_of_a_note_relinks_the_links_to_it(cx: &mut TestAppContext) {
    let (ws, cx) = open_files(cx, &library());
    draw(cx, &ws, SIZE);
    let ids = note_ids(&ws, cx);
    let newsletter = ids
        .iter()
        .find(|i| file_of(&ws, cx, i).contains("# Newsletter"))
        .expect("the Newsletter note")
        .clone();
    let parking = ids
        .iter()
        .find(|i| file_of(&ws, cx, i).contains("# Parking"))
        .expect("the Parking note")
        .clone();
    ws.update_in(cx, |w, window, cx| w.open(&newsletter, window, cx));
    cx.run_until_parked();
    draw(cx, &ws, SIZE);
    for title in ["Zed 1", "Zed 2", "Newsletter"] {
        ws.update(cx, |w, cx| {
            if let Some(ed) = w.editor.clone() {
                ed.update(cx, |e, cx| e.set_title(title, cx));
            }
        });
        let_writes_land(&ws, cx);
        assert!(
            file_of(&ws, cx, &parking).contains(&format!("[[{title}]]")),
            "after the rename to {title} the link in Parking is: {}",
            file_of(&ws, cx, &parking)
        );
    }
}
