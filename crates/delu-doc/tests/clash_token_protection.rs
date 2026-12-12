//! Round-1 review (clash block): hidden clash tokens must be atomic —
//! edits may never orphan or corrupt one (H4), and export/copy keep inline
//! tokens unescaped (M5).
use delu_doc::editor::core::{Core, Pos, Selection};
use delu_doc::markdown::{Options, clipboard, export, parse_file};
use delu_doc::store::Store;
use std::path::Path;

static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

const BLOCK: &str = "Intro stays.\n\n<!-- delu-clash -->\nMine para.\n<!-- delu-clash-also -->\nOther para.\n<!-- /delu-clash -->\n\nEnd.\n";
const INLINE: &str = "Intro.\n\nOne stays. <!-- delu-clash -->Two mine!<!-- delu-clash-also -->Two theirs?<!-- /delu-clash --> Three stays.\n\nEnd.\n";

/// Opens `src` in a throwaway library, applies `edit` through Core, saves,
/// and returns the bytes on disk.
fn edited_bytes(src: &str, edit: &dyn Fn(&mut Core)) -> String {
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("delu-clash-protect-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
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
    let doc = core.doc.clone();
    let saved = store.save_editor(&id, &doc);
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

fn idx_of(core: &Core, text: &str) -> usize {
    core.doc
        .blocks
        .iter()
        .position(|b| b.text.text == text)
        .unwrap_or_else(|| panic!("block {text:?} not found"))
}

#[test]
fn export_and_clipboard_keep_inline_tokens_unescaped() {
    let doc = parse_file(INLINE, "", None);
    let out = export(&doc, &Options::default()).text;
    assert!(
        out.contains("<!-- delu-clash -->"),
        "export keeps the token byte for byte: {out:?}"
    );
    assert!(
        !out.contains("\\<!--"),
        "export must not escape token brackets: {out:?}"
    );
    let copied = clipboard(None, &doc.blocks, Path::new("/tmp"));
    assert!(
        copied.contains("<!-- delu-clash-also -->") && !copied.contains("\\<!--"),
        "clipboard keeps tokens unescaped: {copied:?}"
    );
}

#[test]
fn backspace_at_other_start_deletes_the_whole_pair() {
    let out = edited_bytes(BLOCK, &|c| {
        let i = idx_of(c, "Other para.");
        let id = c.doc.blocks[i].id;
        c.sel = Selection::caret(Pos::new(id, 0));
        c.backspace();
    });
    assert!(
        !out.contains("Mine para.") && !out.contains("Other para."),
        "the pair is deleted whole, never split: {out:?}"
    );
    assert!(
        !out.contains("delu-clash"),
        "no orphaned tokens remain: {out:?}"
    );
    assert!(
        out.contains("Intro stays.") && out.contains("End."),
        "neighbours stay: {out:?}"
    );
}

#[test]
fn delete_forward_at_mine_end_deletes_the_whole_pair() {
    let out = edited_bytes(BLOCK, &|c| {
        let i = idx_of(c, "Mine para.");
        let id = c.doc.blocks[i].id;
        let n = c.len_of(id);
        c.sel = Selection::caret(Pos::new(id, n));
        c.delete_forward();
    });
    assert!(
        !out.contains("Mine para.") && !out.contains("Other para."),
        "the pair is deleted whole, never split: {out:?}"
    );
    assert!(
        !out.contains("delu-clash"),
        "no orphaned tokens remain: {out:?}"
    );
}

#[test]
fn backspace_right_after_an_open_token_deletes_the_whole_pair() {
    let out = edited_bytes(INLINE, &|c| {
        let id = c.doc.blocks[1].id;
        let at = c.doc.blocks[1].text.text.find("Two mine").unwrap();
        c.sel = Selection::caret(Pos::new(id, at));
        c.backspace();
    });
    assert!(
        !out.contains("Two mine!") && !out.contains("Two theirs?"),
        "the pair is deleted whole: {out:?}"
    );
    assert!(!out.contains("<!--"), "no partial token remains: {out:?}");
    assert!(
        out.contains("One stays.") && out.contains("Three stays."),
        "the rest of the sentence stays: {out:?}"
    );
}

#[test]
fn insert_with_the_caret_inside_a_token_never_corrupts_it() {
    let out = edited_bytes(INLINE, &|c| {
        let id = c.doc.blocks[1].id;
        let at = c.doc.blocks[1].text.text.find("<!-- delu-clash").unwrap() + 5;
        c.sel = Selection::caret(Pos::new(id, at));
        c.insert_text("X");
    });
    assert!(
        out.contains("<!-- delu-clash -->"),
        "the token survives whole: {out:?}"
    );
}

#[test]
fn typing_inside_a_version_keeps_the_pair() {
    let out = edited_bytes(BLOCK, &|c| {
        let i = idx_of(c, "Mine para.");
        let id = c.doc.blocks[i].id;
        let n = c.len_of(id);
        c.sel = Selection::caret(Pos::new(id, n));
        c.insert_text("X");
    });
    assert!(
        out.contains("<!-- delu-clash -->")
            && out.contains("<!-- delu-clash-also -->")
            && out.contains("<!-- /delu-clash -->"),
        "the pair stays intact: {out:?}"
    );
    assert!(
        out.contains("XEnd."),
        "the typing landed after the pair: {out:?}"
    );
}

#[test]
fn selection_delete_across_the_divider_leaves_no_orphan_token() {
    let out = edited_bytes(BLOCK, &|c| {
        let ai = c.doc.blocks[idx_of(c, "Mine para.")].id;
        let zi = c.doc.blocks[idx_of(c, "Other para.")].id;
        c.sel = Selection {
            anchor: Pos::new(ai, 4),
            head: Pos::new(zi, 5),
        };
        c.delete_selection();
    });
    assert!(
        !out.contains("delu-clash") && !out.contains("Mine para.") && !out.contains("Other para."),
        "the touched pair went whole with the edit: {out:?}"
    );
}

#[test]
fn paste_text_neutralises_clash_tokens() {
    // Round-2 review R2-H3: pasted tokens must never become live markup.
    let out = edited_bytes("Intro.\n\nMine one. Mine two.\n\nEnd.\n", &|c| {
        let i = idx_of(c, "Mine one. Mine two.");
        let id = c.doc.blocks[i].id;
        c.sel = Selection::caret(Pos::new(id, 9));
        c.paste_text("<!-- delu-clash-also -->");
    });
    assert!(
        !out.contains("<!-- delu-clash-also -->"),
        "pasted divider is not live markup: {out:?}"
    );
    assert!(out.contains("delu-clash-also"), "the words remain: {out:?}");
}

#[test]
fn paste_markdown_neutralises_clash_tokens() {
    let out = edited_bytes("Intro.\n\nMine one. Mine two.\n\nEnd.\n", &|c| {
        let i = idx_of(c, "Mine one. Mine two.");
        let id = c.doc.blocks[i].id;
        c.sel = Selection::caret(Pos::new(id, 9));
        c.paste_markdown("<!-- delu-clash-also -->");
    });
    assert!(
        !out.contains("<!-- delu-clash-also -->"),
        "pasted divider is not live markup: {out:?}"
    );
}

#[test]
fn paste_whole_pair_dissolves() {
    let out = edited_bytes("Intro.\n\nEnd.\n", &|c| {
        let i = idx_of(c, "End.");
        let id = c.doc.blocks[i].id;
        c.sel = Selection::caret(Pos::new(id, 0));
        c.paste_markdown("<!-- delu-clash -->\nMine words.\n<!-- delu-clash-also -->\nOther words.\n<!-- /delu-clash -->\n");
    });
    assert!(
        !out.contains("<!-- delu-clash -->")
            && !out.contains("<!-- delu-clash-also -->")
            && !out.contains("<!-- /delu-clash -->"),
        "no live tokens from the paste: {out:?}"
    );
    assert!(out.contains("Mine words."), "pasted words stay: {out:?}");
}

#[test]
fn typed_token_assembly_is_neutralised() {
    let out = edited_bytes(INLINE, &|c| {
        let id = c.doc.blocks[1].id;
        c.sel = Selection::caret(Pos::new(id, 0));
        c.insert_text("<!-- delu-clash --");
        c.insert_text(">");
    });
    assert_eq!(
        out.matches("<!-- delu-clash -->").count(),
        1,
        "the assembled token is neutralised (only the original pair's remains): {out:?}"
    );
}

#[test]
fn replace_in_block_neutralises_its_replacement() {
    let out = edited_bytes(INLINE, &|c| {
        let id = c.doc.blocks[1].id;
        c.replace_in_block(id, 0..0, "<!-- delu-clash-also -->");
    });
    assert_eq!(
        out.matches("<!-- delu-clash-also -->").count(),
        1,
        "the replacement token is not live (only the original divider remains): {out:?}"
    );
}

#[test]
fn find_replace_all_skips_pair_contents_and_counts_only_the_rest() {
    // Round-2 owner decision: matches inside an atomic pair are invisible
    // to Find and Replace All, and the count says so.
    let src = "Intro delu stays.\n\nOne stays. <!-- delu-clash -->Two delu mine!<!-- delu-clash-also -->Two delu theirs?<!-- /delu-clash --> Three stays.\n\nEnd delu.\n";
    let count = std::cell::Cell::new(0usize);
    let out = edited_bytes(src, &|c| {
        count.set(delu_doc::find::replace_all(c, "delu", "Delu", false).unwrap());
    });
    assert_eq!(
        count.get(),
        2,
        "only the two outside hits replaced: {out:?}"
    );
    assert!(
        out.contains("Intro Delu stays."),
        "outside hit replaced: {out:?}"
    );
    assert!(
        out.contains("Two delu mine!"),
        "pair text untouched: {out:?}"
    );
    assert!(
        out.contains("<!-- delu-clash -->"),
        "tokens intact: {out:?}"
    );
}

#[test]
fn drag_move_refuses_to_split_a_pair() {
    let refused = std::cell::Cell::new(false);
    let out = edited_bytes(BLOCK, &|c| {
        let mine = c.doc.blocks[idx_of(c, "Mine para.")].id;
        let other = c.doc.blocks[idx_of(c, "Other para.")].id;
        let end = c.doc.blocks[idx_of(c, "End.")].id;
        let end_len = c.len_of(end);
        let moved = c.move_range(
            (Pos::new(mine, 4), Pos::new(other, 5)),
            Pos::new(end, end_len),
        );
        refused.set(moved.is_none());
    });
    assert!(refused.get(), "partial-pair move refused: {out:?}");
    assert!(
        out.contains("Mine para.") && out.contains("<!-- delu-clash-also -->"),
        "document unchanged: {out:?}"
    );
}

#[test]
fn multi_caret_backspace_deletes_the_whole_pair() {
    let out = edited_bytes(INLINE, &|c| {
        let id = c.doc.blocks[1].id;
        let at = c.doc.blocks[1].text.text.find("Two theirs").unwrap();
        c.sel = Selection::caret(Pos::new(id, at));
        let end_id = c.doc.blocks[idx_of(c, "End.")].id;
        c.add_caret(Pos::new(end_id, 1));
        c.backspace();
    });
    assert!(
        !out.contains("Two mine!") && !out.contains("Two theirs?"),
        "the pair went whole: {out:?}"
    );
    assert!(!out.contains("delu-clash"), "no tokens remain: {out:?}");
    assert!(
        out.contains("nd."),
        "the other caret still deleted: {out:?}"
    );
}

#[test]
fn replace_in_block_over_a_token_expands_to_the_whole_pair() {
    // Probe F under the atomic decision: a replacement range ending inside
    // a token expands to the whole pair, so the pair is replaced whole.
    let out = edited_bytes(INLINE, &|c| {
        let id = c.doc.blocks[1].id;
        let text = c.doc.blocks[1].text.text.clone();
        let cut = text.find("<!-- delu-clash-also").unwrap() + 5;
        c.replace_in_block(id, 0..cut, "");
    });
    assert!(
        !out.contains("Two mine!") && !out.contains("Two theirs?"),
        "the pair went whole with the replacement: {out:?}"
    );
    assert!(
        !out.contains("delu-clash"),
        "no partial token remains: {out:?}"
    );
}

#[test]
fn copy_carries_both_versions_without_tokens() {
    let copied = std::cell::RefCell::new(String::new());
    let _ = edited_bytes(BLOCK, &|c| {
        let open = c.doc.blocks[idx_of(c, "Mine para.") - 1].id;
        let close = c.doc.blocks[idx_of(c, "Other para.") + 1].id;
        c.sel = Selection {
            anchor: Pos::new(open, 0),
            head: Pos::new(close, 0),
        };
        *copied.borrow_mut() = c.copied().map(|(t, _)| t).unwrap_or_default();
    });
    let text = copied.into_inner();
    assert!(text.contains("Mine para."), "mine copied: {text:?}");
    assert!(text.contains("Other para."), "other copied: {text:?}");
    assert!(!text.contains("<!--"), "no tokens in the copy: {text:?}");
}

#[test]
fn undo_restores_pair_protection() {
    // Round-3 review R3-H1: after Cmd+Z brings a resolved pair back, the
    // pair must be locked again (typing clamps out, Backspace at the seam
    // deletes the whole pair atomically).
    let out = edited_bytes(BLOCK, &|c| {
        let other = c.doc.blocks[idx_of(c, "Other para.")].id;
        c.sel = Selection::caret(Pos::new(other, 0));
        c.backspace();
        let end = c.doc.blocks[idx_of(c, "End.")].id;
        c.sel = Selection::caret(Pos::new(end, 4));
        c.insert_text("!");
        c.undo();
        c.undo();
        let mine = c.doc.blocks[idx_of(c, "Mine para.")].id;
        c.sel = Selection::caret(Pos::new(mine, 4));
        c.insert_text("X");
        assert!(
            !c.doc.blocks.iter().any(|b| b.text.text.contains("MineX")),
            "typing stayed out of the restored pair"
        );
        let other = c
            .doc
            .blocks
            .iter()
            .find(|b| b.text.text.starts_with("Other"))
            .unwrap()
            .id;
        c.sel = Selection::caret(Pos::new(other, 0));
        c.backspace();
    });
    assert!(
        !out.contains("MineX") && !out.contains("Mine para."),
        "typing stayed out and the seam Backspace deleted the pair whole: {out:?}"
    );
    assert!(!out.contains("delu-clash"), "no tokens remain: {out:?}");
}

#[test]
fn replace_document_rearms_pair_protection() {
    // R3-H1 via the toast-Undo path (replace_document_undoable/replace).
    let out = edited_bytes(BLOCK, &|c| {
        c.replace_document(delu_doc::markdown::parse_file(
            "Intro stays.\n\nMine para.\n\nEnd.\n",
            "",
            None,
        ));
        let end = c.doc.blocks[idx_of(c, "End.")].id;
        c.sel = Selection::caret(Pos::new(end, 0));
        c.insert_text("Y");
        c.replace_document(delu_doc::markdown::parse_file(BLOCK, "", None));
        let mine = c.doc.blocks[idx_of(c, "Mine para.")].id;
        c.sel = Selection::caret(Pos::new(mine, 4));
        c.insert_text("X");
    });
    assert!(
        !out.contains("MineX"),
        "typing stayed out of the restored pair: {out:?}"
    );
    assert!(
        out.contains("<!-- delu-clash -->"),
        "the pair itself is intact: {out:?}"
    );
}

#[test]
fn stale_cache_backspace_after_insert_still_hits_the_pair() {
    // Round-3 probe r3b: a text-only edit must not leave pair spans stale.
    let out = edited_bytes(INLINE, &|c| {
        let id = c.doc.blocks[1].id;
        c.sel = Selection::caret(Pos::new(id, 0));
        c.insert_text("abc");
        let t = c.doc.blocks[1].text.text.clone();
        let at = t.find("/delu-clash -->").unwrap() + "/delu-clash -->".len();
        c.sel = Selection::caret(Pos::new(id, at));
        c.backspace();
    });
    assert!(
        !out.contains("Two mine!") && !out.contains("delu-clash"),
        "the whole pair went: {out:?}"
    );
}

#[test]
fn stale_cache_delete_forward_after_insert_still_hits_the_pair() {
    let out = edited_bytes(INLINE, &|c| {
        let id = c.doc.blocks[1].id;
        c.sel = Selection::caret(Pos::new(id, 0));
        c.insert_text("abcdefghijklmnopqrstuvwxyz0123456789");
        let t = c.doc.blocks[1].text.text.clone();
        let at = t.find("<!-- delu-clash -->").unwrap();
        c.sel = Selection::caret(Pos::new(id, at));
        c.delete_forward();
    });
    assert!(
        !out.contains("Two mine!") && !out.contains("delu-clash"),
        "the whole pair went: {out:?}"
    );
}

#[test]
fn multicaret_typing_cannot_enter_a_block_pair() {
    // Round-3 review R3-H2: an extra caret in a locked pair types outside it.
    let out = edited_bytes(BLOCK, &|c| {
        let end = c.doc.blocks[idx_of(c, "End.")].id;
        let mine = c.doc.blocks[idx_of(c, "Mine para.")].id;
        c.sel = Selection::caret(Pos::new(end, 0));
        c.add_caret(Pos::new(mine, 4));
        c.insert_text("Z");
    });
    assert!(
        out.contains("Mine para.") && !out.contains("MineZ"),
        "no typing inside the pair: {out:?}"
    );
    assert!(out.contains("delu-clash-also"), "pair intact: {out:?}");
}

#[test]
fn select_all_occurrences_skips_pairs() {
    let out = edited_bytes(
        "Intro para.\n\n<!-- delu-clash -->\nMine para.\n<!-- delu-clash-also -->\nOther para.\n<!-- /delu-clash -->\n\nEnd.\n",
        &|c| {
            let intro = c.doc.blocks[idx_of(c, "Intro para.")].id;
            c.sel = Selection {
                anchor: Pos::new(intro, 6),
                head: Pos::new(intro, 10),
            };
            c.select_all_occurrences();
            c.insert_text("Q");
        },
    );
    assert!(
        out.contains("Intro Q."),
        "outside occurrence replaced: {out:?}"
    );
    assert!(
        out.contains("Mine para.") && out.contains("Other para."),
        "pair occurrences untouched: {out:?}"
    );
}

#[test]
fn inline_multicaret_typing_cannot_enter_the_pair() {
    let out = edited_bytes(INLINE, &|c| {
        let id = c.doc.blocks[1].id;
        let at = c.doc.blocks[1].text.text.find("mine").unwrap();
        let end = c.doc.blocks[idx_of(c, "End.")].id;
        c.sel = Selection::caret(Pos::new(end, 0));
        c.add_caret(Pos::new(id, at));
        c.insert_text("Z");
    });
    assert!(
        out.contains("Two mine!") && out.contains("Two theirs?"),
        "the pair is intact, not wiped by typing: {out:?}"
    );
    assert!(out.contains("delu-clash-also"), "tokens intact: {out:?}");
}

#[test]
fn partial_selection_typing_expands_to_the_whole_pair() {
    let out = edited_bytes(BLOCK, &|c| {
        let intro = c.doc.blocks[idx_of(c, "Intro stays.")].id;
        let mine = c.doc.blocks[idx_of(c, "Mine para.")].id;
        c.sel = Selection {
            anchor: Pos::new(intro, 6),
            head: Pos::new(mine, 4),
        };
        c.insert_text("W");
    });
    assert!(
        !out.contains("Mine para.") && !out.contains("delu-clash"),
        "the touched pair went whole: {out:?}"
    );
    assert!(out.contains("W"), "the typed text landed: {out:?}");
}
