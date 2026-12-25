//! Undo after a change arrives (docs/spec/sync-clash-and-caret.md §4.3 and §2.6): it takes back
//! what was typed here and never what arrived.
use delu_doc::editor::arrive::Arrival;
use delu_doc::editor::core::{Core, DropPlace, Pos, Selection};
use delu_doc::markdown::{parse_file, write_file};
use delu_doc::model::{BlockId, BlockKind, Document};
use delu_doc::store::Store;
use proptest::prelude::*;

fn note(body: &str) -> Document {
    parse_file(body, "Trip", None)
}

fn text(core: &Core) -> String {
    write_file(&core.doc, "", None).trim_end().to_owned()
}

fn open(body: &str) -> Core {
    Core::new(note(body))
}

fn arrive(core: &mut Core, new: &str) {
    let arrival = Arrival::between(&core.doc, note(new));
    core.arrive(&arrival);
}

/// The block that reads `words`.
fn block(core: &Core, words: &str) -> BlockId {
    let mut found = None;
    core.doc.for_each_block(|b| {
        if b.text.text == words {
            found = Some(b.id);
        }
    });
    found.unwrap_or_else(|| panic!("no block reads {words:?} in {:?}", text(core)))
}

/// Puts the caret at the `|` of `at`, a block's words.
fn caret(core: &mut Core, at: &str) {
    let (before, after) = at.split_once('|').expect("a caret mark");
    let id = block(core, &format!("{before}{after}"));
    core.break_coalescing();
    core.sel = Selection::caret(Pos::new(id, before.len()));
}

/// Types `words` at the `|` of `at`, as one step.
fn type_at(core: &mut Core, at: &str, words: &str) {
    caret(core, at);
    core.insert_text(words);
}

/// Deletes the block that reads `words`, as one step.
fn delete(core: &mut Core, words: &str) {
    let id = block(core, words);
    core.break_coalescing();
    core.delete_block(id);
}

/// No two blocks of the note share an id.
fn one_of_each(core: &Core) -> bool {
    let mut seen = std::collections::HashSet::new();
    let mut ok = true;
    core.doc.for_each_block(|b| ok &= seen.insert(b.id));
    ok
}

fn undo_all(core: &mut Core) -> String {
    while core.undo() {
        assert!(!core.doc.blocks.is_empty(), "a note with no block");
        assert!(
            one_of_each(core),
            "two blocks with one id: {:?}",
            text(core)
        );
    }
    text(core)
}

fn redo_all(core: &mut Core) -> String {
    while core.redo() {}
    text(core)
}

#[test]
fn undo_after_an_arrival_takes_back_only_mine() {
    let mut core = open("Alpha.\n\nBeta.\n");
    type_at(&mut core, "Alpha.|", " Mine.");
    arrive(&mut core, "Alpha. Mine.\n\nBeta, theirs.\n");
    assert!(core.undo());
    assert_eq!(text(&core), "Alpha.\n\nBeta, theirs.");
    assert!(core.redo());
    assert_eq!(text(&core), "Alpha. Mine.\n\nBeta, theirs.");
}

#[test]
fn their_words_in_my_paragraph_stay_through_undo_and_redo() {
    let mut core = open("Alpha.\n");
    type_at(&mut core, "Alpha.|", " Mine.");
    arrive(&mut core, "First. Alpha. Mine. Last.\n");
    assert!(core.undo());
    assert_eq!(text(&core), "First. Alpha. Last.");
    assert!(core.redo());
    assert_eq!(text(&core), "First. Alpha. Mine. Last.");
}

#[test]
fn a_redo_step_takes_the_arrival_too() {
    let mut core = open("Alpha.\n\nBeta.\n");
    type_at(&mut core, "Alpha.|", " Mine.");
    assert!(core.undo());
    arrive(&mut core, "Alpha.\n\nBeta, theirs.\n");
    assert!(core.redo());
    assert_eq!(text(&core), "Alpha. Mine.\n\nBeta, theirs.");
}

#[test]
fn a_step_that_does_nothing_is_dropped() {
    let mut core = open("One.\n\nThe cat.\n");
    type_at(&mut core, "One.|", " Two.");
    type_at(&mut core, "The cat.|", " Big.");
    // They rewrote what was typed last: undoing it would change nothing.
    arrive(&mut core, "One. Two.\n\nThe cat. Huge.\n");
    assert!(core.undo());
    assert_eq!(text(&core), "One.\n\nThe cat. Huge.", "the step before it");
    assert!(!core.can_undo());

    let mut core = open("The cat.\n");
    type_at(&mut core, "The cat.|", " Big.");
    assert!(core.undo());
    // They write the very words Redo would bring back.
    arrive(&mut core, "The cat. Big.\n");
    assert!(!core.redo(), "a Redo that does nothing is dropped too");
}

#[test]
fn undo_does_not_unmake_a_clash() {
    let clash = "<!-- delu-clash -->\nThe cat. Mine.\n<!-- delu-clash-also -->\nThe dog.\n<!-- /delu-clash -->";
    let mut core = open("The cat.\n\nTail.\n");
    type_at(&mut core, "Tail.|", " Typed.");
    type_at(&mut core, "The cat.|", " Mine.");
    arrive(&mut core, &format!("{clash}\n\nTail. Typed.\n"));
    assert_eq!(undo_all(&mut core), format!("{clash}\n\nTail."));
}

#[test]
fn undo_after_settling_brings_it_back() {
    let clash =
        "<!-- delu-clash -->\nOurs.\n<!-- delu-clash-also -->\nTheirs.\n<!-- /delu-clash -->";
    let mut core = open(&format!("Intro.\n\n{clash}\n\nTail.\n"));
    core.replace_document(note("Intro.\n\nOurs.\n\nTail.\n"));
    arrive(&mut core, "Intro.\n\nOurs.\n\nTail, theirs.\n");
    assert!(core.undo());
    assert_eq!(text(&core), format!("Intro.\n\n{clash}\n\nTail, theirs."));
}

#[test]
fn a_paragraph_i_deleted_and_they_changed_comes_back_once_with_their_words() {
    let mut core = open("Intro.\n\nThe old plan stands.\n\nTail.\n");
    delete(&mut core, "The old plan stands.");
    // The merge keeps theirs over the delete.
    arrive(
        &mut core,
        "Intro.\n\nThe old plan stands for now.\n\nTail.\n",
    );
    let merged = "Intro.\n\nThe old plan stands for now.\n\nTail.";
    assert_eq!(undo_all(&mut core), merged);
    assert_eq!(redo_all(&mut core), merged);
}

#[test]
fn a_paragraph_they_removed_stays_removed() {
    let mut core = open("Intro.\n\nShared words here.\n\nTail.\n");
    type_at(&mut core, "Shared words here.|", " Typed by me.");
    type_at(&mut core, "Tail.|", " End.");
    arrive(&mut core, "Intro.\n\nTail. End.\n");
    assert!(core.undo());
    assert_eq!(text(&core), "Intro.\n\nTail.");
    assert!(
        !core.can_undo(),
        "nothing left to take back in the gone paragraph"
    );
}

#[test]
fn a_paragraph_the_merge_keeps_for_my_typing_is_kept_in_the_steps() {
    let mut core = open("Intro.\n\nShared words.\n");
    type_at(&mut core, "Shared words.|", " Typed by me.");
    // They removed it; the merge kept it and said so beside it.
    arrive(
        &mut core,
        "Intro.\n\nShared words. Typed by me.\n\nElsewhere.\n",
    );
    assert!(core.undo());
    assert_eq!(text(&core), "Intro.\n\nShared words.\n\nElsewhere.");
}

/// Words the merge takes away with a paragraph they removed are in History.
#[test]
fn my_words_in_a_paragraph_they_removed_are_in_history() {
    let dir = delu_doc::test_dir::test_dir("removed_words_in_history");
    std::fs::write(dir.join("Note.md"), "Intro.\n\nShared.\n").expect("note");
    let mut store = Store::open_at(dir.clone()).expect("library");
    let id = store.list().first().expect("listed").id.clone();
    let mut doc = store.load_for_edit(&id, false).expect("opened");
    doc.blocks[1].text = delu_doc::model::RichText::plain("Shared. Typed by me.");
    store.save_editor(&id, &doc).expect("saved");
    std::fs::write(dir.join("Note.md"), "Intro.\n").expect("another program");
    store.refresh_external(&id).expect("read").expect("changed");
    let held = store.versions(&id).iter().any(|v| {
        store
            .version_text(&id, &v.name)
            .is_ok_and(|t| t.contains("Typed by me."))
    });
    assert!(held);
}

#[test]
fn my_split_is_undone_with_their_words_and_their_removal() {
    let mut core = open("First half. Second half.\n\nTail.\n");
    caret(&mut core, "First half. |Second half.");
    core.enter();
    let mut changed = open(&text(&core));
    let base = text(&changed);
    // Their words in the new paragraph go back with it.
    changed.doc = core.doc.clone();
    arrive(
        &mut core,
        &base.replace("Second half.", "Second half, theirs."),
    );
    assert!(core.undo());
    assert_eq!(text(&core), "First half. Second half, theirs.\n\nTail.");

    let mut core = open("First half. Second half.\n\nTail.\n");
    caret(&mut core, "First half. |Second half.");
    core.enter();
    arrive(&mut core, "First half. \n\nTail.\n");
    undo_all(&mut core);
    assert!(!text(&core).contains("Second"), "{:?}", text(&core));
    assert_eq!(text(&core).matches("First half.").count(), 1);
}

#[test]
fn my_join_is_undone_without_doubling_their_words() {
    let mut core = open("One two.\n\nThree four.\n");
    caret(&mut core, "|Three four.");
    core.backspace();
    arrive(&mut core, "One two.Three four, theirs.\n");
    undo_all(&mut core);
    let now = text(&core);
    assert_eq!(now.matches("theirs").count(), 1, "{now:?}");
    assert_eq!(now.matches("One two.").count(), 1, "{now:?}");
    assert_eq!(now.matches("Three four").count(), 1, "{now:?}");
}

#[test]
fn their_split_and_join_double_no_word() {
    let mut core = open("Alpha beta. Gamma delta.\n\nOmega.\n");
    type_at(&mut core, "Alpha beta. Gamma delta.|", " Typed.");
    arrive(&mut core, "Alpha beta.\n\nGamma delta. Typed.\n\nOmega.\n");
    let now = undo_all(&mut core);
    assert_eq!(now.matches("Gamma delta.").count(), 1, "{now:?}");
    assert_eq!(now.matches("Alpha beta.").count(), 1, "{now:?}");

    let mut core = open("Alpha beta.\n\nGamma delta.\n");
    type_at(&mut core, "Gamma delta.|", " Typed.");
    arrive(&mut core, "Alpha beta. Gamma delta. Typed.\n");
    let now = undo_all(&mut core);
    assert_eq!(now.matches("Gamma delta.").count(), 1, "{now:?}");
    assert_eq!(now.matches("Alpha beta.").count(), 1, "{now:?}");
}

#[test]
fn a_paragraph_i_moved_and_they_changed_is_never_doubled() {
    let mut core = open("Walk the dog at noon.\n\nBuy bread.\n\nTail.\n");
    let (moved, after) = (block(&core, "Walk the dog at noon."), block(&core, "Tail."));
    core.break_coalescing();
    assert!(core.move_blocks(&[moved], after, DropPlace::After));
    arrive(&mut core, "Buy bread.\n\nTail.\n\nWalk the dog at one.\n");
    let now = undo_all(&mut core);
    assert_eq!(now.matches("Walk the dog").count(), 1, "{now:?}");
    assert!(now.contains("at one") && !now.contains("noon"), "{now:?}");
}

#[test]
fn a_paragraph_i_moved_and_they_removed_stays_removed() {
    let mut core = open(
        "Walk the dog.

Buy bread.

Tail.
",
    );
    let (moved, after) = (block(&core, "Walk the dog."), block(&core, "Tail."));
    core.break_coalescing();
    assert!(core.move_blocks(&[moved], after, DropPlace::After));
    arrive(
        &mut core,
        "Buy bread.

Tail.
",
    );
    assert_eq!(
        undo_all(&mut core),
        "Buy bread.

Tail."
    );
}

#[test]
fn a_paragraph_i_moved_and_they_joined_to_another_loses_no_word() {
    let mut core = open(
        "Apples ripen.

Boats sail.

Cranes lift.

Dogs dig.
",
    );
    let (moved, after) = (block(&core, "Cranes lift."), block(&core, "Apples ripen."));
    core.break_coalescing();
    assert!(core.move_blocks(&[moved], after, DropPlace::Before));
    arrive(
        &mut core,
        "Cranes lift. Apples ripen.

Dogs dig.
",
    );
    let now = undo_all(&mut core);
    for word in ["Apples", "ripen", "Cranes", "lift", "Dogs", "dig"] {
        assert_eq!(now.matches(word).count(), 1, "{word}: {now:?}");
    }
    assert!(!now.contains("Boats"), "{now:?}");
}

#[test]
fn formatting_follows_the_same_rule() {
    let mut core = open("The cat sat.\n");
    type_at(&mut core, "The cat sat.|", " Mine.");
    arrive(&mut core, "The **cat** sat. Mine.\n");
    assert!(core.undo());
    assert_eq!(text(&core), "The **cat** sat.");
}

#[test]
fn a_history_given_back_after_a_reload_takes_an_arrival() {
    let mut core = open("Alpha.\n\nBeta.\n");
    type_at(&mut core, "Alpha.|", " Mine.");
    let history = core.take_history();
    // The note opened again: the same file, every block with a new id.
    let mut again = open(&text(&core));
    again.give_history(history);
    arrive(
        &mut again,
        "Alpha. Mine.\n\nBeta, theirs.\n\nNew, theirs.\n",
    );
    assert!(again.undo());
    assert_eq!(text(&again), "Alpha.\n\nBeta, theirs.\n\nNew, theirs.");
}

#[test]
fn a_rename_that_relinks_the_note_reaches_every_step() {
    let mut core = open("See [the plan](Plan.md).\n\nAlso [it](Plan.md).\n\nTail.\n");
    type_at(&mut core, "Tail.|", " Typed.");
    delete(&mut core, "Also it.");
    let mut relinks = delu_doc::store::Relinks::default();
    relinks.files.insert("Plan.md".into(), "New.md".into());
    assert!(core.relink(&relinks));
    let now = undo_all(&mut core);
    assert!(!now.contains("Plan.md"), "{now:?}");
    assert_eq!(now.matches("New.md").count(), 2, "{now:?}");
}

#[test]
fn history_stays_within_its_limit_after_an_arrival() {
    let body = "Cities copy the same parking quota from each other. ".repeat(40);
    let mut core = open(&format!("{}Tail.\n", format!("{body}\n\n").repeat(60)));
    for n in 0..300 {
        type_at(&mut core, &format!("Tail.{}|", " x".repeat(n)), " x");
    }
    let added = format!("{body}\n\n").repeat(400);
    let now = text(&core);
    arrive(&mut core, &format!("{added}{now}\n"));
    let history = core.take_history();
    assert!(history.bytes() <= 32 << 20, "{}", history.bytes());
    assert!(!history.is_empty());
}

/// What is done on this device, each a step of its own.
#[derive(Clone, Debug)]
enum Mine {
    Type(prop::sample::Index, prop::sample::Index),
    DeleteWord(prop::sample::Index, prop::sample::Index),
    Split(prop::sample::Index, prop::sample::Index),
    Join(prop::sample::Index),
    DeleteBlock(prop::sample::Index),
    Move(prop::sample::Index, prop::sample::Index),
}

/// What the other device did, as the file that arrives has it.
#[derive(Clone, Debug)]
enum Theirs {
    Add(prop::sample::Index, prop::sample::Index),
    Remove(prop::sample::Index, prop::sample::Index),
    Change(prop::sample::Index, prop::sample::Index),
    AddLine(prop::sample::Index),
    RemoveLine(prop::sample::Index),
    Split(prop::sample::Index, prop::sample::Index),
    Join(prop::sample::Index),
}

#[derive(Clone, Debug)]
enum Act {
    Mine(Mine),
    Theirs(Vec<Theirs>),
    Undo,
    Redo,
}

fn index() -> impl Strategy<Value = prop::sample::Index> {
    any::<prop::sample::Index>()
}

fn mine() -> impl Strategy<Value = Mine> {
    prop_oneof![
        4 => (index(), index()).prop_map(|(a, b)| Mine::Type(a, b)),
        2 => (index(), index()).prop_map(|(a, b)| Mine::DeleteWord(a, b)),
        1 => (index(), index()).prop_map(|(a, b)| Mine::Split(a, b)),
        1 => index().prop_map(Mine::Join),
        1 => index().prop_map(Mine::DeleteBlock),
        1 => (index(), index()).prop_map(|(a, b)| Mine::Move(a, b)),
    ]
}

fn theirs() -> impl Strategy<Value = Theirs> {
    prop_oneof![
        3 => (index(), index()).prop_map(|(a, b)| Theirs::Add(a, b)),
        1 => (index(), index()).prop_map(|(a, b)| Theirs::Remove(a, b)),
        1 => (index(), index()).prop_map(|(a, b)| Theirs::Change(a, b)),
        1 => index().prop_map(Theirs::AddLine),
        1 => index().prop_map(Theirs::RemoveLine),
        1 => (index(), index()).prop_map(|(a, b)| Theirs::Split(a, b)),
        1 => index().prop_map(Theirs::Join),
    ]
}

fn act() -> impl Strategy<Value = Act> {
    prop_oneof![
        5 => mine().prop_map(Act::Mine),
        2 => prop::collection::vec(theirs(), 1..4).prop_map(Act::Theirs),
        1 => Just(Act::Undo),
        1 => Just(Act::Redo),
    ]
}

/// Lines of words, every word its own.
fn lines(doc: &Document) -> Vec<Vec<String>> {
    let mut out = vec![];
    doc.for_each_block(|b| {
        if matches!(b.kind, BlockKind::Text) {
            out.push(b.text.text.split_whitespace().map(str::to_owned).collect());
        }
    });
    out
}

fn words(core: &Core) -> Vec<String> {
    lines(&core.doc).concat()
}

/// The `n`th word's place in the line: the byte after it.
fn after(line: &str, n: usize) -> usize {
    line.split_inclusive(' ').take(n).map(str::len).sum()
}

fn run_mine(core: &mut Core, op: &Mine, next: &mut usize) {
    let ids: Vec<(BlockId, String)> = {
        let mut out = vec![];
        core.doc
            .for_each_block(|b| out.push((b.id, b.text.text.clone())));
        out
    };
    let pick = |i: &prop::sample::Index| ids[i.index(ids.len())].clone();
    core.break_coalescing();
    let at = |core: &mut Core, id, offset| core.sel = Selection::caret(Pos::new(id, offset));
    match op {
        Mine::Type(b, w) => {
            let (id, line) = pick(b);
            let n = line.split_inclusive(' ').count();
            at(core, id, after(&line, w.index(n + 1)));
            *next += 1;
            core.insert_text(&format!(" m{next} "));
        }
        Mine::DeleteWord(b, w) => {
            let (id, line) = pick(b);
            let n = line.split_whitespace().count();
            if n > 1 {
                let w = w.index(n);
                let (mut from, mut count) = (0, 0);
                for part in line.split_inclusive(' ') {
                    if !part.trim().is_empty() {
                        if count == w {
                            core.sel = Selection {
                                anchor: Pos::new(id, from),
                                head: Pos::new(id, from + part.len()),
                            };
                            core.delete_selection();
                            return;
                        }
                        count += 1;
                    }
                    from += part.len();
                }
            }
        }
        Mine::Split(b, w) => {
            let (id, line) = pick(b);
            let n = line.split_inclusive(' ').count();
            if n > 1 {
                at(core, id, after(&line, 1 + w.index(n - 1)));
                core.enter();
            }
        }
        Mine::Join(b) => {
            if ids.len() > 1 {
                let (id, _) = ids[1 + b.index(ids.len() - 1)].clone();
                // A space first, so the joined words stay two words.
                core.begin_group();
                at(core, id, 0);
                core.insert_text(" ");
                at(core, id, 0);
                core.backspace();
                core.end_group();
            }
        }
        Mine::DeleteBlock(b) => {
            if ids.len() > 1 {
                let (id, _) = pick(b);
                core.delete_block(id);
            }
        }
        Mine::Move(a, b) => {
            let ((a, _), (b, _)) = (pick(a), pick(b));
            if a != b {
                core.move_blocks(&[a], b, DropPlace::After);
            }
        }
    }
}

fn run_theirs(doc: &Document, ops: &[Theirs], next: &mut usize) -> String {
    let mut all = lines(doc);
    all.retain(|l| !l.is_empty());
    for op in ops {
        let mut word = || {
            *next += 1;
            format!("t{next}")
        };
        if all.is_empty() {
            all.push(vec![word()]);
            continue;
        }
        let at = |i: &prop::sample::Index| i.index(all.len());
        match op {
            Theirs::Add(b, w) => {
                let b = at(b);
                let w = w.index(all[b].len() + 1);
                all[b].insert(w, word());
            }
            Theirs::Remove(b, w) => {
                let b = at(b);
                let w = w.index(all[b].len());
                all[b].remove(w);
            }
            Theirs::Change(b, w) => {
                let b = at(b);
                let w = w.index(all[b].len());
                all[b][w] = word();
            }
            Theirs::AddLine(b) => {
                let b = at(b);
                all.insert(b, vec![word(), word()]);
            }
            Theirs::RemoveLine(b) => {
                let b = at(b);
                all.remove(b);
            }
            Theirs::Split(b, w) => {
                let b = at(b);
                if all[b].len() > 1 {
                    let w = 1 + w.index(all[b].len() - 1);
                    let tail = all[b].split_off(w);
                    all.insert(b + 1, tail);
                }
            }
            Theirs::Join(b) => {
                let b = at(b);
                if b + 1 < all.len() {
                    let tail = all.remove(b + 1);
                    all[b].extend(tail);
                }
            }
        }
        all.retain(|l| !l.is_empty());
    }
    all.iter().map(|l| format!("{}\n\n", l.join(" "))).collect()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(10_000))]

    /// Random typing, deleting, splitting, joining, moving, Undo and Redo here, with changes arriving in
    /// between: undoing everything takes out every word typed here, keeps each word that
    /// arrived exactly once and brings back none that was removed there; redoing everything
    /// gives the note as it stood.
    #[test]
    fn undo_all_then_redo_all_keeps_the_other_devices_words(
        acts in prop::collection::vec(act(), 1..14)
    ) {
        let mut core = open("a1 a2 a3 a4\n\nb1 b2 b3\n\nc1 c2 c3 c4 c5\n");
        let mut next = 0;
        let mut added: Vec<String> = vec![];
        let mut removed: Vec<String> = vec![];
        // Where their change moves words between paragraphs, one of which was moved here, what
        // was typed in it can stay: keeping their words once comes first.
        let moved = acts.iter().any(|a| matches!(a, Act::Mine(Mine::Move(..))));
        for act in &acts {
            match act {
                Act::Mine(op) => run_mine(&mut core, op, &mut next),
                Act::Undo => {
                    core.undo();
                }
                Act::Redo => {
                    core.redo();
                }
                Act::Theirs(ops) => {
                    let before = words(&core);
                    let new = run_theirs(&core.doc, ops, &mut next);
                    arrive(&mut core, &new);
                    let now = words(&core);
                    added.extend(now.iter().filter(|w| !before.contains(w)).cloned());
                    removed.extend(before.into_iter().filter(|w| !now.contains(w)));
                }
            }
        }
        // Redo what Undo left, so there is one note to come back to.
        redo_all(&mut core);
        let (whole, stood) = (words(&core), text(&core));
        undo_all(&mut core);
        let left = words(&core);
        let count = |w: &String| left.iter().filter(|x| *x == w).count();
        for w in &left {
            prop_assert_eq!(count(w), 1, "{} doubled: {:?}", w, left);
            prop_assert!(moved || !w.starts_with('m'), "{} of mine is not undone: {:?}", w, left);
        }
        for w in added.iter().filter(|w| whole.contains(w)) {
            prop_assert_eq!(count(w), 1, "{} of theirs lost: {:?} from {:?}", w, left, whole);
        }
        for w in &removed {
            prop_assert_eq!(count(w), 0, "{} came back: {:?}", w, left);
        }
        redo_all(&mut core);
        prop_assert_eq!(text(&core), stood);
    }
}
