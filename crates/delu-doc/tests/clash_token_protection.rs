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
fn backspace_at_other_start_dissolves_the_pair_keeping_both_versions() {
    let out = edited_bytes(BLOCK, &|c| {
        let i = idx_of(c, "Other para.");
        let id = c.doc.blocks[i].id;
        c.sel = Selection::caret(Pos::new(id, 0));
        c.backspace();
    });
    assert!(out.contains("Mine para."), "mine survives: {out:?}");
    assert!(out.contains("Other para."), "other survives: {out:?}");
    assert!(
        !out.contains("delu-clash"),
        "no orphaned tokens remain: {out:?}"
    );
}

#[test]
fn delete_forward_at_mine_end_dissolves_the_pair_keeping_both_versions() {
    let out = edited_bytes(BLOCK, &|c| {
        let i = idx_of(c, "Mine para.");
        let id = c.doc.blocks[i].id;
        let n = c.len_of(id);
        c.sel = Selection::caret(Pos::new(id, n));
        c.delete_forward();
    });
    assert!(out.contains("Mine para."), "mine survives: {out:?}");
    assert!(out.contains("Other para."), "other survives: {out:?}");
    assert!(
        !out.contains("delu-clash"),
        "no orphaned tokens remain: {out:?}"
    );
}

#[test]
fn backspace_right_after_an_open_token_never_corrupts_it() {
    let out = edited_bytes(INLINE, &|c| {
        let id = c.doc.blocks[1].id;
        let at = c.doc.blocks[1].text.text.find("Two mine").unwrap();
        c.sel = Selection::caret(Pos::new(id, at));
        c.backspace();
    });
    assert!(out.contains("Two mine!"), "mine survives: {out:?}");
    assert!(out.contains("Two theirs?"), "other survives: {out:?}");
    assert!(!out.contains("<!--"), "no partial token remains: {out:?}");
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
    assert!(out.contains("Mine para.X"), "the typing landed: {out:?}");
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
        !out.contains("delu-clash"),
        "every token of the touched pair went with the edit: {out:?}"
    );
}
