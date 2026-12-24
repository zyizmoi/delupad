//! Marks a person types or pastes never come alive, and the merge's own are written and exported
//! as they are. The clash itself is held whole (`clash_block.rs`).
use delu_doc::editor::core::{Core, Pos, Selection};
use delu_doc::markdown::{Options, clipboard, export, parse_file};
use delu_doc::store::Store;
use std::path::Path;

const INLINE: &str = "Intro.\n\nOne stays. <!-- delu-clash -->Two mine!<!-- delu-clash-also -->Two theirs?<!-- /delu-clash --> Three stays.\n\nEnd.\n";

/// Opens `src` in a throwaway library, applies `edit` through Core, saves,
/// and returns the bytes on disk.
fn edited_bytes(src: &str, edit: &dyn Fn(&mut Core)) -> String {
    let dir = delu_doc::test_dir::test_dir("delu-clash-protect");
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
        let id = c.doc.blocks[0].id;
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
        let id = c.doc.blocks[0].id;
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
