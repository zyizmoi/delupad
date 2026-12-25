//! Review of the arrival of a change in an open note: ways a word or the caret could be lost.
use delu_doc::editor::arrive::{Arrival, Side};
use delu_doc::editor::core::{Core, Pos, Selection, TITLE};
use delu_doc::markdown::parse_file;
use delu_doc::model::{BlockId, BlockKind, Document};
use delu_doc::store::Store;
use unicode_segmentation::UnicodeSegmentation;

/// A library of one note holding `body`, opened as the editor opens it.
fn library(name: &str, body: &str) -> (std::path::PathBuf, Store, String, Core) {
    let dir = delu_doc::test_dir::test_dir(name);
    std::fs::write(dir.join("Note.md"), body).expect("note");
    let mut store = Store::open_at(dir.clone()).expect("library");
    let id = store
        .list()
        .into_iter()
        .find(|e| e.meta.rel == "Note.md")
        .expect("listed")
        .id;
    let doc = store.load_for_edit(&id, false).expect("opened");
    (dir.join("Note.md"), store, id, Core::new(doc))
}

fn lines(doc: &Document) -> Vec<String> {
    let mut out = vec![];
    doc.for_each_block(|b| out.push(b.text.text.clone()));
    out
}

fn line(core: &Core, words: &str) -> BlockId {
    let mut found = None;
    core.doc.for_each_block(|b| {
        if b.text.text == words && found.is_none() {
            found = Some(b.id);
        }
    });
    found.unwrap_or_else(|| panic!("no line {words:?} in {:?}", lines(&core.doc)))
}

/// The other device puts a paragraph above everything this device last saved, and the app takes
/// it (`Workspace::adopt_external`).
fn another_adds_a_paragraph_above(
    path: &std::path::Path,
    store: &Store,
    id: &str,
    core: &mut Core,
) {
    let disk = std::fs::read_to_string(path).expect("read");
    std::fs::write(path, format!("From the phone.\n\n{disk}")).expect("write");
    let new = store.refresh_external(id).expect("read").expect("a change");
    core.arrive(&Arrival::between(&core.doc, new));
}

/// Enter, the autosave, then a change to another paragraph: the new line is still there and the
/// next word goes on it, not onto the end of the line before.
#[test]
fn a_new_empty_line_stays_when_a_change_elsewhere_arrives() {
    let (path, mut store, id, mut core) = library("delu-review-empty", "Hello.\n");
    let hello = line(&core, "Hello.");
    core.sel = Selection::caret(Pos::new(hello, "Hello.".len()));
    core.enter();
    store.save_editor(&id, &core.doc).expect("saved");
    another_adds_a_paragraph_above(&path, &store, &id, &mut core);
    core.insert_text("Next");
    let got = lines(&core.doc);
    assert!(
        got.iter().any(|l| l == "Hello.") && got.iter().any(|l| l == "Next"),
        "the new line was lost: {got:?}"
    );
}

/// The space typed before the next word, saved, then a change to another paragraph.
#[test]
fn a_space_before_the_next_word_stays_when_a_change_elsewhere_arrives() {
    let (path, mut store, id, mut core) = library("delu-review-space", "Hello\n");
    let hello = line(&core, "Hello");
    core.sel = Selection::caret(Pos::new(hello, "Hello".len()));
    core.insert_text(" ");
    store.save_editor(&id, &core.doc).expect("saved");
    another_adds_a_paragraph_above(&path, &store, &id, &mut core);
    core.insert_text("world");
    let got = lines(&core.doc);
    assert!(got.iter().any(|l| l == "Hello world"), "{got:?}");
}

/// A change waits (the writer is at those words) and Delupad adds the note's id line meanwhile
/// (the margin's first note, or sharing): the next save still must not write over the change.
#[test]
fn a_waiting_change_survives_the_id_line() {
    let (path, mut store, id, mut core) = library("delu-review-id", "Mine.\n");
    std::fs::write(&path, "Mine.\n\nFrom the phone.\n").expect("another device");
    let left = store.refresh_external_if(&id, |_| false).expect("read");
    assert!(left.is_none(), "left waiting");
    assert!(
        store
            .set_note_id(&id, Some("01ARZ3NDEKTSV4RRFFQ69G5FAV"))
            .expect("id line")
    );
    let mine = line(&core, "Mine.");
    core.sel = Selection::caret(Pos::new(mine, "Mine.".len()));
    core.insert_text(" Typed.");
    let saved = store.save_editor(&id, &core.doc);
    let held = std::fs::read_to_string(&path).expect("read");
    assert!(
        held.contains("From the phone."),
        "the other device's words are gone (save: {saved:?}): {held:?}"
    );
}

/// The row of the caret's cell, as the words of its cells.
fn row_of(core: &Core, block: BlockId) -> Vec<String> {
    let mut out = None;
    core.doc.for_each_block(|b| {
        if let BlockKind::Table(t) = &b.kind {
            for row in &t.rows {
                if row.iter().any(|c| c.blocks.iter().any(|b| b.id == block)) {
                    out = Some(
                        row.iter()
                            .map(|c| {
                                c.blocks
                                    .iter()
                                    .map(|b| b.text.text.as_str())
                                    .collect::<String>()
                            })
                            .collect(),
                    );
                }
            }
        }
    });
    out.expect("the caret is in a table")
}

fn caret_in_milks_empty_cell(new: &str) -> Vec<String> {
    let old = "| item | who |\n| - | - |\n| milk |  |\n";
    let mut core = Core::new(parse_file(old, "Note", None));
    let mut empty = None;
    core.doc.for_each_block(|b| {
        if let BlockKind::Table(t) = &b.kind {
            empty = Some(t.rows[1][1].blocks[0].id);
        }
    });
    let empty = empty.expect("a table");
    core.sel = Selection::caret(Pos::new(empty, 0));
    core.arrive(&Arrival::between(&core.doc, parse_file(new, "Note", None)));
    row_of(&core, core.sel.head.block)
}

/// Another device adds a row above the one being filled in.
#[test]
fn a_row_added_above_leaves_you_in_your_row() {
    let row = caret_in_milks_empty_cell("| item | who |\n| - | - |\n| eggs |  |\n| milk |  |\n");
    assert_eq!(row, ["milk", ""]);
}

#[test]
fn an_empty_row_added_above_leaves_you_in_your_row() {
    let row = caret_in_milks_empty_cell("| item | who |\n| - | - |\n|  |  |\n| milk |  |\n");
    assert_eq!(row, ["milk", ""]);
}

#[test]
fn a_column_added_before_leaves_you_in_your_cell() {
    let old = "| item | who |\n| - | - |\n| milk |  |\n| tea |  |\n";
    let new = "| n | item | who |\n| - | - | - |\n|  | milk |  |\n|  | tea |  |\n";
    let mut core = Core::new(parse_file(old, "Note", None));
    let mut empty = None;
    core.doc.for_each_block(|b| {
        if let BlockKind::Table(t) = &b.kind {
            empty = Some(t.rows[2][1].blocks[0].id);
        }
    });
    core.sel = Selection::caret(Pos::new(empty.expect("a table"), 0));
    core.arrive(&Arrival::between(&core.doc, parse_file(new, "Note", None)));
    core.insert_text("Ann");
    assert_eq!(row_of(&core, core.sel.head.block), ["", "tea", "Ann"]);
}

/// A small fixed random source, so every run is the same.
struct Rng(u64);

impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}

const PIECES: [&str; 22] = [
    "the", "cat", "cats", " ", " ", " ", ".", "東京", "に", "行", "é", "e", "\u{301}", "👩",
    "\u{200d}", "🚀", "👍", "🏽", "🇯", "🇵", "한", "'s",
];

fn words(rng: &mut Rng) -> String {
    let n = 1 + rng.below(10);
    let out: String = (0..n).map(|_| PIECES[rng.below(PIECES.len())]).collect();
    format!("w{}z", out)
}

fn boundaries(text: &str) -> Vec<usize> {
    text.grapheme_indices(true)
        .map(|(i, _)| i)
        .chain([text.len()])
        .collect()
}

/// Wherever a caret can stand before a change, it stands somewhere a caret can stand after it:
/// never inside an emoji, a flag or a letter with its accent.
#[test]
fn a_caret_never_lands_inside_a_character() {
    let mut bad = vec![];
    for seed in 1..=4000u64 {
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let n = 1 + rng.below(3);
        let old: Vec<String> = (0..n).map(|_| words(&mut rng)).collect();
        let mut new = old.clone();
        let i = rng.below(new.len());
        // A change at a character boundary of the old line, as another device would type it.
        let at = boundaries(&new[i]);
        let at = at[rng.below(at.len())];
        match rng.below(4) {
            0 => new[i].insert_str(at, PIECES[rng.below(PIECES.len())]),
            1 => new[i].truncate(at),
            2 => {
                new[i].replace_range(..at, &words(&mut rng));
            }
            _ => {
                let tail = new[i].split_off(at);
                new.insert(i + 1, tail);
            }
        }
        let body = |v: &[String]| format!("{}\n", v.join("\n\n"));
        let live = parse_file(&body(&old), "Note", None);
        let arrival = Arrival::between(&live, parse_file(&body(&new), "Note", None));
        let core = Core::new(arrival.document().clone());
        let mut before = vec![];
        live.for_each_block(|b| before.push((b.id, b.text.text.clone())));
        for (id, text) in before {
            for offset in boundaries(&text) {
                for side in [Side::Left, Side::Right] {
                    let to = arrival.map(Pos::new(id, offset), side);
                    let Some(t) = core.text_of(to.block) else {
                        continue;
                    };
                    if to.block != TITLE && !boundaries(&t.text).contains(&to.offset) {
                        bad.push((seed, text.clone(), offset, t.text.clone(), to.offset));
                    }
                }
            }
        }
    }
    assert!(
        bad.is_empty(),
        "{} places inside a character, first: {:?}",
        bad.len(),
        &bad[..bad.len().min(3)]
    );
}

/// The line holding `§`, typed where the caret is.
fn typed_line(core: &mut Core) -> (String, String) {
    core.insert_text("§");
    let mut found = None;
    core.doc.for_each_block(|b| {
        if b.text.text.contains('§') {
            found = Some((b.text.text.clone(), format!("{:?}", b.kind)));
        }
    });
    found.unwrap_or_else(|| (core.doc.title.text.clone(), "title".into()))
}

/// What a writer types, saved as the app saves it, and then a paragraph from another device far
/// above it: the next letter must go where it would have gone without the change.
#[test]
fn the_next_letter_goes_where_it_would_have_without_the_change() {
    const START: [&str; 6] = [
        "Top.\n\nOne two.\n",
        "Top.\n\n- milk\n- tea\n",
        "Top.\n\n- [ ] milk\n- [ ] tea\n",
        "Top.\n\n> said\n\nAfter.\n",
        "Top.\n\n```\ncode\n```\n\nAfter.\n",
        "Top.\n\n## Head\n\nAfter.\n",
    ];
    let mut bad: Vec<String> = vec![];
    for seed in 1..=300u64 {
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let start = START[seed as usize % START.len()];
        let (path, mut store, id, mut core) = library("delu-review-typing", start);
        // Somewhere below the first line.
        let mut texts = vec![];
        core.doc
            .for_each_block(|b| texts.push((b.id, b.text.text.len())));
        let (block, len) = texts[1 + rng.below(texts.len() - 1)];
        core.sel = Selection::caret(Pos::new(block, len));
        let mut did = vec![];
        for _ in 0..1 + rng.below(3) {
            match rng.below(5) {
                0 => {
                    core.enter();
                    did.push("enter");
                }
                1 => {
                    core.insert_text(" ");
                    did.push("space");
                }
                2 => {
                    core.insert_text("word");
                    did.push("word");
                }
                3 => {
                    core.backspace();
                    did.push("backspace");
                }
                _ => {
                    core.enter();
                    core.enter();
                    did.push("enter enter");
                }
            }
        }
        store.save_editor(&id, &core.doc).expect("saved");
        let mut without = core.clone();
        let want = typed_line(&mut without);
        let disk = std::fs::read_to_string(&path).expect("read");
        another_adds_a_paragraph_above(&path, &store, &id, &mut core);
        let got = typed_line(&mut core);
        if got != want {
            bad.push(format!(
                "seed {seed} {start:?} {did:?}: file {disk:?}, wanted {:?} {}, got {:?} {}",
                want.0, want.1, got.0, got.1
            ));
        }
        drop(store);
        let _ = std::fs::remove_dir_all(path.parent().expect("dir"));
    }
    assert!(
        bad.is_empty(),
        "{} of 300:\n{}",
        bad.len(),
        bad.iter().take(8).cloned().collect::<Vec<_>>().join("\n")
    );
}

const VOCAB: [&str; 9] = ["the", "a", "cat", "the", "東京", "é", "👩‍🚀", "and", "of"];

/// One change elsewhere in the caret's own line: the caret stays between the same two words.
#[test]
fn a_change_elsewhere_in_your_line_leaves_you_between_the_same_words() {
    let shapes: [(&str, &str); 6] = [
        ("", ""),
        ("- ", ""),
        ("## ", ""),
        ("> ", ""),
        ("```\n", "\n```"),
        ("| h |\n| - |\n| ", " |"),
    ];
    let mut bad: Vec<String> = vec![];
    for seed in 1..=6000u64 {
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let (open, close) = shapes[seed as usize % shapes.len()];
        let mut old: Vec<&str> = (0..3 + rng.below(9))
            .map(|_| VOCAB[rng.below(VOCAB.len())])
            .collect();
        old.insert(0, "Go");
        // The caret stands after word `p`.
        let p = rng.below(old.len());
        let mut new = old.clone();
        let mut after = p;
        let what = if rng.below(2) == 0 {
            // Words arrive somewhere else.
            let b = rng.below(old.len() + 1);
            if b == p + 1 {
                continue;
            }
            new.insert(b, "Xq7");
            if b <= p {
                after += 1;
            }
            "insert"
        } else {
            // A word away from the caret goes.
            let b = 1 + rng.below(old.len() - 1);
            new.remove(b);
            // With a repeated word, taking the one at the caret would read the same.
            let ambiguous = [p, p + 1].into_iter().any(|c| {
                c < old.len() && {
                    let mut other = old.clone();
                    other.remove(c);
                    other == new
                }
            });
            if b == p || b == p + 1 || ambiguous {
                continue;
            }
            if b < p {
                after -= 1;
            }
            "remove"
        };
        let line = |w: &[&str]| w.join(" ");
        let body = |w: &[&str]| format!("{open}{}{close}\n", line(w));
        let mut core = Core::new(parse_file(&body(&old), "Note", None));
        let id = line_in(&core, &line(&old));
        core.sel = Selection::caret(Pos::new(id, line(&old[..=p]).len()));
        core.arrive(&Arrival::between(
            &core.doc,
            parse_file(&body(&new), "Note", None),
        ));
        let want = line(&new[..=after]).len();
        let got = core.sel.head;
        let text = core.text_of(got.block).map(|t| t.text.clone());
        if text.as_deref() != Some(line(&new).as_str()) || got.offset != want {
            bad.push(format!(
                "seed {seed} {what} {:?}|{:?} -> {:?}: caret at {} of {text:?}, wanted {want}",
                line(&old[..=p]),
                line(&old[p + 1..]),
                line(&new),
                got.offset
            ));
        }
    }
    assert!(
        bad.is_empty(),
        "{} places wrong:\n{}",
        bad.len(),
        bad.iter().take(8).cloned().collect::<Vec<_>>().join("\n")
    );
}

fn line_in(core: &Core, words: &str) -> BlockId {
    let mut found = None;
    core.doc.for_each_block(|b| {
        if b.text.text == words {
            found = Some(b.id);
        }
    });
    found.unwrap_or_else(|| panic!("no line {words:?} in {:?}", lines(&core.doc)))
}

/// How long the comparison takes on a note of about 10,000 words. Printed, not judged: a test
/// build is not a release build.
#[test]
fn time_a_comparison_of_a_long_note() {
    let para = |n: usize, extra: &str| {
        format!("Line {n}{extra} of the long note with its own words w{n} and more.")
    };
    for count in [800usize, 4000] {
        let body = |extra: fn(usize) -> &'static str| {
            (0..count)
                .map(|n| format!("- {}", para(n, extra(n))))
                .collect::<Vec<_>>()
                .join("\n")
        };
        let live = parse_file(&body(|_| ""), "Note", None);
        for (name, new) in [
            ("one line", body(|n| if n == 7 { " changed" } else { "" })),
            ("every line", body(|_| " changed")),
        ] {
            let new = parse_file(&new, "Note", None);
            let start = std::time::Instant::now();
            let arrival = Arrival::between(&live, new);
            println!("{count} lines, {name}: {:?}", start.elapsed());
            std::hint::black_box(arrival);
        }
    }
}

/// A note opened, not edited, and changed outside: saving what the editor then holds leaves the
/// file byte for byte as the other program wrote it.
#[test]
fn an_unedited_note_keeps_its_bytes_after_a_change_arrives() {
    let shapes = [
        "\u{feff}# Head\r\n\r\nOne.  \r\nTwo.\r\n",
        "---\ntags: [a]\nkey:   value\n---\n\n* one\n* two\n\n\n\nLast __bold__ line.",
        "| a|b |\n|--|--|\n|1|2|\n\n1) first\n2) second\n\n~~~\ncode\n~~~\n",
        "Trailing spaces   \n\n&nbsp;\n\n&nbsp;\n",
        "",
    ];
    for (n, shape) in shapes.into_iter().enumerate() {
        let (path, mut store, id, mut core) = library("delu-review-bytes", "Start.\n");
        std::fs::write(&path, shape).expect("another program");
        if shape.is_empty() {
            continue;
        }
        let new = store
            .refresh_external(&id)
            .expect("read")
            .expect("a change");
        core.arrive(&Arrival::between(&core.doc, new));
        store.save_editor(&id, &core.doc).expect("saved");
        let held = std::fs::read_to_string(&path).expect("read");
        assert_eq!(held, shape, "shape {n}");
    }
}
