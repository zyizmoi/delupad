//! What the status line beside the note says of the block the cursor comes into.

use super::a11y::{listen, press};
use super::{block_with_text, draw, open_files};
use crate::app::Workspace;
use crate::editor::core::{Pos, Selection, TITLE};
use crate::model::{Block, BlockKind};
use delu_doc::model::BlockId;
use gpui::accesskit::NodeId;
use gpui::{Entity, Role, TestAppContext, VisualTestContext};

const DESK: (f32, f32) = (1280., 800.);

const NOTE: &str = concat!(
    "<title>Parking</title>\n",
    "<p>Plain one.</p>\n",
    "<p>Plain two.</p>\n",
    "<h2>Rules</h2>\n",
    "<ul><li>first item</li><li>second item<ul><li>inner item</li></ul></li>",
    "<li>third item</li></ul>\n",
    "<ol><li>one item</li><li>two item</li></ol>\n",
    "<checkbox done=\"false\">count spaces</checkbox>\n",
    "<checkbox done=\"false\">count again</checkbox>\n",
    "<checkbox done=\"true\">walk the street</checkbox>\n",
    "<blockquote><p>quoted words</p><p>more quoted</p><ul><li>quoted bullet</li></ul></blockquote>\n",
    "<p>after the quote</p>\n",
    "<callout emoji=\"i\"><p>called out</p></callout>\n",
    "<callout emoji=\"i\" md-type=\"[!tip]+\"><p>toggle callout words</p><p>hidden words</p></callout>\n",
    "<p>toggle paragraph<p>under it</p></p>\n",
    "<p>after the toggle</p>\n",
    "<pre lang=\"rust\"><code>fn a() {}\nfn b() {}</code></pre>\n",
    "<p>after the code</p>\n",
    "<table><colgroup><col width=\"120\"/><col width=\"120\"/></colgroup>",
    "<thead><tr><th><p>Price</p></th><th><p>Stock</p></th></tr></thead>",
    "<tbody><tr><td><p>twelve</p></td><td><p></p></td></tr>",
    "<tr><td><p>thirteen</p></td><td><p>four</p></td></tr></tbody></table>\n",
    "<img src=\"a.png\" caption=\"two bays\"/>\n",
    "<img src=\"b.png\"/>\n",
    "<hr/>\n",
    "<p>the end</p>\n",
    "<p>read <a href=\"https://example.com/rules\">the rules</a> first</p>\n",
    "<p>see <cite type=\"doc\" href=\"Other.xml\" file-type=\"docx\">Other</cite> too</p>\n",
);

fn open(cx: &mut TestAppContext) -> (Entity<Workspace>, &mut VisualTestContext) {
    let (ws, cx) = open_files(cx, &[("Parking.xml".to_owned(), NOTE.to_owned())]);
    listen(cx, &ws, DESK);
    // the keys go to the note; where the cursor first stands is not said
    press(cx, "Plain one.");
    draw(cx, &ws, DESK);
    assert_eq!(line(cx), None);
    (ws, cx)
}

/// The status line: which node it is and what it says.
fn line(cx: &mut VisualTestContext) -> Option<(NodeId, String)> {
    let update = cx.update(|window, _| window.a11y_tree_for_test().expect("a tree was sent"));
    let mut lines = update
        .nodes
        .iter()
        .filter(|(_, node)| node.role() == Role::Status && node.live().is_some())
        .map(|(id, node)| (*id, node.label().unwrap_or_default().to_owned()));
    let found = lines.next();
    assert_eq!(lines.next(), None, "one status line");
    found
}

/// Selects from `anchor` to `head` and gives what is said anew: nothing when the status line
/// is the node it was.
fn heard(cx: &mut VisualTestContext, ws: &Entity<Workspace>, anchor: Pos, head: Pos) -> String {
    heard_after(cx, ws, |cx| {
        ws.update(cx, |w, cx| {
            let editor = w.editor.clone().expect("the note is open");
            editor.update(cx, |e, cx| {
                e.core.sel = Selection { anchor, head };
                cx.notify();
            });
        });
    })
}

/// What is said anew once `act` is done.
fn heard_after(
    cx: &mut VisualTestContext,
    ws: &Entity<Workspace>,
    act: impl FnOnce(&mut VisualTestContext),
) -> String {
    let before = line(cx).map(|(id, _)| id);
    act(cx);
    draw(cx, ws, DESK);
    match line(cx) {
        Some((id, words)) if Some(id) != before => words,
        _ => String::new(),
    }
}

/// [`heard_after`] the keys `strokes`.
fn keys(cx: &mut VisualTestContext, ws: &Entity<Workspace>, strokes: &str) -> String {
    heard_after(cx, ws, |cx| cx.simulate_keystrokes(strokes))
}

/// [`heard_after`] the fold of the block `id` is shut or opened.
fn fold(cx: &mut VisualTestContext, ws: &Entity<Workspace>, id: BlockId) -> String {
    heard_after(cx, ws, |cx| {
        cx.update(|window, app| {
            let editor = ws.read(app).editor.clone().expect("the note is open");
            editor.update(app, |e, cx| {
                e.core.toggle_fold(id);
                e.changed(window, cx);
            });
        });
    })
}

/// [`heard`] with the caret at `offset` of the block `id`.
fn at(cx: &mut VisualTestContext, ws: &Entity<Workspace>, id: BlockId, offset: usize) -> String {
    let p = Pos::new(id, offset);
    heard(cx, ws, p, p)
}

/// [`heard`] with the caret at the start of the line that holds `words`.
fn on(cx: &mut VisualTestContext, ws: &Entity<Workspace>, words: &str) -> String {
    let id = block_with_text(ws, cx, words);
    at(cx, ws, id, 0)
}

/// The blocks `is` picks, in the note's order.
fn blocks(
    cx: &mut VisualTestContext,
    ws: &Entity<Workspace>,
    is: impl Fn(&Block) -> bool,
) -> Vec<BlockId> {
    ws.read_with(cx, |w, cx| {
        let editor = w.editor.as_ref().expect("the note is open").read(cx);
        let mut found = vec![];
        editor.core.doc.for_each_block(|b| {
            if is(b) {
                found.push(b.id);
            }
        });
        found
    })
}

#[gpui::test]
fn each_block_is_named_as_the_cursor_comes_into_it(cx: &mut TestAppContext) {
    let (ws, cx) = open(cx);
    assert_eq!(on(cx, &ws, "Plain two."), "");
    assert_eq!(at(cx, &ws, TITLE, 0), "title");
    assert_eq!(on(cx, &ws, "Plain one."), "");
    for (words, said) in [
        ("Rules", "heading level 2"),
        ("first item", "bullet, 1 of 3"),
        ("second item", "bullet"),
        ("inner item", "bullet, level 2"),
        ("third item", "bullet, level 1"),
        ("one item", "item 1, 1 of 2"),
        ("two item", "item 2"),
        ("count spaces", "checkbox, unchecked"),
        ("count again", "unchecked"),
        ("walk the street", "checked"),
        ("quoted words", "quote"),
        ("more quoted", ""),
        ("quoted bullet", "bullet, 1 of 1"),
        ("after the quote", "out of quote"),
        ("called out", "callout"),
        ("toggle callout words", "toggle, open"),
        ("hidden words", ""),
        ("toggle paragraph", "toggle, open"),
        ("under it", ""),
        ("after the toggle", "out of toggle"),
        ("fn a()", "code, Rust"),
    ] {
        assert_eq!(on(cx, &ws, words), said, "{words}");
    }
    // the next line of the same code
    let code = block_with_text(&ws, cx, "fn a()");
    assert_eq!(at(cx, &ws, code, "fn a() {}\n".len()), "");
    assert_eq!(on(cx, &ws, "after the code"), "out of code");

    for (words, said) in [
        ("Price", "table, 3 rows, 2 columns, row 1"),
        ("Stock", "column 2"),
        ("twelve", "Price, row 2"),
    ] {
        assert_eq!(on(cx, &ws, words), said, "{words}");
    }
    // the cell beside "twelve" holds no words
    let empty = blocks(cx, &ws, |b| {
        matches!(b.kind, BlockKind::Text) && b.text.text.is_empty()
    });
    assert_eq!(at(cx, &ws, empty[0], 0), "Stock, empty");
    assert_eq!(on(cx, &ws, "thirteen"), "Price, row 3");

    let pictures = blocks(cx, &ws, |b| matches!(b.kind, BlockKind::Image { .. }));
    assert_eq!(at(cx, &ws, pictures[0], 0), "picture, two bays");
    assert_eq!(at(cx, &ws, pictures[1], 0), "picture, no description");
    let divider = blocks(cx, &ws, |b| matches!(b.kind, BlockKind::Divider));
    assert_eq!(at(cx, &ws, divider[0], 0), "divider");
    assert_eq!(on(cx, &ws, "the end"), "");
}

#[gpui::test]
fn two_boxes_that_are_said_alike_are_each_told(cx: &mut TestAppContext) {
    let (ws, cx) = open(cx);
    assert_eq!(on(cx, &ws, "count spaces"), "checkbox, unchecked");
    // the same word for each, and each a new message
    for words in ["count again", "count spaces", "count again"] {
        assert_eq!(on(cx, &ws, words), "unchecked", "{words}");
    }
}

#[gpui::test]
fn nothing_is_said_while_words_are_selected_or_the_note_has_no_keys(cx: &mut TestAppContext) {
    let (ws, cx) = open(cx);
    assert_eq!(on(cx, &ws, "count spaces"), "checkbox, unchecked");
    let bullet = block_with_text(&ws, cx, "first item");
    let range = (Pos::new(bullet, 0), Pos::new(bullet, 5));
    assert_eq!(heard(cx, &ws, range.0, range.1), "");
    // what was said last stays, and is no new message
    assert_eq!(
        line(cx).map(|l| l.1).as_deref(),
        Some("checkbox, unchecked")
    );
    assert_eq!(on(cx, &ws, "first item"), "bullet, 1 of 3");

    // the keys leave the note: the line goes, and a move made meanwhile waits
    cx.update(|window, _| window.activate_window());
    draw(cx, &ws, DESK);
    cx.update(|window, app| {
        let elsewhere = ws.read(app).focus.clone();
        window.focus(&elsewhere, app);
    });
    draw(cx, &ws, DESK);
    assert_eq!(line(cx), None);
    assert_eq!(on(cx, &ws, "Rules"), "");
    assert_eq!(line(cx), None);
    cx.update(|window, app| {
        let editor = ws.read(app).editor.clone().expect("the note is open");
        let note = editor.read(app).focus.clone();
        window.focus(&note, app);
    });
    draw(cx, &ws, DESK);
    assert_eq!(line(cx).map(|l| l.1).as_deref(), Some("heading level 2"));
}

#[gpui::test]
fn nothing_is_worked_out_while_no_screen_reader_is_connected(cx: &mut TestAppContext) {
    let (ws, cx) = open_files(cx, &[("Parking.xml".to_owned(), NOTE.to_owned())]);
    draw(cx, &ws, DESK);
    let looked = |cx: &mut VisualTestContext| {
        ws.read_with(cx, |w, cx| {
            let editor = w.editor.as_ref().expect("the note is open").read(cx);
            editor.looked_for_a_reader()
        })
    };
    assert!(!looked(cx));
    listen(cx, &ws, DESK);
    press(cx, "Plain one.");
    draw(cx, &ws, DESK);
    assert!(looked(cx));
}

#[gpui::test]
fn what_changes_in_the_block_under_the_cursor_is_said(cx: &mut TestAppContext) {
    let (ws, cx) = open(cx);
    assert_eq!(on(cx, &ws, "count spaces"), "checkbox, unchecked");
    assert_eq!(keys(cx, &ws, "cmd-shift-enter"), "checked");
    assert_eq!(keys(cx, &ws, "cmd-shift-enter"), "unchecked");
    // words typed change no kind
    assert_eq!(heard_after(cx, &ws, |cx| cx.simulate_input("x")), "");

    on(cx, &ws, "Rules");
    for (strokes, said) in [
        ("cmd-alt-3", "heading level 3"),
        ("cmd-alt-0", "text"),
        ("cmd-shift-8", "bullet"),
        ("cmd-alt-t", "checkbox, unchecked"),
    ] {
        assert_eq!(keys(cx, &ws, strokes), said, "{strokes}");
    }

    assert_eq!(on(cx, &ws, "third item"), "bullet, 3 of 3");
    assert_eq!(keys(cx, &ws, "tab"), "level 2");
    assert_eq!(keys(cx, &ws, "shift-tab"), "level 1");

    assert_eq!(on(cx, &ws, "toggle paragraph"), "toggle, open");
    let toggle = block_with_text(&ws, cx, "toggle paragraph");
    assert_eq!(fold(cx, &ws, toggle), "folded");
    assert_eq!(fold(cx, &ws, toggle), "open");
}

#[gpui::test]
fn a_new_item_is_named_and_a_typed_list_mark_is_heard(cx: &mut TestAppContext) {
    let (ws, cx) = open(cx);
    let third = block_with_text(&ws, cx, "third item");
    assert_eq!(at(cx, &ws, third, "third item".len()), "bullet, 3 of 3");
    assert_eq!(keys(cx, &ws, "enter"), "bullet");

    let plain = block_with_text(&ws, cx, "Plain two.");
    // no list is said to be left
    assert_eq!(at(cx, &ws, plain, 0), "");
    assert_eq!(heard_after(cx, &ws, |cx| cx.simulate_input("- ")), "bullet");
}

#[gpui::test]
fn a_link_is_said_on_the_way_into_it_from_the_words_beside_it(cx: &mut TestAppContext) {
    let (ws, cx) = open(cx);
    let id = block_with_text(&ws, cx, "read the rules first");
    let (start, end) = ("read ".len(), "read the rules".len());
    for (offset, said) in [
        (0, ""),
        (start, "link"),
        (start + 3, ""),
        (end, ""),
        (end - 1, "link"),
    ] {
        assert_eq!(at(cx, &ws, id, offset), said, "at {offset}");
    }
    // a line move that lands in it says nothing of the link
    on(cx, &ws, "Plain two.");
    assert_eq!(at(cx, &ws, id, start + 1), "");

    let note = blocks(cx, &ws, |b| b.text.text.starts_with("see "));
    assert_eq!(at(cx, &ws, note[0], 0), "");
    assert_eq!(at(cx, &ws, note[0], "see ".len()), "link");
}
