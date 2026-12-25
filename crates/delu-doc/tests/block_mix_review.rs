//! Faults found in review of the save changes: each test fails until its fault is fixed.

use delu_doc::editor::core::{Core, Pos, Selection};
use delu_doc::model::{BlockKind, Document};
use delu_doc::store::Store;

/// `body` opened as a note, " more" typed after the first table cell's words, and saved.
fn typed_in_first_cell(body: &str) -> String {
    let dir = delu_doc::test_dir::test_dir("delu-block-mix-review");
    let file = dir.join("n.md");
    std::fs::write(&file, body).unwrap();
    let mut store = Store::open_at(dir).unwrap();
    let id = store.list().first().unwrap().id.clone();
    let mut core = Core::new(store.load_for_edit(&id, false).unwrap());
    let cell = core
        .doc
        .blocks
        .iter()
        .find_map(|b| match &b.kind {
            BlockKind::Table(t) => t.rows.first()?.first()?.blocks.first(),
            _ => None,
        })
        .unwrap();
    let end = Pos::new(cell.id, cell.text.len());
    core.sel = Selection {
        anchor: end,
        head: end,
    };
    core.insert_text(" more");
    store.save_editor(&id, &core.doc).unwrap();
    std::fs::read_to_string(&file).unwrap()
}

/// Typing in one cell must not rewrite a picture in another row: its title, size and other
/// attributes are the file's (a README's screenshot table).
#[test]
fn typing_in_a_table_leaves_the_pictures_of_other_rows_as_written() {
    for picture in [
        "![a](b.png \"Figure 1\")",
        "<img src=\"a.png\" width=\"200\" alt=\"Old\" title=\"Before\" class=\"shot\"/>",
        "<img src=\"a.png\" width=\"50%\" height=\"40\" alt=\"x\">",
        "<img src=\"a.png\">",
    ] {
        let body = format!("| Shot |\n| --- |\n| {picture} |\n");
        assert_eq!(
            typed_in_first_cell(&body),
            body.replace("| Shot |", "| Shot more |"),
        );
    }
}

fn saved(xml: &str) -> String {
    let doc = delu_doc::docxml::parse(&format!("<title></title>{xml}")).unwrap();
    delu_doc::markdown::write_file(&doc, "", None)
}

fn first_cell(doc: &Document) -> (&BlockKind, &str) {
    let BlockKind::Table(t) = &doc.blocks[0].kind else {
        panic!("no table: {:?}", doc.blocks[0].kind);
    };
    let block = &t.rows[0][0].blocks[0];
    (&block.kind, &block.text.text)
}

/// Words typed in a cell (typed by hand, and as beta 5 saved them) are words after a save.
#[test]
fn words_in_a_cell_that_look_like_a_picture_stay_words() {
    let words = "![my words](http://a.com/page)";
    let md = saved(&format!(
        "<table><tbody><tr><td><p>{words}</p></td></tr></tbody></table>"
    ));
    let back = delu_doc::markdown::parse_file(&md, "n", None);
    assert_eq!(first_cell(&back), (&BlockKind::Text, words), "{md}");
}

/// Beta 5 reads a line after a `\` break by itself: one that starts with a full-width mark is a
/// list, a to-do or a quote there, and the mark is lost when that line is edited.
/// Written with `<br>`, as beta 5 writes it, it stays the paragraph's words.
#[test]
fn a_break_before_a_full_width_mark_stays_in_its_line() {
    for line in [
        "＊ x",
        "－ x",
        "【】 x",
        "【x】 x",
        "2．x",
        "1。x",
        "＞ x",
        "》 x",
    ] {
        assert_eq!(
            saved(&format!("<p>first<br/>{line}</p>")),
            format!("first<br>{line}\n"),
        );
    }
}
