//! A save changes what was edited and nothing else: the file's last line break, its blank lines
//! and its CRLF stay, and a cut brought back by Undo gives back the bytes it took.

use delu_doc::editor::core::{Core, Pos, Selection};
use delu_doc::store::Store;
use proptest::prelude::*;

/// One note opened from `body`, with its editor.
struct Note {
    file: std::path::PathBuf,
    store: Store,
    id: String,
    core: Core,
}

impl Note {
    fn open(body: &str) -> Self {
        let dir = delu_doc::test_dir::test_dir("delu-keeps-the-rest");
        let file = dir.join("n.md");
        std::fs::write(&file, body).unwrap();
        let mut store = Store::open_at(dir).unwrap();
        let id = store.list().first().unwrap().id.clone();
        let core = Core::new(store.load_for_edit(&id, false).unwrap());
        Note {
            file,
            store,
            id,
            core,
        }
    }

    fn save(&mut self) -> String {
        self.store.save_editor(&self.id, &self.core.doc).unwrap();
        std::fs::read_to_string(&self.file).unwrap()
    }

    fn start(&self, block: usize) -> Pos {
        Pos::new(self.core.doc.blocks[block].id, 0)
    }

    fn end(&self, block: usize) -> Pos {
        let b = &self.core.doc.blocks[block];
        Pos::new(b.id, b.text.len())
    }

    /// Takes out whole line `block` as a selection from a neighbour does.
    fn cut_line(&mut self, block: usize) {
        let (anchor, head) = if block + 1 < self.core.doc.blocks.len() {
            (self.start(block), self.start(block + 1))
        } else {
            (self.end(block - 1), self.end(block))
        };
        self.core.sel = Selection { anchor, head };
        self.core.delete_selection();
    }
}

#[test]
fn a_cut_line_brought_back_by_undo_gives_back_the_same_bytes() {
    for body in [
        "First body line here.\nSecond body line here.\n",
        "a\nb\nc\n",
        "a\nb\n\nc\n",
        "a\n\n\nb\n\nc\n",
        "a\r\nb\r\nc",
        "\n\na\nb\n",
        "a\n\nb\n\n\n",
        "# H\ntext\n",
    ] {
        let lines = Note::open(body).core.doc.blocks.len();
        for line in 0..lines {
            let mut note = Note::open(body);
            note.cut_line(line);
            assert_ne!(note.save(), body, "{body:?} line {line}");
            assert!(note.core.undo());
            assert_eq!(note.save(), body, "line {line} cut and brought back");
        }
    }
}

#[test]
fn a_line_added_at_the_end_keeps_the_blank_lines_after_it() {
    for (body, after) in [
        ("a\n\n\n", "a\n\nnew\n\n\n"),
        ("a\n", "a\n\nnew\n"),
        ("a", "a\n\nnew"),
        ("a\r\n\r\n", "a\r\n\r\nnew\r\n\r\n"),
    ] {
        let mut note = Note::open(body);
        note.core.sel = Selection::caret(note.end(0));
        note.core.enter();
        note.core.insert_text("new");
        assert_eq!(note.save(), after, "{body:?}");
    }
}

/// A file of plain lines, each a paragraph, set apart and ended in every way; with where each
/// line's words end.
fn file(least: usize) -> impl Strategy<Value = (String, Vec<usize>)> {
    (
        prop::collection::vec(("[a-z]{1,6}( [a-z]{1,6}){0,2}", 1usize..4), least..5),
        0usize..4,
        prop::bool::ANY,
    )
        .prop_map(|(lines, last, crlf)| {
            let eol = if crlf { "\r\n" } else { "\n" };
            let mut body = String::new();
            let mut ends = vec![];
            let n = lines.len();
            for (i, (line, breaks)) in lines.into_iter().enumerate() {
                body.push_str(&line);
                ends.push(body.len());
                body.push_str(&eol.repeat(if i + 1 == n { last } else { breaks }));
            }
            (body, ends)
        })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    #[test]
    fn typing_at_the_end_of_a_line_changes_nothing_else((body, ends) in file(1), line in any::<prop::sample::Index>()) {
        let line = line.index(ends.len());
        let mut note = Note::open(&body);
        note.core.sel = Selection::caret(note.end(line));
        note.core.insert_text("Z");
        let mut want = body.clone();
        want.insert(ends[line], 'Z');
        prop_assert_eq!(note.save(), want);
    }

    #[test]
    fn a_new_line_changes_nothing_outside_itself((body, ends) in file(1), line in any::<prop::sample::Index>()) {
        let line = line.index(ends.len());
        let mut note = Note::open(&body);
        note.core.sel = Selection::caret(note.end(line));
        note.core.enter();
        note.core.insert_text("Z");
        let after = note.save();
        let (head, tail) = body.split_at(ends[line]);
        prop_assert!(after.starts_with(head), "{body:?} became {after:?}");
        prop_assert!(after.ends_with(tail), "{body:?} became {after:?}");
        let added = after.get(head.len()..after.len() - tail.len()).unwrap_or("");
        prop_assert_eq!(added.trim_start_matches(['\r', '\n']), "Z", "{:?} became {:?}", &body, &after);
    }

    #[test]
    fn a_cut_and_its_undo_give_back_the_file((body, ends) in file(2), line in any::<prop::sample::Index>()) {
        let line = line.index(ends.len());
        let mut note = Note::open(&body);
        note.cut_line(line);
        note.save();
        prop_assert!(note.core.undo());
        prop_assert_eq!(note.save(), body);
    }
}
