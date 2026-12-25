//! A change arrives in an open note (docs/spec/sync-clash-and-caret.md §4.2 and §2.5): the caret
//! and the selection stay with their words, blocks that did not change keep their ids, and what
//! the editor holds afterwards is what arrived.
use delu_doc::editor::arrive::{Arrival, Side};
use delu_doc::editor::core::{BlockSel, Core, Pos, Selection, TITLE};
use delu_doc::markdown::{parse_file, write_file};
use delu_doc::model::{BlockId, BlockKind, Document};
use delu_doc::store::{ChangedOnDisk, Store};
use proptest::prelude::*;

fn note(body: &str) -> Document {
    parse_file(body, "Trip", None)
}

fn bytes(doc: &Document) -> String {
    write_file(doc, "", None)
}

/// Every block of `doc` in order, containers and table cells included.
fn blocks(doc: &Document) -> Vec<(BlockId, String, bool)> {
    let mut out = vec![];
    doc.for_each_block(|b| out.push((b.id, b.text.text.clone(), b.kind.has_text())));
    out
}

/// The block holding `words`, which has one `|` where the caret is.
fn at(core: &Core, words: &str) -> Pos {
    let (head, tail) = words.split_once('|').expect("a caret mark");
    let all = format!("{head}{tail}");
    if core.doc.title.text == all {
        return Pos::new(TITLE, head.len());
    }
    let id = blocks(&core.doc)
        .into_iter()
        .find(|(_, t, has)| *has && *t == all)
        .unwrap_or_else(|| panic!("no line {all:?}"))
        .0;
    Pos::new(id, head.len())
}

/// The caret's line with `|` in it, or `[clash]` when the caret stands on one.
fn shown(core: &Core, pos: Pos) -> String {
    match core.text_of(pos.block) {
        Some(t) => format!("{}|{}", &t.text[..pos.offset], &t.text[pos.offset..]),
        None if core.is_clash(pos.block) => "[clash]".into(),
        None => format!("[{:?}]", core.block(pos.block).map(|b| &b.kind)),
    }
}

fn arrive(core: &mut Core, new: &str) -> Arrival {
    let arrival = Arrival::between(&core.doc, note(new));
    core.arrive(&arrival);
    arrival
}

/// Where the caret `|` of `words` in `old` stands once `new` has arrived.
fn follows(old: &str, words: &str, new: &str) -> String {
    let mut core = Core::new(note(old));
    core.sel = Selection::caret(at(&core, words));
    arrive(&mut core, new);
    assert!(core.sel.is_collapsed());
    assert_eq!(bytes(&core.doc), bytes(&note(new)));
    shown(&core, core.sel.head)
}

#[test]
fn words_earlier_in_your_line_leave_you_at_the_same_words() {
    assert_eq!(
        follows(
            "A cat sat on the mat.\n",
            "A cat sat |on the mat.",
            "Yesterday a big cat sat on the mat.\n"
        ),
        "Yesterday a big cat sat |on the mat."
    );
    assert_eq!(
        follows(
            "We left early and took the ferry.\n",
            "We left early and took the fer|ry.",
            "We took the ferry.\n"
        ),
        "We took the fer|ry."
    );
}

#[test]
fn a_paragraph_above_leaves_you_in_your_paragraph() {
    assert_eq!(
        follows(
            "Intro.\n\nThe second one.\n",
            "The |second one.",
            "New first.\n\nIntro.\n\nAnother.\n\nThe second one.\n"
        ),
        "The |second one."
    );
}

#[test]
fn a_paragraph_above_and_words_in_your_line_at_once() {
    assert_eq!(
        follows(
            "Intro.\n\nThe second one.\n",
            "The second |one.",
            "Intro.\n\nAnother.\n\nIn truth the second one.\n"
        ),
        "In truth the second |one."
    );
}

#[test]
fn words_exactly_at_the_caret_come_after_it() {
    for (old, words, new, want) in [
        (
            "I think so\n",
            "I think so|",
            "I think so, truly\n",
            "I think so|, truly",
        ),
        (
            "The end.\n",
            "|The end.",
            "Now. The end.\n",
            "|Now. The end.",
        ),
        (
            "one two\n",
            "one |two",
            "one and a half two\n",
            "one |and a half two",
        ),
    ] {
        assert_eq!(follows(old, words, new), want);
    }
    // A word that grew: the caret stays where the typing was.
    assert_eq!(follows("the cat\n", "the cat|", "the cats\n"), "the cat|s");
}

#[test]
fn words_at_the_edge_of_a_selection_stay_outside_it() {
    let mut core = Core::new(note("the brown fox runs\n"));
    let from = at(&core, "the |brown fox runs");
    let to = at(&core, "the brown fox| runs");
    for (anchor, head) in [(from, to), (to, from)] {
        core = Core::new(core.doc.clone());
        core.sel = Selection { anchor, head };
        let mut c = core.clone();
        arrive(&mut c, "the quick brown fox cub runs\n");
        let (s, e) = c.ordered();
        assert_eq!(
            &c.text_of(s.block).unwrap().text[s.offset..e.offset],
            "brown fox"
        );
        assert_eq!(c.sel.anchor == s, anchor == from, "the direction stays");
    }
}

#[test]
fn words_removed_around_the_caret_leave_it_where_they_were() {
    assert_eq!(
        follows(
            "We saw the old red barn today.\n",
            "We saw the old r|ed barn today.",
            "We saw the barn today.\n"
        ),
        "We saw the |barn today."
    );
}

#[test]
fn your_paragraph_removed_puts_you_at_the_end_of_the_one_before() {
    assert_eq!(
        follows(
            "Intro.\n\nGoing away soon.\n\nEnd.\n",
            "Going |away soon.",
            "Intro.\n\nEnd.\n"
        ),
        "Intro.|"
    );
    assert_eq!(
        follows(
            "Going away soon.\n\nThe rest stays.\n",
            "Going |away soon.",
            "The rest stays.\n"
        ),
        "|The rest stays."
    );
}

fn merged(base: &str, ours: &str, theirs: &str) -> String {
    delu_sync::merge_markdown(base, ours, theirs, ("laptop", "phone")).text
}

#[test]
fn your_paragraph_becoming_a_clash_puts_you_on_it() {
    let base = "Intro.\n\nWe packed the old maps.\n\nEnd.\n";
    let ours = "Intro.\n\nWe folded the paper maps.\n\nEnd.\n";
    let theirs = "Intro.\n\nI left every letter by the door.\n\nEnd.\n";
    let new = merged(base, ours, theirs);
    assert_eq!(follows(ours, "We folded |the paper maps.", &new), "[clash]");
}

#[test]
fn a_clash_settled_elsewhere_leaves_you_after_the_kept_words() {
    let base = "Intro.\n\nWe packed the old maps.\n\nEnd.\n";
    let ours = "Intro.\n\nWe folded the paper maps.\n\nEnd.\n";
    let theirs = "Intro.\n\nI left every letter by the door.\n\nEnd.\n";
    let clash = merged(base, ours, theirs);
    for (kept, want) in [
        (ours, "We folded the paper maps.|"),
        (theirs, "I left every letter by the door.|"),
    ] {
        let mut core = Core::new(note(&clash));
        let id = core
            .doc
            .blocks
            .iter()
            .find(|b| matches!(b.kind, BlockKind::Clash(_)))
            .expect("a clash")
            .id;
        core.sel = Selection::caret(Pos::new(id, 0));
        arrive(&mut core, kept);
        assert_eq!(shown(&core, core.sel.head), want);
    }
}

#[test]
fn the_title_keeps_your_place_too() {
    let mut core = Core::new(parse_file("Body.\n", "The long trip", None));
    core.sel = Selection::caret(Pos::new(TITLE, "The long ".len()));
    let arrival = Arrival::between(&core.doc, parse_file("Body.\n", "Our very long trip", None));
    core.arrive(&arrival);
    assert_eq!(shown(&core, core.sel.head), "Our very long |trip");
    assert!(arrival.touches(TITLE));
}

#[test]
fn a_paragraph_split_or_joined_keeps_you_at_your_words() {
    assert_eq!(
        follows(
            "The first part is here. The second part is there.\n",
            "The first part is here. The second |part is there.",
            "The first part is here.\n\nThe second part is there.\n"
        ),
        "The second |part is there."
    );
    assert_eq!(
        follows(
            "The first part is here.\n\nThe second part is there.\n",
            "The second |part is there.",
            "The first part is here. The second part is there.\n"
        ),
        "The first part is here. The second |part is there."
    );
}

#[test]
fn a_paragraph_moved_takes_you_with_it() {
    assert_eq!(
        follows(
            "Alpha one.\n\nBravo two.\n\nCharlie three.\n",
            "Charlie |three.",
            "Charlie three.\n\nAlpha one.\n\nBravo two.\n"
        ),
        "Charlie |three."
    );
    // Moved and edited in the same change.
    assert_eq!(
        follows(
            "Alpha one.\n\nBravo two.\n\nWe will take the night train home.\n",
            "We will take the night |train home.",
            "We will take the late night train home.\n\nAlpha one.\n\nBravo two.\n"
        ),
        "We will take the late night |train home."
    );
}

#[test]
fn lists_quotes_code_and_cells_keep_you_too() {
    for (old, words, new, want) in [
        (
            "- apples\n- pears\n",
            "pea|rs",
            "- figs\n- apples\n- ripe pears\n",
            "ripe pea|rs",
        ),
        (
            "> stay where you are\n",
            "stay where |you are",
            "> please stay where you are\n",
            "please stay where |you are",
        ),
        (
            "```\nlet a = 1;\nlet b = 2;\n```\n",
            "let a = 1;\nlet |b = 2;",
            "```\nlet z = 0;\nlet a = 1;\nlet b = 2;\n```\n",
            "let z = 0;\nlet a = 1;\nlet |b = 2;",
        ),
        (
            "| Day | Ferry |\n| --- | --- |\n| Monday | noon |\n",
            "Mon|day",
            "| Day | Ferry |\n| --- | --- |\n| Sunday | dusk |\n| Monday | noon |\n",
            "Mon|day",
        ),
        (
            "Plain words here.\n",
            "Plain |words here.",
            "## Plain words here.\n",
            "Plain |words here.",
        ),
    ] {
        assert_eq!(follows(old, words, new), want, "{new:?}");
    }
}

#[test]
fn other_carets_and_a_block_selection_go_with_their_blocks() {
    let mut core = Core::new(note("one here\n\ntwo here\n"));
    let first = at(&core, "one |here");
    let second = at(&core, "two |here");
    core.sel = Selection::caret(first);
    assert!(core.add_caret(second));
    arrive(&mut core, "a new line\n\nstill one here\n\nand two here\n");
    assert_eq!(shown(&core, core.sel.head), "still one |here");
    let other = core.extras().first().expect("the second caret stays").head;
    assert_eq!(shown(&core, other), "and two |here");

    let mut core = Core::new(note("alpha\n\nbravo\n\ncharlie\n"));
    let (b, c) = (at(&core, "|bravo").block, at(&core, "|charlie").block);
    core.block_sel = Some(BlockSel { anchor: b, head: c });
    arrive(&mut core, "new\n\nalpha\n\nbravo\n\ncharlie\n");
    assert_eq!(core.block_sel, Some(BlockSel { anchor: b, head: c }));
    arrive(&mut core, "new\n\nalpha\n\nbravo\n");
    assert_eq!(core.block_sel, None, "one of its ends is gone");
}

#[test]
fn a_range_in_your_line_is_moved_with_its_words() {
    let core = Core::new(note("write the word here\n"));
    let id = at(&core, "|write the word here").block;
    let arrival = Arrival::between(&core.doc, note("please write the word here\n"));
    let (start, end) = (
        arrival.map(Pos::new(id, 10), Side::Right),
        arrival.map(Pos::new(id, 14), Side::Left),
    );
    assert_eq!((start.block, start.offset, end.offset), (id, 17, 21));
}

#[test]
fn untouched_blocks_keep_their_ids() {
    let old =
        "# Head\n\nOne.\n\n- two\n- three\n\n> four\n\n| a | b |\n| - | - |\n| c | d |\n\nFive.\n";
    let new = "# Head\n\nNew.\n\nOne.\n\n- two\n- three changed\n\n> four\n\n| a | b |\n| - | - |\n| c | d |\n\nFive.\n";
    let mut core = Core::new(note(old));
    let before = blocks(&core.doc);
    let arrival = arrive(&mut core, new);
    let after = blocks(&core.doc);
    for (id, text, _) in &before {
        assert!(
            after.iter().any(|(i, _, _)| i == id),
            "{text:?} has a new id"
        );
        if text != "three" {
            assert!(!arrival.touches(*id), "{text:?} did not change");
        } else {
            assert!(arrival.touches(*id));
        }
    }
    assert_eq!(after.len(), before.len() + 1);
}

/// Too much to compare in one go: a note rewritten throughout, and one very long paragraph.
#[test]
fn a_large_change_still_keeps_your_place() {
    let line = |n: usize| format!("Item{n} {}.", "of the long list ".repeat(20));
    let old: Vec<String> = (0..60).map(line).collect();
    let new: Vec<String> = (0..60).rev().map(|n| format!("Now {}", line(n))).collect();
    let words = old[7].replacen("Item7 of", "Item7 |of", 1);
    let want = format!("Now {words}");
    assert_eq!(
        follows(
            &format!("{}\n", old.join("\n\n")),
            &words,
            &format!("{}\n", new.join("\n\n"))
        ),
        want
    );
    let sentences: String = (0..900)
        .map(|n| format!("Sentence {n} is here. "))
        .collect();
    let long = sentences.trim_end();
    let words = long.replacen("Sentence 500 is", "Sentence 500 |is", 1);
    let changed = format!("First of all. {long}\n");
    assert_eq!(
        follows(&format!("{long}\n"), &words, &changed),
        format!("First of all. {words}")
    );
}

#[test]
fn two_windows_on_one_change_get_the_same_ids() {
    let core = Core::new(note("One.\n\nTwo.\n"));
    let new = note("Zero.\n\nOne.\n\nTwo changed.\n");
    let mut a = core.clone();
    let mut b = core.clone();
    a.arrive(&Arrival::between(&a.doc, new.clone()));
    b.arrive(&Arrival::between(&b.doc, new));
    assert_eq!(a.doc, b.doc);
}

/// A change that is left to wait keeps the baseline, so the editor's next save is still refused
/// and the outside words are not written over.
#[test]
fn a_change_left_waiting_is_never_written_over() {
    let dir = delu_doc::test_dir::test_dir("delu-arrive");
    let path = dir.join("Note.md");
    std::fs::write(&path, "We took the ferry.\n").expect("note");
    let mut store = Store::open_at(dir.clone()).expect("library");
    let id = store
        .list()
        .into_iter()
        .find(|e| e.meta.rel == "Note.md")
        .expect("listed")
        .id;
    let mine = store.load_for_edit(&id, false).expect("opened");
    std::fs::write(&path, "Then we took the ferry.\n").expect("written by another program");
    let mut seen = None;
    let left = store.refresh_external_if(&id, |new| {
        seen = Some(new.blocks[0].text.text.clone());
        false
    });
    assert!(left.expect("read").is_none());
    assert_eq!(seen.as_deref(), Some("Then we took the ferry."));
    let refused = store.save_editor(&id, &mine).expect_err("changed on disk");
    assert!(
        refused.downcast_ref::<ChangedOnDisk>().is_some(),
        "{refused}"
    );
    let held = std::fs::read_to_string(&path).expect("read");
    assert_eq!(held, "Then we took the ferry.\n");
    // Reading a text as the file would be changes nothing either.
    let read = store.read_as(&id, "Other words.\n").expect("read");
    assert_eq!(read.blocks[0].text.text, "Other words.");
    assert!(store.save_editor(&id, &mine).is_err());
    // Taken, it is the new baseline.
    let took = store
        .refresh_external(&id)
        .expect("read")
        .expect("a change");
    store.save_editor(&id, &took).expect("saved");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A library of the notes `files`, the first of them open in an editor.
fn open_first(name: &str, files: &[(&str, &str)]) -> (std::path::PathBuf, Store, String, Document) {
    let dir = delu_doc::test_dir::test_dir(name);
    for (file, body) in files {
        std::fs::write(dir.join(file), body).expect("note");
    }
    let mut store = Store::open_at(dir.clone()).expect("library");
    let id = store
        .list()
        .into_iter()
        .find(|e| e.meta.rel == files[0].0)
        .expect("listed")
        .id;
    let doc = store.load_for_edit(&id, false).expect("opened");
    (dir, store, id, doc)
}

/// Renaming a linked note rewrites the link in the open one. A change that waits is in that file
/// too: the next save still finds it.
#[test]
fn a_waiting_change_survives_a_link_rewritten_by_a_rename() {
    let files = [
        ("Note.md", "See [the plan](Plan.md).\n"),
        ("Plan.md", "Plan.\n"),
    ];
    let (dir, mut store, id, mine) = open_first("delu-arrive-relink", &files);
    std::fs::write(
        dir.join("Note.md"),
        "See [the plan](Plan.md).\n\nFrom the phone.\n",
    )
    .expect("another device");
    assert!(
        store
            .refresh_external_if(&id, |_| false)
            .expect("read")
            .is_none()
    );
    let plan = store
        .list()
        .into_iter()
        .find(|e| e.meta.rel == "Plan.md")
        .expect("listed")
        .id;
    store.rename(&plan, "Route").expect("renamed");
    let held = std::fs::read_to_string(dir.join("Note.md")).expect("read");
    assert!(held.contains("Route.md"), "the link is rewritten: {held:?}");

    let saved = store.save_editor(&id, &mine);
    let held = std::fs::read_to_string(dir.join("Note.md")).expect("read");
    assert!(held.contains("From the phone."), "{saved:?}: {held:?}");
    assert!(saved.is_err(), "the merge takes it");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A merge whose write fails leaves the baseline where it was, so the next save does not write
/// over the change the merge was for.
#[cfg(unix)]
#[test]
fn a_merge_that_cannot_be_written_leaves_the_change_to_be_found() {
    use std::os::unix::fs::PermissionsExt as _;
    let (dir, mut store, id, mine) = open_first("delu-arrive-merge", &[("Note.md", "Mine.\n")]);
    let path = dir.join("Note.md");
    let disk = "Mine.\n\nFrom the phone.\n";
    std::fs::write(&path, disk).expect("another device");
    let mode = |m| std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(m));
    mode(0o555).expect("read only");
    let merged = store.adopt_merged(&id, "Mine, merged.\n\nFrom the phone.\n", disk);
    mode(0o755).expect("writable");
    assert!(merged.is_err(), "nothing can be written there");

    let saved = store.save_editor(&id, &mine);
    assert!(saved.is_err(), "{saved:?}");
    assert_eq!(std::fs::read_to_string(&path).expect("read"), disk);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Two changes one after the other: the caret is at its words after both.
#[test]
fn two_changes_in_a_row_keep_you_at_your_words() {
    let mut core = Core::new(note("We took the ferry.\n"));
    core.sel = Selection::caret(at(&core, "We took |the ferry."));
    for body in [
        "Zero.\n\nWe took the ferry.\n",
        "Zero.\n\nThen we took the old ferry.\n",
    ] {
        core.arrive(&Arrival::between(&core.doc, note(body)));
    }
    core.insert_text("§");
    assert!(
        bytes(&core.doc).contains("Then we took §the old ferry."),
        "{:?}",
        bytes(&core.doc)
    );
}

/// The empty line made with Enter is not in the file, so no reading of the file has it. It stays
/// with the caret in it, whatever arrives around it, and stays once however often.
#[test]
fn an_empty_line_at_the_end_stays_after_the_line_it_followed() {
    let mut core = Core::new(note("One.\n\nHello.\n"));
    core.sel = Selection::caret(at(&core, "Hello.|"));
    core.enter();
    let new_line = core.sel.head.block;
    // The last is what another program makes of the file once the line is saved in it.
    for (body, owed) in [
        ("Zero.\n\nOne.\n\nHello.\n", false),
        ("Zero.\n\nOne.\n\nHello.\n", false),
        ("Zero.\n\nOne.\n\nHello there.\n\nFrom the phone.\n", true),
        ("Hello there.\n\n&nbsp;\n\nFrom the phone.\n", false),
    ] {
        let arrival = Arrival::between(&core.doc, note(body));
        assert_eq!(arrival.owes_save(), owed, "{body:?}");
        core.arrive(&arrival);
        assert_eq!(core.sel.head.block, new_line, "{body:?}");
    }
    core.insert_text("Next");
    assert_eq!(
        bytes(&core.doc),
        "Hello there.\n\nNext\n\nFrom the phone.\n"
    );
}

const WORDS: [&str; 12] = [
    "the", "a", "maps", "ferry", "we", "took", "old", "I", "cat.", "and,", "東京", "é",
];

/// The bytes and block of every pair of two versions, in order.
fn pairs(doc: &Document) -> Vec<(BlockId, String)> {
    let mut out = vec![];
    doc.for_each_block(|b| {
        if let BlockKind::Clash(c) = &b.kind {
            out.push((b.id, c.raw().to_owned()));
        }
    });
    out
}

#[test]
fn a_change_round_an_open_pair_neither_settles_nor_splits_it() {
    let pair = "<!-- delu-clash -->\nOurs here.\n<!-- delu-clash-also -->\nTheirs there.\n<!-- /delu-clash -->";
    let newer = pair.replace("here", "now").replace("there", "then");
    let old = format!("Intro.\n\n{pair}\n\nTail.\n");
    let changes = [
        format!("Intro, longer.\n\n{pair}\n\nTail.\n"),
        format!("Intro.\n\n{newer}\n\n{pair}\n\nTail.\n"),
        format!("{pair}\n\nOurs here. Theirs there.\n\nTail.\n"),
        format!("Tail.\n\n{pair}\n"),
        format!("Intro.\n\n- Item.\n\n{pair}\n\n{newer}\n"),
    ];
    for new in changes {
        let mut core = Core::new(note(&old));
        let (id, raw) = pairs(&core.doc).remove(0);
        let arrival = arrive(&mut core, &new);
        assert!(pairs(&core.doc).contains(&(id, raw)), "{new:?}");
        assert_eq!(pairs(&core.doc).len(), pairs(&note(&new)).len(), "{new:?}");
        assert!(!arrival.touches(id), "{new:?}");
    }
}

fn words() -> impl Strategy<Value = String> {
    proptest::collection::vec(proptest::sample::select(&WORDS[..]), 1..8).prop_map(|w| w.join(" "))
}

fn block() -> impl Strategy<Value = String> {
    prop_oneof![
        6 => words(),
        1 => words().prop_map(|w| format!("## {w}")),
        1 => words().prop_map(|w| format!("- {w}")),
        1 => (words(), words()).prop_map(|(a, b)| format!("- {a}\n    - {b}")),
        1 => words().prop_map(|w| format!("> {w}")),
        1 => words().prop_map(|w| format!("```\n{w}\n```")),
        1 => (words(), words()).prop_map(|(a, b)| format!("| {a} | b |\n| - | - |\n| {b} | d |")),
        1 => Just("---".to_string()),
        1 => Just("![x](a.png)".to_string()),
        1 => (words(), words()).prop_map(|(a, b)| {
            format!("<!-- delu-clash -->\n{a}\n<!-- delu-clash-also -->\n{b}\n<!-- /delu-clash -->")
        }),
    ]
}

fn body() -> impl Strategy<Value = Vec<String>> {
    proptest::collection::vec(block(), 0..7)
}

fn joined(blocks: &[String]) -> String {
    format!("{}\n", blocks.join("\n\n"))
}

/// A note and another made from it, so that most of both is shared.
fn pair() -> impl Strategy<Value = (String, String)> {
    let change = (0..5u8, any::<prop::sample::Index>(), block(), words());
    (body(), proptest::collection::vec(change, 0..5), body()).prop_map(|(old, changes, other)| {
        let mut new = old.clone();
        for (kind, at, block, word) in changes {
            if new.is_empty() {
                new.push(block);
                continue;
            }
            let i = at.index(new.len());
            match kind {
                0 => new.insert(i, block),
                1 => drop(new.remove(i)),
                2 => new[i] = format!("{} {word}", new[i]),
                3 => new[i] = block,
                _ => {
                    let moved = new.remove(i);
                    new.push(moved);
                }
            }
        }
        if other.len() == 6 {
            new = other;
        }
        (joined(&old), joined(&new))
    })
}

/// A place a caret can be in `doc`, picked by two indexes.
fn place(core: &Core, block: prop::sample::Index, offset: prop::sample::Index) -> Pos {
    let units = core.units();
    let unit = units[block.index(units.len())];
    let Some(text) = core.text_of(unit.id) else {
        return Pos::new(unit.id, 0);
    };
    let mut at = offset.index(text.len() + 1);
    while !text.text.is_char_boundary(at) {
        at -= 1;
    }
    Pos::new(unit.id, at)
}

type Spot = (prop::sample::Index, prop::sample::Index);

proptest! {
    #![proptest_config(ProptestConfig::with_cases(600))]

    #[test]
    fn arriving_gives_the_same_note(
        (old, new) in pair(),
        spots in any::<(Spot, Spot)>(),
    ) {
        let mut core = Core::new(note(&old));
        core.sel = Selection {
            anchor: place(&core, spots.0 .0, spots.0 .1),
            head: place(&core, spots.1 .0, spots.1 .1),
        };
        let before = core.clone();
        let arrival = arrive(&mut core, &new);
        prop_assert_eq!(bytes(&core.doc), bytes(&note(&new)));
        // Every place there was goes to a place there is.
        let mut old_places = vec![(TITLE, before.doc.title.text.clone())];
        old_places.extend(blocks(&before.doc).into_iter().map(|b| (b.0, b.1)));
        for (id, text) in old_places {
            for (offset, side) in (0..=text.len())
                .filter(|&o| text.is_char_boundary(o))
                .flat_map(|o| [(o, Side::Left), (o, Side::Right)])
            {
                let to = arrival.map(Pos::new(id, offset), side);
                let there = core.text_of(to.block);
                prop_assert!(
                    there.map_or_else(
                        || core.block(to.block).is_some() && to.offset == 0,
                        |t| t.text.is_char_boundary(to.offset),
                    ),
                    "{:?} of {:?} went to {:?}", offset, text, to
                );
            }
        }
        // The selection is always somewhere a caret can be.
        for pos in [core.sel.anchor, core.sel.head] {
            match core.text_of(pos.block) {
                Some(t) => prop_assert!(t.text.is_char_boundary(pos.offset)),
                None => prop_assert!(core.block(pos.block).is_some()),
            }
        }
        let mut ids: Vec<BlockId> = blocks(&core.doc).into_iter().map(|b| b.0).collect();
        ids.sort_unstable();
        ids.dedup();
        prop_assert_eq!(ids.len(), blocks(&core.doc).len(), "an id is used twice");
        // Typing goes on working: the letter is in the note, and no version of a clash is taken.
        let clashes = |c: &Core| {
            let mut out = vec![];
            c.doc.for_each_block(|b| {
                if let BlockKind::Clash(clash) = &b.kind {
                    out.push(clash.raw().to_owned());
                }
            });
            out
        };
        let had = clashes(&core);
        if core.sel.is_collapsed() {
            core.insert_text("§");
            let kept = bytes(&core.doc).contains('§') || core.doc.title.text.contains('§');
            prop_assert!(kept, "the letter is gone");
            prop_assert_eq!(clashes(&core), had);
        }
    }

    /// Words typed here while another device changes other paragraphs: the caret is still after
    /// them, so the next letter joins them.
    #[test]
    fn typing_goes_on_where_it_was_through_any_change_to_other_paragraphs(
        above in body(),
        above_new in body(),
        below in body(),
        below_new in body(),
        typed in words(),
        cut in any::<prop::sample::Index>(),
    ) {
        let mine = format!("Zq {typed} qZ");
        let whole = |a: &[String], b: &[String]| {
            // A rule on the first line would open front matter.
            let mut all = vec!["Top.".to_string()];
            all.extend_from_slice(a);
            all.push(mine.clone());
            all.extend_from_slice(b);
            joined(&all)
        };
        let mut core = Core::new(note(&whole(&above, &below)));
        let id = blocks(&core.doc).into_iter().find(|b| b.1 == mine).expect("mine").0;
        let mut offset = cut.index(mine.len() + 1);
        while !mine.is_char_boundary(offset) {
            offset -= 1;
        }
        core.sel = Selection::caret(Pos::new(id, offset));
        arrive(&mut core, &whole(&above_new, &below_new));
        prop_assert_eq!(core.sel, Selection::caret(Pos::new(id, offset)));
    }

    /// The same when both changes are in the caret's own paragraph, at random moments: the letters
    /// typed stay together and in order.
    #[test]
    fn letters_typed_between_arrivals_stay_together(
        changes in proptest::collection::vec((words(), words(), any::<bool>()), 1..6),
    ) {
        let mut before = String::from("Start.");
        let mut after = String::from("Finish.");
        let mut typed = String::new();
        let mut core = Core::new(note(&format!("{before} Zq {after}\n")));
        let id = core.units()[1].id;
        core.sel = Selection::caret(Pos::new(id, before.len() + " Zq".len()));
        for (i, (early, late, type_first)) in changes.into_iter().enumerate() {
            let letter = char::from(b'A' + i as u8);
            if type_first {
                core.insert_text(&letter.to_string());
                typed.push(letter);
            }
            before = format!("{early} {before}");
            after = format!("{after} {late}");
            arrive(&mut core, &format!("{before} Zq{typed} {after}\n"));
            if !type_first {
                core.insert_text(&letter.to_string());
                typed.push(letter);
            }
            let text = &core.text_of(core.sel.head.block).expect("a line").text;
            prop_assert_eq!(text, &format!("{before} Zq{typed} {after}"));
            prop_assert_eq!(&text[..core.sel.head.offset], format!("{before} Zq{typed}"));
        }
    }
}
