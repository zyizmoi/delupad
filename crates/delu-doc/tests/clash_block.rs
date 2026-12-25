//! A clash is one thing in the editor (docs/spec/sync-clash-and-caret.md, slice 1): no key takes
//! a version, no half of a clash can be reached, and the file keeps its bytes.
//!
//! The clash notes are what the merge writes, so a change of its forms shows here.
use delu_doc::editor::core::{Core, DropPlace, Pos, Selection, TITLE};
use delu_doc::markdown::{parse_file, write_file};
use delu_doc::model::BlockKind;
use delu_doc::store::Store;
use proptest::prelude::*;

/// Opens `src` in a throwaway library, applies `edit`, saves and returns the bytes on disk.
fn edited(src: &str, edit: &dyn Fn(&mut Core)) -> String {
    let dir = delu_doc::test_dir::test_dir("delu-clash-block");
    std::fs::write(dir.join("Note.md"), src).unwrap();
    let mut store = Store::open_at(dir.clone()).unwrap();
    let id = store
        .list()
        .into_iter()
        .find(|e| e.meta.rel == "Note.md")
        .unwrap()
        .id;
    let doc = store.load_for_edit(&id, false).unwrap();
    let mut core = Core::new(doc);
    edit(&mut core);
    let saved = store.save_editor(&id, &core.doc.clone());
    let rel = store
        .list()
        .into_iter()
        .find(|e| e.id == id)
        .map(|e| e.meta.rel)
        .unwrap_or_default();
    let out = std::fs::read_to_string(dir.join(rel)).unwrap_or_default();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(saved.is_ok(), "save failed: {saved:?}\n{out}");
    out
}

fn merged(base: &str, ours: &str, theirs: &str) -> String {
    let out = delu_sync::merge_markdown(base, ours, theirs, ("laptop", "phone")).text;
    assert!(out.contains("<!-- delu-clash -->"), "no clash: {out:?}");
    out
}

/// `Intro.`, one changed paragraph, `End.`, as each side left it.
fn around(base: &str, ours: &str, theirs: &str) -> String {
    let note = |middle: &str| {
        if middle.is_empty() {
            "Intro.\n\nEnd.\n".to_string()
        } else {
            format!("Intro.\n\n{middle}\n\nEnd.\n")
        }
    };
    merged(&note(base), &note(ours), &note(theirs))
}

fn paragraph() -> String {
    around(
        "We packed the old maps into the side pocket.",
        "We folded the paper maps into the side pocket.",
        "I left every letter inside the bag by the door.",
    )
}

fn sentence() -> String {
    around(
        "One stays put. The second one is here. Three stays put.",
        "One stays put. The second one is mine now. Three stays put.",
        "One stays put. The second one is theirs now. Three stays put.",
    )
}

/// Every form the merge writes, and one it used to: (name, note, blocks at the top level).
fn forms() -> Vec<(&'static str, String, usize)> {
    let list = merged(
        "- first\n- walk the bank path\n- last\n\nEnd.\n",
        "- first\n- walk it before the fog lifts\n- last\n\nEnd.\n",
        "- first\n- never go that way at all\n- last\n\nEnd.\n",
    );
    let property = merged(
        "---\nmood: flat\n---\n\nEnd.\n",
        "---\nmood: calm\n---\n\nEnd.\n",
        "---\nmood: bright\n---\n\nEnd.\n",
    );
    let two = around(
        "Red is here. Blue is here. Green is here.",
        "Red is mine. Blue is here. Green is mine.",
        "Red is theirs. Blue is here. Green is theirs.",
    );
    vec![
        ("paragraph", paragraph(), 3),
        ("sentence", sentence(), 3),
        ("list item", list, 4),
        (
            "heading",
            around("## Ferry times", "## Boats at dawn", "## Trains after noon"),
            3,
        ),
        (
            "quote",
            around(
                "> the water was high",
                "> the river ran brown all week",
                "> nothing crossed until spring",
            ),
            3,
        ),
        (
            "table",
            around(
                "| Day | Ferry |\n| --- | --- |\n| Monday | noon |",
                "| Day | Ferry |\n| --- | --- |\n| Monday | dusk |",
                "| Day | Ferry |\n| --- | --- |\n| Monday | dawn |",
            ),
            3,
        ),
        ("property", property, 2),
        (
            "empty version",
            around(
                "We talked about the maps we had folded away.",
                "",
                "We talked about the letters we had folded away.",
            ),
            3,
        ),
        ("two in one paragraph", two, 3),
        (
            "stuck to a paragraph",
            "Intro.\n\nSome words.<!-- delu-clash -->\nMine.\n<!-- delu-clash-also -->\nTheirs.\n<!-- /delu-clash -->\n\nEnd.\n"
                .to_string(),
            3,
        ),
        ("crlf", paragraph().replace('\n', "\r\n"), 3),
    ]
}

/// The bytes of the note's clash, from its first mark to its last.
fn pair_bytes(src: &str) -> &str {
    let from = src.find("<!-- delu-clash -->").expect("a clash");
    let close = "<!-- /delu-clash -->";
    let to = src.rfind(close).expect("a close mark") + close.len();
    &src[from..to]
}

/// The top-level block that is neither words nor anything else a caret types in.
fn clash_id(core: &Core) -> delu_doc::model::BlockId {
    core.doc
        .blocks
        .iter()
        .find(|b| !b.kind.has_text() && !b.kind.is_container())
        .expect("the clash is one block")
        .id
}

fn id_of(core: &Core, words: &str) -> delu_doc::model::BlockId {
    core.doc
        .blocks
        .iter()
        .find(|b| b.text.text == words)
        .unwrap_or_else(|| panic!("no block {words:?}"))
        .id
}

fn on_the_clash(core: &Core) -> bool {
    core.sel.is_collapsed() && core.sel.head.block == clash_id(core)
}

#[test]
fn backspace_after_a_clash_keeps_both_versions() {
    for src in [paragraph(), sentence()] {
        for times in [1, 50] {
            let out = edited(&src, &|c| {
                c.sel = Selection::caret(Pos::new(id_of(c, "End."), 0));
                for _ in 0..times {
                    c.backspace();
                }
                assert!(on_the_clash(c), "the caret stands on the clash");
            });
            assert_eq!(out, src, "Backspace x{times} after it");

            let out = edited(&src, &|c| {
                let id = id_of(c, "Intro.");
                c.sel = Selection::caret(Pos::new(id, "Intro.".len()));
                for _ in 0..times {
                    c.delete_forward();
                }
                assert!(
                    on_the_clash(c),
                    "the caret stands on the clash after Delete"
                );
            });
            assert_eq!(out, src, "Delete x{times} before it");
        }
    }
}

#[test]
fn backspace_on_an_empty_line_under_a_clash_removes_only_the_line() {
    let src = paragraph();
    let gapped = src.replace("\n\nEnd.", "\n\n&nbsp;\n\nEnd.");
    let out = edited(&gapped, &|c| {
        let empty = c
            .doc
            .blocks
            .iter()
            .find(|b| b.kind.has_text() && b.text.is_empty())
            .expect("the empty line")
            .id;
        c.sel = Selection::caret(Pos::new(empty, 0));
        c.backspace();
        assert!(
            on_the_clash(c),
            "the line goes and the caret stands on the clash"
        );
    });
    assert_eq!(out, src);

    // Delete on the empty line before it: the line goes, the caret on the clash.
    let gapped = src.replace("Intro.\n\n", "Intro.\n\n&nbsp;\n\n");
    let out = edited(&gapped, &|c| {
        let empty = c
            .doc
            .blocks
            .iter()
            .find(|b| b.kind.has_text() && b.text.is_empty())
            .expect("the empty line")
            .id;
        c.sel = Selection::caret(Pos::new(empty, 0));
        c.delete_forward();
        assert!(on_the_clash(c));
    });
    assert_eq!(out, src);

    // Delete on the empty line under it: the line goes, the caret to the line below.
    let gapped = src.replace("\n\nEnd.", "\n\n&nbsp;\n\nEnd.");
    let out = edited(&gapped, &|c| {
        let empty = c
            .doc
            .blocks
            .iter()
            .find(|b| b.kind.has_text() && b.text.is_empty())
            .expect("the empty line")
            .id;
        c.sel = Selection::caret(Pos::new(empty, 0));
        c.delete_forward();
        assert_eq!(c.sel.head, Pos::new(id_of(c, "End."), 0));
    });
    assert_eq!(out, src);
}

#[test]
fn word_and_line_delete_stop_at_a_clash() {
    let src = paragraph();
    let out = edited(&src, &|c| {
        c.sel = Selection::caret(Pos::new(id_of(c, "End."), 0));
        c.delete_word_back();
        assert!(on_the_clash(c));
        c.delete_word_back();
        c.delete_to_start();
        c.delete_forward();
        c.delete_lines();
        c.delete_selection();
        assert!(on_the_clash(c), "no delete leaves the ring");
    });
    assert_eq!(out, src);
}

#[test]
fn backspace_in_another_sentence_never_removes_the_clash() {
    let src = sentence();
    let out = edited(&src, &|c| {
        // The paragraph is one thing: a caret put anywhere in it stands on the whole of it.
        let id = c.doc.blocks[1].id;
        let end = c.doc.blocks[1].text.len();
        c.sel = Selection::caret(Pos::new(id, end));
        c.backspace();
        c.backspace();
    });
    assert_eq!(out, src);
}

#[test]
fn a_clash_is_written_back_byte_for_byte() {
    for (name, src, blocks) in forms() {
        let eol = if src.contains("\r\n") { "\r\n" } else { "\n" };
        let out = edited(&src, &|c| {
            assert_eq!(c.doc.blocks.len(), blocks, "{name}: {:#?}", c.doc.blocks);
            assert!(
                c.doc
                    .blocks
                    .iter()
                    .all(|b| !b.text.text.contains("delu-clash")),
                "{name}: a mark is in a line of words"
            );
            // An edit after it, so that the file is written again.
            let id = id_of(c, "End.");
            c.sel = Selection::caret(Pos::new(id, "End.".len()));
            c.insert_text(" More.");
        });
        assert_eq!(
            out,
            src.replace(&format!("End.{eol}"), &format!("End. More.{eol}")),
            "{name}"
        );
    }
}

#[test]
fn vim_deletes_on_a_clash_open_its_choices() {
    use delu_doc::editor::vim::{VimKey, VimState, VimViewCmd};
    let src = paragraph();
    for keys in [
        "x", "X", "D", "C", "S", "dd", "cc", "3dd", "3x", "dw", "dW", "cw",
    ] {
        let out = edited(&src, &|c| {
            c.sel = Selection::caret(Pos::new(clash_id(c), 0));
            let mut vim = VimState::default();
            let mut last = None;
            for ch in keys.chars() {
                last = Some(vim.handle_key(c, VimKey::char(ch)));
            }
            let last = last.expect("a key was pressed");
            assert_eq!(last.view_cmd, Some(VimViewCmd::ClashChoices), "{keys}");
            assert!(on_the_clash(c), "{keys} leaves the caret on the clash");
        });
        assert_eq!(out, src, "{keys} takes nothing");
    }
}

#[test]
fn a_lone_marker_is_ordinary_words() {
    // Only a hand edit makes one. It is shown, and typed around, like any words.
    let src =
        "Intro.\n\nSome words <!-- delu-clash --> and more.\n\n<!-- delu-clash-also -->\n\nEnd.\n";
    let out = edited(src, &|c| {
        assert!(
            c.doc.blocks.iter().all(|b| b.kind.has_text()),
            "{:#?}",
            c.doc.blocks
        );
        let id = id_of(c, "End.");
        c.sel = Selection::caret(Pos::new(id, "End.".len()));
        c.insert_text(" More.");
    });
    assert_eq!(out, src.replace("End.", "End. More."));
}

#[test]
fn a_pair_without_a_divider_is_ordinary_words() {
    // A hand edit took the divider out: no choice may act on it, so it stays words.
    let src = "Intro.\n\n<!-- delu-clash -->\n\nMine.\n\nOther.\n\n<!-- /delu-clash -->\n\nEnd.\n";
    let out = edited(src, &|c| {
        assert_eq!(c.clash_count(), 0);
        id_of(c, "Mine.");
        id_of(c, "Other.");
    });
    assert_eq!(out, src);
}

/// The note as it is on disk has as many pairs as the page shows: a mark the page reads as words
/// is one the person can half delete.
fn page_and_file_agree(out: &str) -> (usize, usize) {
    let mut drawn = 0;
    parse_file(out, "Note", None).for_each_block(|b| {
        if let BlockKind::Clash(c) = &b.kind {
            drawn += c.pair_count();
        }
    });
    (drawn, delu_sync::find_clashes(out).len())
}

type Edit = fn(&mut Core);

#[test]
fn nothing_goes_between_the_front_matter_and_a_propertys_clash() {
    let (_, src, _) = forms().into_iter().find(|f| f.0 == "property").unwrap();
    // The front matter and the pair under it, which only a choice may change.
    let head = &src[..src.find(pair_bytes(&src)).unwrap() + pair_bytes(&src).len()];
    let edits: [(&str, Edit); 5] = [
        ("Enter at the end of the title", |c| {
            c.sel = Selection::caret(Pos::new(TITLE, c.doc.title.text.len()));
            c.enter();
        }),
        ("a line opened under the title", |c| {
            c.open_line_under_title()
        }),
        ("lines pasted at the title", |c| {
            c.sel = Selection::caret(Pos::new(TITLE, c.doc.title.text.len()));
            c.paste_markdown("one\n\ntwo");
        }),
        ("a line moved up", |c| {
            c.sel = Selection::caret(Pos::new(id_of(c, "End."), 0));
            c.move_lines(false);
        }),
        ("a block dragged above", |c| {
            let (first, end) = (c.doc.blocks[0].id, id_of(c, "End."));
            c.move_blocks(&[end], first, DropPlace::Before);
        }),
    ];
    let broken: Vec<_> = edits
        .into_iter()
        .filter_map(|(what, edit)| {
            let out = edited(&src, &edit);
            (!out.starts_with(head) || page_and_file_agree(&out) != (1, 1)).then_some((what, out))
        })
        .collect();
    assert!(broken.is_empty(), "{broken:#?}");
}

/// Two properties with two versions each, above the body.
fn two_properties() -> String {
    merged(
        "---\nmood: flat\nsky: grey\n---\n\nEnd.\n",
        "---\nmood: calm\nsky: clear\n---\n\nEnd.\n",
        "---\nmood: bright\nsky: heavy\n---\n\nEnd.\n",
    )
}

#[test]
fn the_keys_on_a_propertys_clash_keep_every_one_of_them_first() {
    let src = two_properties();
    let head = &src[..src.find(pair_bytes(&src)).unwrap() + pair_bytes(&src).len()];
    let edits: [(&str, Edit); 3] = [
        ("Enter on the first one", |c| {
            c.sel = Selection::caret(Pos::new(c.doc.blocks[0].id, 0));
            c.enter();
        }),
        ("the first one moved down", |c| {
            c.sel = Selection::caret(Pos::new(c.doc.blocks[0].id, 0));
            c.move_lines(true);
        }),
        ("Enter at the end of the title", |c| {
            c.sel = Selection::caret(Pos::new(TITLE, c.doc.title.text.len()));
            c.enter();
        }),
    ];
    for (what, edit) in edits {
        let out = edited(&src, &edit);
        assert!(out.starts_with(head), "{what}: {out:?}");
        assert_eq!(page_and_file_agree(&out), (2, 2), "{what}: {out:?}");
    }
}

#[test]
fn deleting_the_body_leaves_a_propertys_clash() {
    let (_, src, _) = forms().into_iter().find(|f| f.0 == "property").unwrap();
    let head = &src[..src.find(pair_bytes(&src)).unwrap() + pair_bytes(&src).len()];
    let edits: [(&str, Edit); 3] = [
        ("select all, twice, then delete", |c| {
            c.sel = Selection::caret(Pos::new(id_of(c, "End."), 0));
            c.select_all();
            c.select_all();
            c.delete_selected_blocks();
        }),
        ("select all, twice, then copy", |c| {
            c.sel = Selection::caret(Pos::new(id_of(c, "End."), 0));
            c.select_all();
            c.select_all();
            let (text, _) = c.copied().expect("a selection");
            assert!(!text.contains("bright"), "it is not in the body: {text:?}");
        }),
        ("a selection from the title over the body", |c| {
            c.sel = Selection {
                anchor: Pos::new(TITLE, 0),
                head: Pos::new(id_of(c, "End."), 4),
            };
            c.delete_selection();
        }),
    ];
    for (what, edit) in edits {
        let out = edited(&src, &edit);
        assert!(out.starts_with(head), "{what}: {out:?}");
    }
}

#[test]
fn a_clash_moved_at_a_table_cell_is_not_lost() {
    let src = format!("{}\n| h |\n| --- |\n| cell |\n", paragraph());
    for place in [DropPlace::Before, DropPlace::After, DropPlace::FirstChild] {
        let out = edited(&src, &|c| {
            let clash = clash_id(c);
            let cell = c
                .doc
                .blocks
                .iter()
                .find_map(|b| match &b.kind {
                    BlockKind::Table(t) => Some(t.rows[1][0].blocks[0].id),
                    _ => None,
                })
                .expect("a table");
            c.move_blocks(&[clash], cell, place);
        });
        assert!(out.contains(pair_bytes(&src)), "{place:?}: {out:?}");
    }
}

#[test]
fn a_clashs_place_is_its_place_among_the_files_pairs() {
    // A hand edit took one pair's divider out: it reads as words above a whole one.
    let src = format!(
        "<!-- delu-clash -->\nLeft alone.\n<!-- /delu-clash -->\n\n{}",
        paragraph()
    );
    let core = Core::new(parse_file(&src, "Note", None));
    // The choices act on the file's pair at the number of pairs drawn before the clash.
    let mut place = 0;
    let mut found = None;
    core.doc.for_each_block(|b| {
        if let BlockKind::Clash(c) = &b.kind {
            found.get_or_insert((place, c.pairs().next().map(|p| p.0.to_string())));
            place += c.pair_count();
        }
    });
    let (place, first) = found.expect("the whole pair is a clash");
    assert_eq!(
        Some(delu_sync::find_whole_clashes(&src)[place].first.clone()),
        first.map(|f| f.trim_matches(['\r', '\n']).to_string())
    );
}

/// Opening a note counts its lines once, not once for every pair in it.
#[test]
#[allow(
    clippy::disallowed_methods,
    reason = "compares two timings; test-only code, never in the wasm build"
)]
fn opening_a_note_of_many_pairs_grows_with_the_pairs() {
    let note = |pairs: usize| {
        (0..pairs)
            .map(|i| {
                format!(
                    "<!-- delu-clash -->\nOurs {i}.\n<!-- delu-clash-also -->\nTheirs {i}.\n<!-- /delu-clash -->\n"
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    };
    let (few, many) = (note(400), note(3200));
    let took = |src: &str, pairs: usize| {
        let at = std::time::Instant::now();
        assert_eq!(parse_file(src, "Note", None).blocks.len(), pairs);
        at.elapsed()
    };
    // Eight times the pairs: about eight times the time, and sixty-four if each pair read the note.
    // The best times are compared, over more rounds while a busy machine holds one of them up.
    let (mut small, mut large) = (took(&few, 400), took(&many, 3200));
    for round in 1..30 {
        if round >= 3 && large < small * 24 {
            break;
        }
        small = small.min(took(&few, 400));
        large = large.min(took(&many, 3200));
    }
    assert!(large < small * 24, "400 pairs {small:?}, 3200 {large:?}");
}

/// A device that typed at the top of the note before it had the clash, and whose name sorts first.
#[test]
fn a_later_merge_puts_no_line_above_a_propertys_clash() {
    let note = |mood: &str, top: &str| format!("---\nmood: {mood}\n---\n\n{top}End.\n");
    let clashed = merged(&note("flat", ""), &note("calm", ""), &note("bright", ""));
    let out = delu_sync::merge_markdown(
        &note("bright", ""),
        &note("bright", "New top.\n\n"),
        &clashed,
        ("Air", "laptop"),
    )
    .text;
    let core = Core::new(parse_file(&out, "Note", None));
    assert!(
        matches!(core.doc.blocks[0].kind, BlockKind::Clash(_)),
        "the marks are words on the page: {out:?}"
    );
}

#[test]
fn copy_carries_both_versions_and_no_mark() {
    let doc = parse_file(&sentence(), "", None);
    let mut core = Core::new(doc);
    let (a, b) = (id_of(&core, "Intro."), id_of(&core, "End."));
    core.sel = Selection {
        anchor: Pos::new(a, 0),
        head: Pos::new(b, 4),
    };
    let (text, blocks) = core.copied().expect("a selection");
    assert!(!text.contains("delu-clash"), "{text:?}");
    for words in [
        "One stays put.",
        "mine now.",
        "theirs now.",
        "Three stays put.",
    ] {
        assert_eq!(text.matches(words).count(), 1, "{words}: {text:?}");
    }
    assert!(
        blocks.iter().all(|b| b.kind.has_text()),
        "a paste gets words, not a clash: {blocks:#?}"
    );
}

/// What a key does, as the editor gives it to the core.
#[derive(Debug, Clone, Copy)]
enum Key {
    Backspace,
    Delete,
    WordBack,
    LineStart,
    Letter,
    Enter,
    DeleteLines,
    Indent,
    Outdent,
    MoveUp,
    MoveDown,
    Undo,
    DeleteSelection,
}

fn key() -> impl Strategy<Value = Key> {
    prop_oneof![
        Just(Key::Backspace),
        Just(Key::Delete),
        Just(Key::WordBack),
        Just(Key::LineStart),
        Just(Key::Letter),
        Just(Key::Enter),
        Just(Key::DeleteLines),
        Just(Key::Indent),
        Just(Key::Outdent),
        Just(Key::MoveUp),
        Just(Key::MoveDown),
        Just(Key::Undo),
        Just(Key::DeleteSelection),
    ]
}

/// (which block, how far into it) for each end of the selection; the same twice for a caret.
type Place = (prop::sample::Index, prop::sample::Index);

fn pos(core: &Core, (block, at): Place) -> Pos {
    let units = core.units();
    let unit = units[1 + block.index(units.len() - 1)];
    let text = core.text_of(unit.id).map_or("", |t| t.text.as_str());
    let mut at = at.index(text.len() + 1);
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    Pos::new(unit.id, at)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn no_key_leaves_half_a_clash(
        form in 0usize..2,
        keys in prop::collection::vec((key(), any::<Place>(), prop::option::weighted(0.3, any::<Place>())), 1..24),
    ) {
        let src = [paragraph(), sentence()][form].clone();
        let whole = pair_bytes(&src).to_string();
        let mut core = Core::new(parse_file(&src, "Note", None));
        for (key, at, to) in keys {
            let before = write_file(&core.doc, "", None);
            let head = pos(&core, at);
            core.sel = Selection {
                anchor: to.map_or(head, |to| pos(&core, to)),
                head,
            };
            let selected = !core.sel.is_collapsed();
            match key {
                Key::Backspace => core.backspace(),
                Key::Delete => core.delete_forward(),
                Key::WordBack => core.delete_word_back(),
                Key::LineStart => core.delete_to_start(),
                Key::Letter => core.insert_text("x"),
                Key::Enter => core.enter(),
                Key::DeleteLines => { core.delete_lines(); }
                Key::Indent => { core.indent(); }
                Key::Outdent => { core.outdent(); }
                Key::MoveUp => { core.move_lines(false); }
                Key::MoveDown => { core.move_lines(true); }
                Key::Undo => { core.undo(); }
                Key::DeleteSelection => core.delete_selection(),
            }
            let after = write_file(&core.doc, "", None);
            let kept = after.matches(whole.as_str()).count();
            let marks = after.matches("delu-clash").count();
            prop_assert_eq!(marks, kept * whole.matches("delu-clash").count(), "half of it after {:?}: {}", key, after);
            if before.contains(whole.as_str()) && kept == 0 {
                prop_assert!(selected, "{:?} took it with nothing selected:\n{}\n---\n{}", key, before, after);
            }
        }
    }
}

/// A pair whose divider was taken out is words where no front matter stands above it, also as the
/// first thing in the file: the note still saves, and keeps the pair's lines.
#[test]
fn a_pair_without_its_divider_first_in_a_note_does_not_stop_its_saves() {
    let pair = "<!-- delu-clash -->\nLeft alone.\n<!-- /delu-clash -->\n";
    for under in ["# Title\n\nLast line.\n", "Last line.\n"] {
        let src = format!("{pair}\n{under}");
        let out = edited(&src, &|core| {
            let last = core.doc.blocks.last().unwrap().id;
            core.sel = Selection::caret(Pos::new(last, 0));
            core.insert_text("Typed. ");
        });
        assert_eq!(out, src.replace("Last line.", "Typed. Last line."));
    }
}

/// The same pair under front matter, where removing what stands above it leaves it first: the note
/// must still save.
#[test]
fn removing_the_words_above_a_pair_without_its_divider_does_not_stop_the_saves() {
    let src =
        "---\nmood: calm\n---\nAbove.\n\n<!-- delu-clash -->\nLeft alone.\n<!-- /delu-clash -->\n";
    let out = edited(src, &|core| {
        core.sel = Selection::caret(Pos::new(id_of(core, "Above."), 0));
        core.delete_lines();
    });
    assert!(out.contains("Left alone."), "{out:?}");
    assert!(!out.contains("Above."), "{out:?}");
}

/// A rename of a note linked from a property's clash, with the clash's note open, leaves one pair
/// with its YAML as YAML, and the next save goes through.
#[test]
fn a_rename_keeps_a_propertys_clash_as_yaml() {
    let note = |value: &str| format!("---\nsummary: {value}\n---\n\nEnd.\n");
    let src = merged(
        &note("old"),
        &note("mine"),
        &note("See [[Note]] and my_file"),
    );
    assert!(
        src.contains("<!-- delu-clash -->\nsummary: See [[Note]]"),
        "{src:?}"
    );
    let dir = delu_doc::test_dir::test_dir("delu-clash-rename");
    std::fs::create_dir_all(dir.join("Essays")).unwrap();
    std::fs::write(dir.join("Essays/Note.md"), "# Note\n\nThe body.\n").unwrap();
    std::fs::write(dir.join("Today.md"), &src).unwrap();
    let mut store = Store::open_at(dir.clone()).unwrap();
    let list = store.list();
    let id = |rel: &str| list.iter().find(|e| e.meta.rel == rel).unwrap().id.clone();
    let (today, linked) = (id("Today.md"), id("Essays/Note.md"));
    let mut core = Core::new(store.load_for_edit(&today, false).unwrap());
    store.rename(&linked, "Renamed").unwrap();
    let renamed = std::fs::read_to_string(dir.join("Today.md")).unwrap();
    core.relink(&store.follow_relinks(&today).unwrap());
    core.sel = Selection::caret(Pos::new(id_of(&core, "End."), 4));
    core.insert_text(" More.");
    let saved = store.save_editor(&today, &core.doc.clone());
    let out = std::fs::read_to_string(dir.join("Today.md")).unwrap();
    let ours = store.editor_text(&today, &core.doc).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        saved.is_ok(),
        "save failed: {saved:?}\nthe editor holds {ours:?}"
    );
    assert_eq!(out, renamed.replace("End.", "End. More."));
}

/// A title that two devices changed is the front matter's only key: a rename to a title the file's
/// name says takes the key, and the block stays, so the other version is still a clash.
#[test]
fn a_propertys_clash_keeps_its_front_matter_when_the_last_key_goes() {
    let note = |title: &str| format!("---\ntitle: \"{title}\"\n---\n\nWords.\n");
    let merged = merged(
        &note("Old: one"),
        &note("Longer: name"),
        &note("Other: two"),
    );
    let pair = "<!-- delu-clash -->\ntitle: \"Other: two\"\n<!-- /delu-clash -->";
    assert!(merged.contains(pair), "{merged:?}");
    for eol in ["\n", "\r\n"] {
        let dir = delu_doc::test_dir::test_dir("delu-clash-emptied");
        std::fs::write(dir.join("Seed.md"), "Words.\n").unwrap();
        let mut store = Store::open_at(dir.clone()).unwrap();
        let id = store.list()[0].id.clone();
        let mut doc = store.load_for_edit(&id, false).unwrap();
        doc.title = delu_doc::model::RichText::plain("Longer: name");
        store.save_editor(&id, &doc).unwrap();
        let file = |store: &mut Store| dir.join(&store.list()[0].meta.rel);
        let held = file(&mut store);
        drop(store);
        std::fs::write(&held, merged.replace('\n', eol)).unwrap();

        let mut store = Store::open_at(dir.clone()).unwrap();
        let id = store.list()[0].id.clone();
        let mut core = Core::new(store.load_for_edit(&id, false).unwrap());
        core.doc.title = delu_doc::model::RichText::plain("Short name");
        store.save_editor(&id, &core.doc.clone()).unwrap();
        let out = std::fs::read_to_string(file(&mut store)).unwrap();
        let want = format!("---\n---\n{pair}\n\nWords.\n");
        assert_eq!(out, want.replace('\n', eol));
        let again = Core::new(store.load_for_edit(&id, false).unwrap());
        assert!(
            matches!(&again.doc.blocks[0].kind, BlockKind::Clash(c) if c.is_property()),
            "{:?}",
            again.doc.blocks
        );
        // The other version can still be taken.
        let clash = &delu_sync::find_clashes(&out)[0];
        let taken =
            delu_sync::apply_clash_action(&out, clash, delu_sync::ClashAction::UseOther, true);
        assert_eq!(
            taken,
            "---\ntitle: \"Other: two\"\n---\n\nWords.\n".replace('\n', eol)
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// What a random note is made of: words, whole pairs and pairs damaged by hand, anywhere.
#[derive(Debug, Clone, Copy)]
enum Piece {
    Words,
    Linked,
    Pair,
    Sentence,
    /// Its divider taken out.
    Damaged,
    /// Its divider taken out, and its words look like a property.
    LooksLikeProperty,
    LoneMark,
}

impl Piece {
    fn lines(self, n: usize) -> String {
        let (open, also, close) = (
            "<!-- delu-clash -->",
            "<!-- delu-clash-also -->",
            "<!-- /delu-clash -->",
        );
        match self {
            Piece::Words => format!("Para {n}."),
            Piece::Linked => format!("See [[Note]] in {n}."),
            Piece::Pair => {
                format!(
                    "{open}\n* one [[Note]] __ours__ [n](Essays/Note.md) {n}\n{also}\nTheirs my_file {n}.\n{close}"
                )
            }
            Piece::Sentence => {
                format!("Start {n} {open}mine{also}[[Note]] theirs{close} end {n}.")
            }
            Piece::Damaged => format!("{open}\nLeft alone {n}.\n{close}"),
            Piece::LooksLikeProperty => format!("{open}\nRecipe: two eggs {n}\n{close}"),
            Piece::LoneMark => open.to_string(),
        }
    }
}

fn piece() -> impl Strategy<Value = Piece> {
    prop_oneof![
        4 => Just(Piece::Words),
        1 => Just(Piece::Linked),
        1 => Just(Piece::Pair),
        1 => Just(Piece::Sentence),
        2 => Just(Piece::Damaged),
        2 => Just(Piece::LooksLikeProperty),
        1 => Just(Piece::LoneMark),
    ]
}

/// The lines of `text` that say something, in order, are all in `out` in that order.
fn lines_stay(text: &str, out: &str) -> bool {
    let mut out = out.lines();
    text.lines()
        .filter(|l| !l.trim().is_empty())
        .all(|line| out.any(|o| o == line))
}

proptest! {
    /// Notes with front matter or none, pairs whole and damaged in any place: words typed, lines
    /// removed and a linked note renamed. Every save goes through, and every line that no edit
    /// touched stays.
    #[test]
    fn every_save_goes_through_and_keeps_the_lines_no_edit_touched(
        front in any::<bool>(),
        property in any::<bool>(),
        pieces in prop::collection::vec(piece(), 1..7),
        edits in prop::collection::vec((any::<prop::sample::Index>(), any::<bool>()), 0..5),
        rename_at in proptest::option::of(0..5usize),
    ) {
        let head = if front { "---\nmood: calm\n---\n" } else { "" };
        let pair = if front && property {
            "<!-- delu-clash -->\nsummary: See [[Note]] and my_file\n<!-- /delu-clash -->\n\n"
        } else {
            ""
        };
        let mut lines: Vec<Option<String>> =
            pieces.iter().enumerate().map(|(n, p)| Some(p.lines(n))).collect();
        let body: Vec<&str> = lines.iter().flatten().map(String::as_str).collect();
        let src = format!("{head}{pair}{}\n", body.join("\n\n"));

        let dir = delu_doc::test_dir::test_dir("delu-clash-random");
        std::fs::create_dir_all(dir.join("Essays")).unwrap();
        std::fs::write(dir.join("Essays/Note.md"), "# Note\n\nThe body.\n").unwrap();
        std::fs::write(dir.join("Today.md"), &src).unwrap();
        let mut store = Store::open_at(dir.clone()).unwrap();
        let list = store.list();
        let id = |rel: &str| list.iter().find(|e| e.meta.rel == rel).unwrap().id.clone();
        let (today, linked) = (id("Today.md"), id("Essays/Note.md"));
        let mut core = Core::new(store.load_for_edit(&today, false).unwrap());
        let mut pair = pair.to_string();
        let mut renamed = false;
        // One save after each edit, as the pauses in typing make them.
        for (step, (which, delete)) in edits.iter().enumerate() {
            if rename_at == Some(step) && !renamed {
                renamed = true;
                store.save_editor(&today, &core.doc.clone()).unwrap();
                store.rename(&linked, "Renamed").unwrap();
                if let Some(relinks) = store.follow_relinks(&today) {
                    core.relink(&relinks);
                }
                let followed = |text: &str| {
                    text.replace("[[Note]]", "[[Renamed]]")
                        .replace("(Essays/Note.md)", "(Essays/Renamed.md)")
                };
                pair = followed(&pair);
                for line in lines.iter_mut().flatten() {
                    *line = followed(line);
                }
            }
            let words: Vec<usize> = (0..pieces.len())
                .filter(|&n| {
                    matches!(pieces[n], Piece::Words)
                        && lines[n].is_some()
                })
                .collect();
            if words.is_empty() {
                break;
            }
            let n = words[which.index(words.len())];
            let said = lines[n].clone().unwrap();
            let block = id_of(&core, &said);
            core.sel = Selection::caret(Pos::new(block, 0));
            if *delete {
                core.delete_lines();
                lines[n] = None;
            } else {
                core.insert_text("New ");
                lines[n] = Some(format!("New {said}"));
            }
            let saved = store.save_editor(&today, &core.doc.clone());
            let out = std::fs::read_to_string(dir.join("Today.md")).unwrap();
            prop_assert!(saved.is_ok(), "{saved:?}\n{src:?}\n{out:?}");
            let kept: Vec<&str> = lines.iter().flatten().map(String::as_str).collect();
            let kept = format!("{head}{pair}{}", kept.join("\n"));
            prop_assert!(lines_stay(&kept, &out), "{src:?}\nwanted {kept:?}\ngot {out:?}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
