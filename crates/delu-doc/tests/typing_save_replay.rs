//! Replay of the round-6 fresh-start typing shape through the Store save
//! paths: a 12k prefill paragraph, Enter, then one whole-paragraph insert
//! (a single keyboard commit), saved four ways. The on-device losses in
//! this shape were traced to key events that never reached the app (the
//! keyboard ledger and the editor document agree and both lack the
//! character), so the save path is pinned here directly: whatever document
//! the editor holds, every save route must write it byte-exact.
use delu_doc::editor::core::{Core, Pos, Selection};
use delu_doc::model::{BlockKind, Marks, RichText};
use delu_doc::store::Store;
use std::path::PathBuf;

const PARA2: &str = "Fresh02 juniper zorblax02 quintivo fendral sparkos lintel vexmar pluntexorb";

fn prefill() -> String {
    let lorem = "Lorem ipsum dolor sit amet consectetur adipiscing elit ".repeat(220);
    lorem[..lorem.len() - 100].to_string()
}

fn setup(name: &str) -> (PathBuf, Store, String) {
    let dir = std::env::temp_dir().join(format!(
        "delu-typing-replay-{}-{}",
        name,
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("dir");
    std::fs::write(dir.join("Note.md"), format!("{}\n\n", prefill())).expect("note");
    let mut s = Store::open_at(dir.clone()).expect("open");
    let id = s
        .list()
        .into_iter()
        .find(|e| e.meta.markdown && e.meta.folder.is_none())
        .expect("a note")
        .id;
    (dir, s, id)
}

/// Enter at the end of the prefill paragraph, then the whole-paragraph
/// insert, as the editor applies them.
fn typed_doc(s: &mut Store, id: &str) -> delu_doc::model::Document {
    let doc = s.load_for_edit(id, false).expect("load");
    let first = doc
        .blocks
        .iter()
        .rposition(|b| matches!(b.kind, BlockKind::Text) && !b.text.is_empty())
        .expect("prefill paragraph");
    let at = doc.blocks[first].id;
    let n = doc.blocks[first].text.len();
    let mut core = Core::new(doc);
    core.sel = Selection::caret(Pos::new(at, n));
    core.insert_text("\n");
    core.insert_text(PARA2);
    core.doc.clone()
}

fn on_disk(dir: &std::path::Path) -> String {
    std::fs::read_to_string(dir.join("Note.md")).expect("read")
}

#[test]
fn typed_paragraph_survives_every_save_path() {
    // Plain save, identical resave (the same-check), titled resave (rename).
    {
        let (dir, mut s, id) = setup("plain");
        let doc = typed_doc(&mut s, &id);
        s.save_editor(&id, &doc).expect("save");
        assert!(on_disk(&dir).contains(PARA2), "plain save lost text");
        s.save_editor(&id, &doc).expect("resave same");
        assert!(on_disk(&dir).contains(PARA2), "identical resave lost text");
        let mut doc2 = doc.clone();
        doc2.title = RichText::plain("Note2");
        s.save_editor(&id, &doc2).expect("resave titled");
        let f = std::fs::read_to_string(dir.join("Note2.md")).unwrap_or_else(|_| on_disk(&dir));
        assert!(f.contains(PARA2), "titled resave lost text");
        let _ = std::fs::remove_dir_all(&dir);
    }
    // A background writer holding an older snapshot lands after the newer
    // save: it must not put older text over the file.
    {
        let (dir, mut s, id) = setup("race");
        let doc = typed_doc(&mut s, &id);
        let mut older = doc.clone();
        let last = older.blocks.len() - 1;
        let cut = older.blocks[last].text.len() - 20;
        older.blocks[last].text = older.blocks[last].text.slice(0..cut);
        let mut writer = s.save_writer(&id);
        s.save_editor(&id, &doc).expect("newer save");
        let _ = writer.save_editor_naming_later(&id, &older);
        assert!(
            on_disk(&dir).contains(PARA2),
            "older writer overwrote newer text"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
    // The typed paragraph with its runs split by marks (italic tail).
    {
        let (dir, mut s, id) = setup("marks");
        let mut doc = typed_doc(&mut s, &id);
        let last = doc.blocks.len() - 1;
        let mut rt = RichText::default();
        rt.push(&PARA2[..57], Marks::default());
        let mut it = Marks::default();
        it.italic = true;
        rt.push(&PARA2[57..], it);
        doc.blocks[last].text = rt;
        s.save_editor(&id, &doc).expect("save marks");
        let stripped: String = on_disk(&dir)
            .chars()
            .filter(|c| *c != '*' && *c != '_')
            .collect();
        assert!(stripped.contains(PARA2), "split-marks save lost characters");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
