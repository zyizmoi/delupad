//! What a screen reader is told: every control has a name and a role, the open note is read block
//! by block, what a layer covers is out of reach, and no key is in the tree.

use super::ai_page::{Device, press_add_key};
use super::{
    block_with_text, caret_point, draw, open_files, open_with_note, open_with_text, ready_remote,
    text_block,
};
use crate::app::{Confirm, View, Workspace};
use crate::settings::Page;
use gpui::{AccessibleAction, Entity, Role, TestAppContext, Toggled, VisualTestContext, point, px};

const PHONE: (f32, f32) = (390., 844.);
const DESK: (f32, f32) = (1280., 800.);
/// Words only the open note says.
const WORDS: &str = "parking quota";

/// One of every block read so far.
const EVERY: &str = "# Parking

Cities copy the same quota.

## Rules

- first
    - inner
- second

1. one
2. two

- [ ] count spaces
- [x] walk the street

> quoted words

> [!note]
> called out

```rust
fn main() {}
```
";

/// The note's own node: the edit box, or the document when read-only.
fn note_node(
    update: &gpui::accesskit::TreeUpdate,
) -> Option<&(gpui::accesskit::NodeId, gpui::accesskit::Node)> {
    update.nodes.iter().find(|(_, node)| {
        matches!(node.role(), Role::Document | Role::MultilineTextInput)
            && node.label() == Some("Note")
    })
}

/// What stands under the note, in reading order: one line a node, indented as it nests. The
/// lines of words under each are left out.
fn note(cx: &mut VisualTestContext) -> Vec<String> {
    let update = cx.update(|window, _| window.a11y_tree_for_test().expect("a tree was sent"));
    let node = |id| {
        let found = update.nodes.iter().find(|(node, _)| *node == id);
        &found.expect("a child is in the tree").1
    };
    fn walk<'a>(
        parent: &'a gpui::accesskit::Node,
        depth: usize,
        node: &impl Fn(gpui::accesskit::NodeId) -> &'a gpui::accesskit::Node,
        out: &mut Vec<String>,
    ) {
        for &id in parent.children() {
            let child = node(id);
            if child.role() == Role::TextRun {
                continue;
            }
            if child.role() == Role::GenericContainer {
                walk(child, depth, node, out);
                continue;
            }
            let name = child.label().or_else(|| child.value()).unwrap_or_default();
            let mut line = format!("{}{:?} {name:?}", "  ".repeat(depth), child.role());
            if let Some(called) = child.role_description() {
                line.push_str(&format!(" ({called})"));
            }
            match child.toggled() {
                Some(Toggled::True) => line.push_str(" [x]"),
                Some(_) => line.push_str(" [ ]"),
                None => {}
            }
            out.push(line);
            walk(child, depth + 1, node, out);
        }
    }
    let mut out = vec![];
    if let Some((_, root)) = note_node(&update) {
        walk(root, 0, &node, &mut out);
    }
    out
}

/// One node as a screen reader gets it.
#[derive(Debug, Clone)]
pub(super) struct Said {
    pub(super) role: Role,
    pub(super) name: String,
    pub(super) pressable: bool,
    pub(super) toggled: Option<Toggled>,
    live: bool,
}

/// The frame's tree, without the nodes a screen reader skips (the unnamed containers). A
/// container that takes a press, holds nothing and is smaller than the window is kept: that is a
/// control nobody named (a scrim is the window's size).
pub(super) fn said(cx: &mut VisualTestContext) -> Vec<Said> {
    let (update, width, height) = cx.update(|window, _| {
        let size = window.viewport_size();
        let scale = window.scale_factor();
        (
            window.a11y_tree_for_test().expect("a tree was sent"),
            f64::from(f32::from(size.width) * scale),
            f64::from(f32::from(size.height) * scale),
        )
    });
    update
        .nodes
        .iter()
        .filter(|(_, node)| match node.role() {
            Role::Window | Role::TextRun => false,
            Role::GenericContainer => {
                node.supports_action(AccessibleAction::Click)
                    && node.children().is_empty()
                    && node.bounds().is_some_and(|bounds| {
                        bounds.x1 - bounds.x0 < width - 1. || bounds.y1 - bounds.y0 < height - 1.
                    })
            }
            _ => true,
        })
        .map(|(_, node)| Said {
            role: node.role(),
            name: node
                .label()
                .or_else(|| node.value())
                .unwrap_or_default()
                .to_owned(),
            pressable: node.supports_action(AccessibleAction::Click),
            toggled: node.toggled(),
            live: node.live().is_some(),
        })
        .collect()
}

/// Opens `size` with a screen reader listening.
pub(super) fn listen(cx: &mut VisualTestContext, ws: &Entity<Workspace>, size: (f32, f32)) {
    cx.update(|window, _| window.activate_a11y_for_test());
    draw(cx, ws, size);
    draw(cx, ws, size);
}

fn find<'a>(tree: &'a [Said], name: &str) -> &'a Said {
    tree.iter()
        .find(|node| node.name == name)
        .unwrap_or_else(|| panic!("no node named {name:?} in {tree:#?}"))
}

fn has(tree: &[Said], name: &str) -> bool {
    tree.iter().any(|node| node.name == name)
}

fn reads_the_note(tree: &[Said]) -> bool {
    tree.iter().any(|node| node.name.contains(WORDS))
}

/// Nothing that can be pressed goes without a name.
fn assert_all_named(tree: &[Said]) {
    let unnamed: Vec<&Said> = tree
        .iter()
        .filter(|node| node.pressable && node.name.trim().is_empty())
        .collect();
    assert!(unnamed.is_empty(), "{unnamed:#?}");
}

/// Whether a reader calls `node` by `name`: a line of words is no node it stops at.
fn named(node: &gpui::accesskit::Node, name: &str) -> bool {
    node.role() != Role::TextRun && node.label().or_else(|| node.value()) == Some(name)
}

/// The screen reader's press on the node named `name`.
pub(super) fn press(cx: &mut VisualTestContext, name: &str) {
    act(cx, name, AccessibleAction::Click);
}

/// What a screen reader asks of the node named `name`.
fn act(cx: &mut VisualTestContext, name: &str, action: AccessibleAction) {
    cx.update(|window, app| {
        let update = window.a11y_tree_for_test().expect("a tree was sent");
        let (id, _) = update
            .nodes
            .iter()
            .find(|(_, node)| named(node, name))
            .unwrap_or_else(|| panic!("no node named {name:?}"));
        window.a11y_act_for_test(*id, action, app);
    });
    cx.run_until_parked();
}

#[gpui::test]
fn the_phones_controls_are_named_and_answer_a_press(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    listen(cx, &ws, PHONE);
    let tree = said(cx);
    assert_all_named(&tree);
    let more = find(&tree, "More");
    assert_eq!(more.role, Role::Button);
    assert!(more.pressable);

    press(cx, "More");
    draw(cx, &ws, PHONE);
    assert!(
        ws.read_with(cx, |w, _| w.doc_menu),
        "the press opened the menu"
    );
    let tree = said(cx);
    assert_all_named(&tree);
    assert!(
        tree.iter().any(|node| node.role == Role::MenuItem),
        "{tree:#?}"
    );
}

#[gpui::test]
fn an_open_menu_is_all_there_is_to_reach(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    listen(cx, &ws, PHONE);
    press(cx, "More");
    for _ in 0..3 {
        draw(cx, &ws, PHONE);
    }
    let tree = said(cx);
    assert_all_named(&tree);
    assert!(!reads_the_note(&tree), "{tree:#?}");
    // the button that opened the menu is out of reach (the menu has its name)
    assert!(
        !tree
            .iter()
            .any(|node| node.name == "More" && node.role == Role::Button),
        "{tree:#?}"
    );
    // the key hint is not spelled out as part of the name
    assert_eq!(find(&tree, "Find and replace").role, Role::MenuItem);
    // a row with a tooltip is still called by its own words
    press(cx, "View");
    for _ in 0..3 {
        draw(cx, &ws, PHONE);
    }
    let tree = said(cx);
    assert_eq!(find(&tree, "Focus").role, Role::MenuItemCheckBox);
}

#[gpui::test]
fn the_ai_pages_rows_name_their_buttons(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    ws.update(cx, |w, cx| {
        w.open_settings(Page::Reader, cx);
        cx.notify();
    });
    let size = (1440., 2400.);
    draw(cx, &ws, size);
    listen(cx, &ws, size);
    let tree = said(cx);
    assert_all_named(&tree);
    find(&tree, "OpenAI, Your own API key");
    find(&tree, "Ask questions about my writing, Set up");
}

#[gpui::test]
fn the_desktops_controls_are_named(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    listen(cx, &ws, DESK);
    let tree = said(cx);
    assert_all_named(&tree);
    assert!(find(&tree, "More").pressable);
}

#[gpui::test]
fn a_note_is_read_block_by_block(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, EVERY);
    listen(cx, &ws, DESK);
    assert_eq!(
        note(cx),
        [
            r#"Heading "Parking" (title)"#,
            r#"Heading "Parking" (heading level 1)"#,
            r#"Label "Cities copy the same quota.""#,
            r#"Heading "Rules" (heading level 2)"#,
            r#"ListItem "first" (bullet, 1 of 2)"#,
            r#"ListItem "inner" (bullet, 1 of 1, level 2)"#,
            r#"ListItem "second" (bullet, 2 of 2)"#,
            r#"ListItem "one" (item 1, 1 of 2)"#,
            r#"ListItem "two" (item 2, 2 of 2)"#,
            r#"CheckBox "count spaces" [ ]"#,
            r#"CheckBox "walk the street" [x]"#,
            r#"Blockquote "quote""#,
            r#"  Label "quoted words""#,
            r#"Group "callout""#,
            r#"  Label "called out""#,
            r#"Label "code, Rust""#,
            r#"Label "fn main() {}""#,
        ]
    );
    let tree = said(cx);
    assert_all_named(&tree);
    // the rows draw no button of their own for a number or a box
    assert!(!has(&tree, "1."), "{tree:#?}");
    // tools/mac-ui/flows.mjs finds the open note by this name and role.
    let page = find(&tree, "Note");
    assert_eq!(page.role, Role::MultilineTextInput);
}

#[gpui::test]
fn a_folded_toggle_reads_its_first_line_and_a_press_opens_it(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(
        cx,
        "# Parking\n\n> [!note]-\n> **Sources**\n>\n> folded words\n",
    );
    listen(cx, &ws, DESK);
    let folded = [
        r#"Heading "Parking" (title)"#,
        r#"Heading "Parking" (heading level 1)"#,
        r#"Group "Sources" (toggle, folded)"#,
    ];
    assert_eq!(note(cx), folded);
    // the chevron draws no second button for it
    assert!(!has(&said(cx), "Toggle"));

    press_the(cx, Role::Group, "Sources");
    draw(cx, &ws, DESK);
    let read = note(cx);
    assert!(
        read.contains(&r#"Group "toggle, open""#.to_owned()),
        "{read:#?}"
    );
    assert!(
        read.contains(&r#"  Label "folded words""#.to_owned()),
        "{read:#?}"
    );
}

#[gpui::test]
fn a_screen_readers_press_ticks_folds_and_places_the_caret(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(
        cx,
        "# Parking\n\n## Rules\n\nCount the spaces.\n\n- [ ] walk\n",
    );
    listen(cx, &ws, DESK);

    press(cx, "walk");
    draw(cx, &ws, DESK);
    assert!(note(cx).contains(&r#"CheckBox "walk" [x]"#.to_owned()));

    act(cx, "Rules", AccessibleAction::Collapse);
    draw(cx, &ws, DESK);
    let folded = [
        r#"Heading "Parking" (title)"#,
        r#"Heading "Parking" (heading level 1)"#,
        r#"Heading "Rules" (heading level 2, folded)"#,
    ];
    assert_eq!(note(cx), folded);

    // a press on a folded block opens it
    press(cx, "Rules");
    draw(cx, &ws, DESK);
    assert!(note(cx).contains(&r#"Label "Count the spaces.""#.to_owned()));

    press(cx, "Count the spaces.");
    draw(cx, &ws, DESK);
    let at = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note is open").read(cx);
        e.core
            .text_of(e.core.sel.head.block)
            .map(|text| text.text.clone())
    });
    assert_eq!(at.as_deref(), Some("Count the spaces."));
}

/// A press on the node of this role and name, where another node shares the name.
fn press_the(cx: &mut VisualTestContext, role: Role, name: &str) {
    cx.update(|window, app| {
        let update = window.a11y_tree_for_test().expect("a tree was sent");
        let (id, _) = update
            .nodes
            .iter()
            .find(|(_, node)| node.role() == role && named(node, name))
            .unwrap_or_else(|| panic!("no {role:?} named {name:?}"));
        window.a11y_act_for_test(*id, AccessibleAction::Click, app);
    });
    cx.run_until_parked();
}

/// Where the node named `name` is in the window.
fn place(cx: &mut VisualTestContext, name: &str) -> gpui::accesskit::Rect {
    cx.update(|window, _| {
        let update = window.a11y_tree_for_test().expect("a tree was sent");
        // the one node that carries the scroll offset
        let scrolled = update
            .nodes
            .iter()
            .find_map(|(_, node)| node.transform().copied())
            .expect("the note's nodes are under a scroll offset");
        let (_, node) = update
            .nodes
            .iter()
            .find(|(_, node)| named(node, name))
            .unwrap_or_else(|| panic!("no node named {name:?}"));
        let rect = scrolled.transform_rect_bbox(node.bounds().expect("a node has a place"));
        let scale = f64::from(window.scale_factor());
        gpui::accesskit::Rect {
            x0: rect.x0 / scale,
            y0: rect.y0 / scale,
            x1: rect.x1 / scale,
            y1: rect.y1 / scale,
        }
    })
}

#[gpui::test]
fn a_block_has_its_place_and_is_scrolled_into_view(cx: &mut TestAppContext) {
    let paragraphs: String = (0..200).map(|i| format!("Paragraph {i}.\n\n")).collect();
    let (ws, cx) = open_with_text(cx, &format!("# Parking\n\n{paragraphs}"));
    listen(cx, &ws, DESK);
    let first = place(cx, "Paragraph 0.");
    let painted = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note is open").read(cx);
        let unit = e
            .core
            .units()
            .into_iter()
            .find(|u| {
                e.core
                    .text_of(u.id)
                    .is_some_and(|t| t.text == "Paragraph 0.")
            })
            .expect("the first paragraph");
        e.block_bounds.borrow()[&unit.id]
    });
    assert!(
        (first.y0 - f64::from(f32::from(painted.top()))).abs() < 1.,
        "{first:?} {painted:?}"
    );
    let second = place(cx, "Paragraph 1.");
    assert!(second.y0 >= first.y1 - 1., "{first:?} {second:?}");
    // a paragraph the page has not drawn has a place below the screen
    let last = place(cx, "Paragraph 199.");
    assert!(last.y0 > f64::from(DESK.1), "{last:?}");

    // what is on screen already stays where it is
    act(cx, "Paragraph 0.", AccessibleAction::ScrollIntoView);
    draw(cx, &ws, DESK);
    assert_eq!(place(cx, "Paragraph 0."), first);

    act(cx, "Paragraph 199.", AccessibleAction::ScrollIntoView);
    for _ in 0..4 {
        draw(cx, &ws, DESK);
    }
    let shown = place(cx, "Paragraph 199.");
    assert!(shown.y0 >= 0. && shown.y1 <= f64::from(DESK.1), "{shown:?}");
}

#[gpui::test]
fn no_note_tree_is_built_while_no_screen_reader_is_connected(cx: &mut TestAppContext) {
    crate::editor::a11y::BUILT.set(0);
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, DESK);
    draw(cx, &ws, PHONE);
    assert_eq!(crate::editor::a11y::BUILT.get(), 0);
    listen(cx, &ws, DESK);
    assert!(crate::editor::a11y::BUILT.get() > 0);
}

/// The regions of the window are cached views: a frame that replays one must not drop it.
#[gpui::test]
fn a_still_frame_keeps_every_node(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    listen(cx, &ws, DESK);
    let names = |tree: Vec<Said>| {
        let mut names: Vec<String> = tree.into_iter().map(|node| node.name).collect();
        names.sort();
        names
    };
    let first = names(said(cx));
    assert!(!first.is_empty());
    draw(cx, &ws, DESK);
    assert_eq!(names(said(cx)), first);
}

#[gpui::test]
fn a_sheet_takes_what_it_covers_out_of_reach(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    listen(cx, &ws, PHONE);
    assert!(has(&said(cx), "More"));
    cx.update(|window, app| ws.update(app, |w, cx| w.open_note_sheet(window, cx)));
    for _ in 0..3 {
        draw(cx, &ws, PHONE);
    }
    let tree = said(cx);
    assert_all_named(&tree);
    assert!(find(&tree, "Close").pressable);
    assert!(!has(&tree, "More"), "the header is under the sheet");
    assert!(!reads_the_note(&tree), "so is the note");
}

/// The frame's note node has the focus a screen reader is told of.
fn the_note_has_the_keys(cx: &mut VisualTestContext) -> bool {
    let update = cx.update(|window, _| window.a11y_tree_for_test().expect("a tree was sent"));
    note_node(&update).is_some_and(|(id, _)| update.focus == *id)
}

/// The middle of the note's own node, in the tree's pixels.
fn middle_of_the_note(cx: &mut VisualTestContext) -> (f64, f64) {
    let update = cx.update(|window, _| window.a11y_tree_for_test().expect("a tree was sent"));
    let bounds = note_node(&update).and_then(|(_, note)| note.bounds());
    let bounds = bounds.expect("the note is told, and where it is");
    ((bounds.x0 + bounds.x1) / 2., (bounds.y0 + bounds.y1) / 2.)
}

/// What the bar over a selected picture takes of the window: from its first button to its last.
fn picture_bar(cx: &mut VisualTestContext) -> gpui::accesskit::Rect {
    let update = cx.update(|window, _| window.a11y_tree_for_test().expect("a tree was sent"));
    let button = |name: &str| {
        let node = update.nodes.iter().find(|(_, node)| named(node, name));
        let bounds = node.and_then(|(_, node)| node.bounds());
        bounds.unwrap_or_else(|| panic!("no button {name:?} on the bar"))
    };
    button("Edit caption").union(button("Copy"))
}

#[gpui::test]
fn a_bar_over_the_middle_of_the_page_leaves_the_note_that_has_the_keys(cx: &mut TestAppContext) {
    let lines = |n| "<p>Cities copy the same parking quota.</p>\n".repeat(n);
    let note = format!(
        "<title>Parking</title>\n{}<img src=\".assets/map.png\" width=\"100\" \
         caption=\"the old map\"/>\n{}",
        lines(14),
        lines(30),
    );
    // the file is no picture; a file there is enough to have a viewer open on it
    let (ws, cx) = open_files(
        cx,
        &[
            ("Parking.xml".to_owned(), note),
            (".assets/map.png".to_owned(), "map".to_owned()),
        ],
    );
    listen(cx, &ws, DESK);
    let (x, y) = middle_of_the_note(cx);
    press(cx, "the old map");
    draw(cx, &ws, DESK);
    // the picture is well down the page: scroll until its bar is across the middle
    let bar = picture_bar(cx);
    let scale = cx.update(|window, _| f64::from(window.scale_factor()));
    let down = ((bar.y0 + bar.y1) / 2. - y) / scale;
    ws.update(cx, |w, cx| {
        let editor = w.editor.clone().expect("the note is open");
        editor.update(cx, |e, cx| {
            e.page.scroll_by(px(down as f32));
            cx.notify();
        });
    });
    draw(cx, &ws, DESK);
    let bar = picture_bar(cx);
    assert!(
        bar.x0 < x && x < bar.x1 && bar.y0 < y && y < bar.y1,
        "the bar is over the middle of the page: {bar:?}, {x} {y}"
    );
    assert!(the_note_has_the_keys(cx), "{:#?}", said(cx));
    assert!(reads_the_note(&said(cx)));

    // the picture viewer takes the keys, so the note under it is out of reach
    press(cx, "the old map");
    draw(cx, &ws, DESK);
    let tree = said(cx);
    assert!(!reads_the_note(&tree), "{tree:#?}");
}

#[gpui::test]
fn the_outline_sheet_keeps_a_reader_off_the_note_that_has_the_keys(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(
        cx,
        "# Parking\n\n## Rules\n\nCities copy the parking quota.\n",
    );
    listen(cx, &ws, PHONE);
    press(cx, "Cities copy the parking quota.");
    draw(cx, &ws, PHONE);
    assert!(the_note_has_the_keys(cx));
    ws.update(cx, |w, cx| w.open_outline_sheet(cx));
    // it slides up, and holds nothing off until it is on screen
    draw(cx, &ws, PHONE);
    crate::clock::advance(std::time::Duration::from_millis(600));
    draw(cx, &ws, PHONE);
    let tree = said(cx);
    assert!(has(&tree, "Rules"), "the sheet's rows: {tree:#?}");
    assert!(!reads_the_note(&tree), "{tree:#?}");
}

#[gpui::test]
fn the_connections_sheet_is_not_modal_and_the_note_is_still_read(cx: &mut TestAppContext) {
    const NARROW: (f32, f32) = (700., 800.);
    let (ws, cx) = open_with_note(cx);
    listen(cx, &ws, NARROW);
    ws.update(cx, |w, cx| {
        w.gx.note_connections = true;
        cx.notify();
    });
    draw(cx, &ws, NARROW);
    draw(cx, &ws, NARROW);
    assert!(cx.debug_bounds("gx-panel-sheet").is_some());
    ws.update_in(cx, |w, window, cx| w.gx_focus_panel(true, window, cx));
    draw(cx, &ws, NARROW);
    assert!(!the_note_has_the_keys(cx), "the keys are in the panel");
    let update = cx.update(|window, _| window.a11y_tree_for_test().expect("a tree was sent"));
    let sheet = update
        .nodes
        .iter()
        .find(|(_, node)| node.role() == Role::Dialog && named(node, "Connections"));
    assert!(!sheet.expect("told as a dialog").1.is_modal());
    let tree = said(cx);
    assert!(reads_the_note(&tree), "{tree:#?}");
    assert_all_named(&tree);

    // A layer that is modal still takes the note out of reach, sheet or no sheet.
    ws.update(cx, |w, cx| {
        w.mobile.drawer = true;
        cx.notify();
    });
    for _ in 0..3 {
        draw(cx, &ws, NARROW);
    }
    let tree = said(cx);
    assert!(!reads_the_note(&tree), "{tree:#?}");
}

#[gpui::test]
fn the_drawers_controls_are_named_and_the_page_behind_is_out_of_reach(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    listen(cx, &ws, PHONE);
    ws.update(cx, |w, cx| {
        w.mobile.drawer = true;
        cx.notify();
    });
    for _ in 0..3 {
        draw(cx, &ws, PHONE);
    }
    let tree = said(cx);
    assert_all_named(&tree);
    assert!(find(&tree, "Settings").pressable);
    assert!(!reads_the_note(&tree), "the note is under the drawer");
}

#[gpui::test]
fn the_selection_bars_glyphs_are_named(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_text(cx, "# Parking\n\nalpha beta gamma delta\n");
    draw(cx, &ws, PHONE);
    let (block, _) = text_block(&ws, cx);
    let at = caret_point(&ws, cx, block, 2) + point(px(2.), px(6.));
    let touch = |phase| gpui::TouchEvent {
        id: gpui::TouchId(6),
        phase,
        position: at,
        predicted_position: None,
        force: None,
    };
    cx.simulate_event(touch(gpui::TouchPhase::Started));
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(600));
    cx.run_until_parked();
    draw(cx, &ws, PHONE);
    cx.simulate_event(touch(gpui::TouchPhase::Ended));
    draw(cx, &ws, PHONE);
    listen(cx, &ws, PHONE);
    let shown = cx.debug_bounds("selection-bar");
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
    assert!(shown.is_some(), "the bar is up");
    let tree = said(cx);
    assert_all_named(&tree);
    for name in ["Highlight", "Copy"] {
        assert_eq!(find(&tree, name).role, Role::Button, "{name}");
    }
}

#[gpui::test]
fn a_settings_switch_is_called_by_its_row(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    ws.update(cx, |w, cx| {
        w.open_settings(Page::General, cx);
        cx.notify();
    });
    let size = (1280., 2400.);
    draw(cx, &ws, size);
    listen(cx, &ws, size);
    assert!(ws.read_with(cx, |w, _| w.view == View::Settings));
    let tree = said(cx);
    assert_all_named(&tree);
    // the row's title is told as text, and then the switch called by it
    let switch = |tree: &[Said]| {
        tree.iter()
            .find(|node| node.role == Role::Switch && node.name == "Keep my line in the middle")
            .cloned()
            .expect("the switch")
    };
    let found = switch(&tree);
    assert!(found.pressable);
    let on = |on: bool| Some(Toggled::from(on));
    assert_eq!(found.toggled, on(crate::settings::typewriter()));
    let before = crate::settings::typewriter();
    press_the(cx, Role::Switch, "Keep my line in the middle");
    draw(cx, &ws, size);
    assert_eq!(crate::settings::typewriter(), !before);
    assert_eq!(switch(&said(cx)).toggled, on(!before));
}

#[gpui::test]
fn a_typed_key_is_not_in_the_tree(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-0000000000009876"]);
    let (ws, cx) = open_with_note(cx);
    ws.update(cx, |w, cx| {
        w.open_settings(Page::Reader, cx);
        cx.notify();
    });
    draw(cx, &ws, PHONE);
    press_add_key(&ws, cx, PHONE, 400.);
    cx.simulate_input("sk-test-0000000000009876");
    listen(cx, &ws, PHONE);
    let tree = said(cx);
    assert_eq!(find(&tree, "Key entered").role, Role::PasswordInput);
    let update = cx
        .update(|window, _| window.a11y_tree_for_test())
        .expect("a tree was sent");
    let whole = format!("{update:?}");
    assert!(
        !whole.contains("sk-test") && !whole.contains("9876"),
        "{whole}"
    );
}

#[gpui::test]
fn a_saved_key_says_what_the_screen_shows(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["AIzaSyHIDDENHIDDENHIDDEN4321"]);
    use crate::delu_settings::{Provider, save_test_key};
    const KEY: &str = "AIzaSyHIDDENHIDDENHIDDEN4321";
    let (ws, cx) = open_with_note(cx);
    cx.update(|_, app| save_test_key(app, Provider::Google, KEY));
    ws.update(cx, |w, cx| {
        w.set_pref(
            |p| {
                p.reader.provider = Provider::Google;
                p.reader.consent_once = true;
                p.reader.consent_version = 1;
            },
            cx,
        );
        w.open_settings(Page::Reader, cx);
        cx.notify();
    });
    let size = (1440., 2400.);
    draw(cx, &ws, size);
    listen(cx, &ws, size);
    let tree = said(cx);
    assert!(has(&tree, "Key saved, starts AIza, ends 4321"), "{tree:#?}");
    assert!(!tree.iter().any(|node| node.name.contains("HIDDEN")));
}

#[gpui::test]
fn the_undo_message_is_announced(cx: &mut TestAppContext) {
    use crate::design::toast::{Toast, ToastTone, show};
    let (ws, cx) = open_with_note(cx);
    listen(cx, &ws, PHONE);
    cx.update(|window, app| {
        show(
            window.window_handle(),
            Toast::new(ToastTone::Success, "Moved to Trash")
                .action("Undo", |_, _| {})
                .close_button(),
            app,
        );
    });
    draw(cx, &ws, PHONE);
    let tree = said(cx);
    let message = find(&tree, "Moved to Trash");
    assert_eq!(message.role, Role::Status);
    assert!(message.live);
    assert_eq!(find(&tree, "Undo").role, Role::Button);
    assert_eq!(find(&tree, "Close").role, Role::Button);
}

#[gpui::test]
fn a_tables_cells_are_called_by_their_columns(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(
        cx,
        "# Parking\n\n| Item | Price |\n| --- | --- |\n| Pen | 12 |\n| Ink |  |\n",
    );
    listen(cx, &ws, DESK);
    assert_eq!(
        note(cx),
        [
            r#"Heading "Parking" (title)"#,
            r#"Heading "Parking" (heading level 1)"#,
            r#"Group "3 rows, 2 columns" (table)"#,
            r#"  Cell "Item""#,
            r#"  Cell "Price""#,
            r#"  Cell "Item: Pen""#,
            r#"  Cell "Price: 12""#,
            r#"  Cell "Item: Ink""#,
            r#"  Cell "Price: empty""#,
        ]
    );
    press(cx, "Price: 12");
    draw(cx, &ws, DESK);
    let at = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note is open").read(cx);
        e.core
            .text_of(e.core.sel.head.block)
            .map(|text| text.text.clone())
    });
    assert_eq!(at.as_deref(), Some("12"));
}

/// Links, formulas, a picture and the cards, the first note of a folder of two.
const CARDS: &str = concat!(
    "<title>Parking</title>\n",
    "<p>Read <a href=\"https://example.com/plan\">the plan</a> first.</p>\n",
    "<p>The area is <latex>\\pi r^2</latex> today.</p>\n",
    "<p><button action=\"OpenLink\" src=\"https://example.com/map\">Open the map</button></p>\n",
    "<img src=\"map.png\" width=\"40\" caption=\"the old map\"/>\n",
    "<img src=\"plan.png\" width=\"40\"/>\n",
    "<hr/>\n",
    "<countdown duration=\"90\" start-time=\"0\" notify=\"false\" color=\"blue\" timing=\"false\"/>\n",
    "<figure view-type=\"Card\"><source path=\"/nowhere/notes.zip\" name=\"notes.zip\"/></figure>\n",
    "<sub-page-list/>\n",
);

fn open_cards(cx: &mut TestAppContext) -> (Entity<Workspace>, &mut VisualTestContext) {
    let (ws, cx) = open_files(
        cx,
        &[
            ("Parking.xml".to_owned(), CARDS.to_owned()),
            (
                "Visitors.xml".to_owned(),
                "<title>Visitors</title>\n<p>x</p>\n".to_owned(),
            ),
        ],
    );
    ws.update_in(cx, |w, window, cx| {
        let parking = w.entries.iter().find(|e| e.title == "Parking");
        let id = parking.expect("the note is listed").id.clone();
        w.open(&id, window, cx);
    });
    cx.run_until_parked();
    (ws, cx)
}

#[gpui::test]
fn links_formulas_pictures_and_cards_are_read(cx: &mut TestAppContext) {
    let (ws, cx) = open_cards(cx);
    listen(cx, &ws, DESK);
    assert_eq!(
        note(cx),
        [
            r#"Heading "Parking" (title)"#,
            r#"Label "Read the plan first.""#,
            r#"Link "the plan""#,
            r#"Label "The area is formula \\pi r^2 today.""#,
            r#"Button "Open the map""#,
            r#"Image "the old map" (picture)"#,
            r#"Image "no description" (picture)"#,
            r#"Label "divider""#,
            r#"Label "countdown, 00 d 00 h 00 min 00 s""#,
            r#"Button "notes.zip, File not found" (file)"#,
            r#"  Button "Preview""#,
            r#"Group "Parking" (page list)"#,
            r#"  Link "Visitors""#,
        ]
    );
    let tree = said(cx);
    assert_all_named(&tree);
    // the rows draw no second button for what the tree reads
    for (role, name) in [(Role::Button, "Preview"), (Role::Link, "Visitors")] {
        let found = tree
            .iter()
            .filter(|node| node.role == role && node.name == name)
            .count();
        assert_eq!(found, 1, "{name}: {tree:#?}");
    }
}

#[gpui::test]
fn a_screen_readers_press_does_what_a_click_does(cx: &mut TestAppContext) {
    let (ws, cx) = open_cards(cx);
    listen(cx, &ws, DESK);
    let at = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| {
        ws.read_with(cx, |w, cx| {
            let e = w.editor.as_ref().expect("the note is open").read(cx);
            e.core.kind_of(e.core.sel.head.block).cloned()
        })
    };

    press(cx, "the plan");
    assert_eq!(cx.opened_url().as_deref(), Some("https://example.com/plan"));
    // a button that is all of its line is that line
    press(cx, "Open the map");
    assert_eq!(cx.opened_url().as_deref(), Some("https://example.com/map"));

    press(cx, "divider");
    draw(cx, &ws, DESK);
    assert!(matches!(
        at(&ws, cx),
        Some(crate::model::BlockKind::Divider)
    ));
    press(cx, "notes.zip, File not found");
    draw(cx, &ws, DESK);
    assert!(matches!(
        at(&ws, cx),
        Some(crate::model::BlockKind::File(_))
    ));

    // the sidebar names the note too
    press_the(cx, Role::Link, "Visitors");
    draw(cx, &ws, DESK);
    let read = note(cx);
    assert!(
        read.contains(&r#"Heading "Visitors" (title)"#.to_owned()),
        "{read:#?}"
    );
}

#[gpui::test]
fn a_link_has_the_place_of_its_words(cx: &mut TestAppContext) {
    let (ws, cx) = open_cards(cx);
    listen(cx, &ws, DESK);
    let line = place(cx, "Read the plan first.");
    let link = place(cx, "the plan");
    assert!(
        link.x0 > line.x0 && link.x1 < line.x1,
        "{link:?} within {line:?}"
    );
}

/// A note with a named fallacy, a highlight and a comment on one paragraph.
fn open_marked(cx: &mut TestAppContext) -> (Entity<Workspace>, &mut VisualTestContext) {
    const PARAGRAPH: &str = "Cities copy the same quota. Nobody checks the numbers.";
    let mark = |number: u32, kind: &str, by: &str, quote: &str, more: &str| {
        let start = PARAGRAPH.find(quote).expect("the quoted words");
        let end = start + quote.len();
        format!(
            r#"{{"type":"created","event_id":"ev{number}","at":1,"annotation":{{"id":"01QA48MARK0000000000000000{number}","note_id":"01QA48SELF","kind":"{kind}","by":"{by}","anchor":{{"exact":"{quote}","prefix":"","suffix":"","start":{start},"end":{end}}},"title":"T","body":"B","severity":"medium","state":"open","at":1,"updated_at":1,"model":"mock"{more}}}}}"#
        )
    };
    let marks = [
        mark(
            1,
            "fallacy",
            "ai",
            "Nobody checks",
            r#","fallacy_name":"appeal_to_motive""#,
        ),
        mark(2, "highlight", "user", "the same quota", ""),
        mark(3, "comment", "user", "the numbers", ""),
    ];
    open_files(
        cx,
        &[
            (
                "Parking".to_owned(),
                format!("---\ndelu-id: 01QA48SELF\n---\n# Parking\n\n{PARAGRAPH}\n"),
            ),
            (
                ".delu/annotations/01QA48SELF.jsonl".to_owned(),
                marks.join("\n") + "\n",
            ),
        ],
    )
}

#[gpui::test]
fn marks_are_buttons_after_their_paragraph(cx: &mut TestAppContext) {
    let (ws, cx) = open_marked(cx);
    listen(cx, &ws, DESK);
    draw(cx, &ws, DESK);
    assert_eq!(
        note(cx),
        [
            r#"Heading "Parking" (title)"#,
            r#"Heading "Parking" (heading level 1)"#,
            r#"Label "Cities copy the same quota. Nobody checks the numbers.""#,
            r#"Button "highlighted: the same quota""#,
            r#"Button "Fallacy, appeal to motive: Nobody checks""#,
            r#"Button "Your note: the numbers""#,
        ]
    );
    press(cx, "Fallacy, appeal to motive: Nobody checks");
    let open = ws.read_with(cx, |w, _| w.reader.selected.clone());
    assert_eq!(open.as_deref(), Some("01QA48MARK00000000000000001"));
}

#[gpui::test]
fn words_outside_any_control_are_told(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    ws.update(cx, |w, cx| {
        w.open_settings(Page::General, cx);
        cx.notify();
    });
    let size = (1280., 2400.);
    draw(cx, &ws, size);
    listen(cx, &ws, size);
    let tree = said(cx);
    let help = find(&tree, "The line you are writing stays centred as you type.");
    assert_eq!(help.role, Role::Label);
    assert!(!help.pressable);
    // a control's own words are not told a second time
    let about: Vec<Role> = tree
        .iter()
        .filter(|node| node.name == "About")
        .map(|node| node.role)
        .collect();
    assert_eq!(about, [Role::Button], "{tree:#?}");
}

/// `words` explain something on screen: a node of their own says them, once, and takes no press.
#[track_caller]
pub(super) fn assert_told(tree: &[Said], words: &str) {
    let told: Vec<(Role, bool)> = tree
        .iter()
        .filter(|node| node.name == words)
        .map(|node| (node.role, node.pressable))
        .collect();
    assert_eq!(told, [(Role::Label, false)], "{words:?}: {tree:#?}");
}

/// The share and sync panels have tests of their own, in `share.rs` and `dsync.rs`.
#[gpui::test]
fn a_panel_says_what_explains_its_choice(cx: &mut TestAppContext) {
    let _device = Device::new(true, false, true);
    let (ws, cx) = open_with_note(cx);
    listen(cx, &ws, DESK);

    ws.update_in(cx, |w, window, cx| w.open_share_panel(window, cx));
    settle(cx, &ws, DESK);
    assert_told(
        &said(cx),
        "Share this note with a link anyone can open. It needs your own server.",
    );
    ws.update(cx, |w, cx| w.close_share_panel(cx));

    let (id, days) = ws.update(cx, |w, cx| {
        let id = w.entries.iter().next().expect("the note").id.clone();
        w.confirm = Some(Confirm::Delete {
            rows: vec![w.store.key(&id)],
            batch: false,
        });
        cx.notify();
        (id, w.store.trash_days())
    });
    settle(cx, &ws, DESK);
    assert_told(
        &said(cx),
        &format!("Moved to Trash, then deleted for good after {days} days."),
    );
    ws.update(cx, |w, cx| w.dismiss_confirm(cx));

    // the move dialog asks with its title alone
    ws.update_in(cx, |w, window, cx| w.open_move(vec![id], window, cx));
    settle(cx, &ws, DESK);
    let tree = said(cx);
    assert!(
        tree.iter()
            .any(|node| node.role == Role::Dialog && node.name.starts_with("Move ")),
        "{tree:#?}"
    );
    ws.update(cx, |w, cx| {
        w.move_dlg = None;
        cx.notify();
    });

    ws.update(cx, |w, cx| {
        w.open_settings(Page::Reader, cx);
        cx.notify();
    });
    let tall = (1440., 2400.);
    settle(cx, &ws, tall);
    let tree = said(cx);
    assert_told(&tree, "Needs an AI. Find similar notes works without one.");
    assert_told(
        &tree,
        "Delu compares similar notes and says whether they agree. Needs an AI.",
    );

    // the permission sheet, on a phone: both lines on what is sent
    ready_remote(&ws, cx);
    ws.update(cx, |_, cx| crate::delu_consent::review(cx));
    settle(cx, &ws, PHONE);
    let tree = said(cx);
    assert_told(
        &tree,
        "What you are writing. The paragraphs Delu asks about, with the note\u{2019}s title.",
    );
    assert_told(
        &tree,
        "Passages from your other notes. A few short ones at a time, to see which agree and \
         which disagree.",
    );
}

#[gpui::test]
fn an_open_menu_is_a_menu_and_a_dialog_has_its_name(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    listen(cx, &ws, PHONE);
    press(cx, "More");
    draw(cx, &ws, PHONE);
    let tree = said(cx);
    assert!(tree.iter().any(|node| node.role == Role::Menu), "{tree:#?}");
    assert!(
        tree.iter().all(|node| node.role != Role::Dialog),
        "{tree:#?}"
    );

    ws.update(cx, |w, cx| {
        w.doc_menu = false;
        cx.notify();
    });
    cx.update(|window, app| ws.update(app, |w, cx| w.open_note_sheet(window, cx)));
    draw(cx, &ws, DESK);
    draw(cx, &ws, DESK);
    let tree = said(cx);
    assert!(
        tree.iter()
            .any(|node| node.role == Role::Dialog && node.name == "Note"),
        "{tree:#?}"
    );
}

/// The node of `role` named `name`, as the tree has it.
fn node_named(cx: &mut VisualTestContext, role: Role, name: &str) -> Option<gpui::accesskit::Node> {
    let update = cx.update(|window, _| window.a11y_tree_for_test().expect("a tree was sent"));
    let mut nodes = update.nodes.into_iter().map(|(_, node)| node);
    nodes.find(|node| node.role() == role && node.label() == Some(name))
}

/// Frames enough for a menu to open and take what it covers out of reach.
fn settle(cx: &mut VisualTestContext, ws: &Entity<Workspace>, size: (f32, f32)) {
    for _ in 0..3 {
        draw(cx, ws, size);
    }
}

#[gpui::test]
fn a_menu_is_called_by_what_opened_it(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    listen(cx, &ws, PHONE);
    press(cx, "More");
    settle(cx, &ws, PHONE);
    assert!(
        node_named(cx, Role::Menu, "More").is_some(),
        "{:#?}",
        said(cx)
    );
    let view = node_named(cx, Role::MenuItem, "View").expect("the submenu's row");
    assert_eq!(view.role_description(), Some("submenu"));
    // the keys are told beside the name
    let row = node_named(cx, Role::MenuItem, "Find and replace").expect("a row with keys");
    assert!(row.description().is_some(), "{row:?}");
    listen(cx, &ws, DESK);
    press(cx, "View");
    settle(cx, &ws, DESK);
    assert!(
        node_named(cx, Role::Menu, "View").is_some(),
        "a submenu is called after its row: {:#?}",
        said(cx)
    );
}

#[gpui::test]
fn a_menu_opened_by_the_pointer_has_the_buttons_name(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    listen(cx, &ws, DESK);
    let more = node_named(cx, Role::Button, "More").expect("the header's button");
    let bounds = more.bounds().expect("a node has a place");
    let scale = cx.update(|window, _| f64::from(window.scale_factor()));
    let centre = point(
        px(((bounds.x0 + bounds.x1) / 2. / scale) as f32),
        px(((bounds.y0 + bounds.y1) / 2. / scale) as f32),
    );
    cx.simulate_click(centre, gpui::Modifiers::none());
    settle(cx, &ws, DESK);
    assert!(
        node_named(cx, Role::Menu, "More").is_some(),
        "{:#?}",
        said(cx)
    );
}

#[gpui::test]
fn the_keyboard_bars_keys_and_the_add_menus_rows_are_named(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    crate::delu_mobile::set_keyboard(320.);
    // in a list item, where the bar has Outdent and Indent too
    let (ws, cx) = open_with_text(cx, "# Parking\n\n- It rained.\n");
    draw(cx, &ws, PHONE);
    let block = block_with_text(&ws, cx, "It rained.");
    ws.update_in(cx, |w, window, cx| {
        let ed = w.editor.clone().expect("the note is open");
        let focus = ed.read(cx).focus.clone();
        window.focus(&focus, cx);
        ed.update(cx, |e, cx| {
            use delu_doc::editor::core::{Pos, Selection};
            e.core.sel = Selection::caret(Pos::new(block, 0));
            e.changed(window, cx);
        });
    });
    listen(cx, &ws, PHONE);
    let bar = said(cx);
    // a key scrolled out of the bar keeps its name, and is a button once it is in view
    let update = cx.update(|window, _| window.a11y_tree_for_test().expect("a tree was sent"));
    let labelled: Vec<&str> = update.nodes.iter().filter_map(|(_, n)| n.label()).collect();
    press_the(cx, Role::Button, "Add a block");
    settle(cx, &ws, PHONE);
    let menu = said(cx);
    crate::delu_mobile::set_keyboard(0.);
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
    assert_all_named(&bar);
    for key in ["Add a block", "Undo", "Check me", "Hide keyboard"] {
        assert!(find(&bar, key).pressable, "{key}");
    }
    for key in ["To-do", "Outdent", "Indent"] {
        assert!(labelled.contains(&key), "{key}: {labelled:?}");
    }
    assert!(
        menu.iter()
            .any(|node| { node.role == Role::MenuItem && node.name == "To-do" && node.pressable }),
        "{menu:#?}"
    );
}

#[gpui::test]
fn searchs_hide_key_is_named_and_takes_the_keyboard_down(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    crate::delu_mobile::set_keyboard(320.);
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, PHONE);
    ws.update_in(cx, |w, window, cx| w.open_search(window, cx));
    listen(cx, &ws, PHONE);
    let before = ws.read_with(cx, |w, _| w.mobile.keyboard_hides);
    // the note's own bar lies under search, so its key of that name is no button now
    press_the(cx, Role::Button, "Hide keyboard");
    let after = ws.read_with(cx, |w, _| w.mobile.keyboard_hides);
    crate::delu_mobile::set_keyboard(0.);
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
    assert_eq!(after, before + 1);
}

#[gpui::test]
fn a_rows_buttons_and_search_say_what_they_are(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    listen(cx, &ws, DESK);
    let tree = said(cx);
    assert!(find(&tree, "More for Parking").pressable, "{tree:#?}");
    assert!(!has(&tree, "New"), "{tree:#?}");

    listen(cx, &ws, PHONE);
    ws.update(cx, |w, cx| {
        w.mobile.drawer = true;
        cx.notify();
    });
    // the drawer has slid all the way in
    for _ in 0..3 {
        crate::clock::advance(std::time::Duration::from_millis(400));
        draw(cx, &ws, PHONE);
    }
    let tree = said(cx);
    assert!(find(&tree, "Search or do anything").pressable);

    ws.update(cx, |w, cx| {
        w.mobile.drawer = false;
        w.open_settings(Page::Reader, cx);
        cx.notify();
    });
    settle(cx, &ws, DESK);
    let tree = said(cx);
    assert!(find(&tree, "Back to note").pressable, "{tree:#?}");
}

// ---- one text: the caret, the selection, typing ----

/// The note as a platform adapter reads it: its role, its words, the selected ones and how many
/// UTF-16 units stand before them, which is how macOS counts.
fn caret(cx: &mut VisualTestContext) -> (Role, String, String, usize) {
    let update = cx.update(|window, _| window.a11y_tree_for_test().expect("a tree was sent"));
    let tree = accesskit_consumer::Tree::new(update, true);
    let note = tree.state().focus().expect("something has the keys");
    let selected = note.text_selection().expect("the note has a caret");
    (
        note.role(),
        note.document_range().text(),
        selected.text(),
        selected.start().to_global_utf16_index(),
    )
}

/// A reader's selection of characters `from..to` of the line that says `line`.
fn select(cx: &mut VisualTestContext, line: &str, from: usize, to: usize) {
    use gpui::accesskit::{ActionData, ActionRequest, TextPosition, TextSelection, TreeId};
    cx.update(|window, app| {
        let update = window.a11y_tree_for_test().expect("a tree was sent");
        let (note, _) = note_node(&update).expect("the note");
        let (run, _) = update
            .nodes
            .iter()
            .find(|(_, node)| node.role() == Role::TextRun && node.value() == Some(line))
            .unwrap_or_else(|| panic!("no line {line:?}"));
        let at = |character_index| TextPosition {
            node: *run,
            character_index,
        };
        window.a11y_request_for_test(
            ActionRequest {
                action: AccessibleAction::SetTextSelection,
                target_tree: TreeId::ROOT,
                target_node: *note,
                data: Some(ActionData::SetTextSelection(TextSelection {
                    anchor: at(from),
                    focus: at(to),
                })),
            },
            app,
        );
    });
    cx.run_until_parked();
}

/// Two paragraphs, and what stands before the first: the title and the heading say "Parking".
const TWO: &str = "# Parking\n\nCount the spaces.\n\nThen the cars.\n";
const BEFORE: &str = "Parking\nParking\n";

#[gpui::test]
fn the_note_is_one_text_with_the_caret_in_it(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, TWO);
    listen(cx, &ws, DESK);
    press(cx, "Count the spaces.");
    draw(cx, &ws, DESK);
    let (role, text, selected, at) = caret(cx);
    assert_eq!(role, Role::MultilineTextInput);
    assert_eq!(text, format!("{BEFORE}Count the spaces.\nThen the cars."));
    assert_eq!((selected.as_str(), at), ("", BEFORE.len()));

    // what is typed is told: the words, the node's own value and where the caret went
    cx.simulate_input("Do ");
    draw(cx, &ws, DESK);
    let (_, text, _, at) = caret(cx);
    assert!(text.contains("\nDo Count the spaces.\n"), "{text:?}");
    assert_eq!(at, BEFORE.len() + 3);
    let update = cx.update(|window, _| window.a11y_tree_for_test().expect("a tree was sent"));
    let (_, note) = note_node(&update).expect("the note");
    assert_eq!(note.value(), Some(text.as_str()));

    cx.simulate_keystrokes("shift-right shift-right shift-right shift-right shift-right");
    draw(cx, &ws, DESK);
    assert_eq!(caret(cx).2, "Count");
}

#[gpui::test]
fn each_emoji_accent_and_right_to_left_letter_is_one_step(cx: &mut TestAppContext) {
    use delu_doc::editor::core::{Pos, Selection, next_grapheme};
    const WORDS: &str = "ok 👩‍👩‍👧 e\u{301} שלום 停车";
    let (ws, cx) = open_with_text(cx, &format!("# Parking\n\n{WORDS}\n"));
    listen(cx, &ws, DESK);
    let block = block_with_text(&ws, cx, WORDS);
    let mut head = 0;
    let mut steps = 0;
    while head < WORDS.len() {
        head = next_grapheme(WORDS, head);
        steps += 1;
        ws.update_in(cx, |w, window, cx| {
            let ed = w.editor.clone().expect("the note is open");
            window.focus(&ed.read(cx).focus.clone(), cx);
            ed.update(cx, |e, cx| {
                e.core.sel = Selection {
                    anchor: Pos::new(block, 0),
                    head: Pos::new(block, head),
                };
                e.changed(window, cx);
            });
        });
        draw(cx, &ws, DESK);
        let (_, _, selected, at) = caret(cx);
        assert_eq!((selected.as_str(), at), (&WORDS[..head], BEFORE.len()));
    }
    assert_eq!(steps, 14);
}

#[gpui::test]
fn a_readers_selection_is_the_editors(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, TWO);
    listen(cx, &ws, DESK);
    let block = block_with_text(&ws, cx, "Count the spaces.");
    select(cx, "Count the spaces.\n", 6, 9);
    draw(cx, &ws, DESK);
    let (anchor, head, words) = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note is open").read(cx);
        let words = e.core.text_of(block).map(|t| t.text.clone());
        (e.core.sel.anchor, e.core.sel.head, words)
    });
    assert_eq!((anchor.block, anchor.offset), (block, 6));
    assert_eq!((head.block, head.offset), (block, 9));
    assert_eq!(
        words.as_deref(),
        Some("Count the spaces."),
        "nothing was written"
    );
    assert_eq!(caret(cx).2, "the");
}

#[gpui::test]
fn a_read_only_note_is_a_document_with_a_caret(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, TWO);
    listen(cx, &ws, DESK);
    ws.update(cx, |w, cx| {
        let ed = w.editor.clone().expect("the note is open");
        ed.update(cx, |e, cx| e.set_read_only(true, cx));
    });
    draw(cx, &ws, DESK);
    select(cx, "Count the spaces.\n", 0, 5);
    draw(cx, &ws, DESK);
    let (role, text, selected, _) = caret(cx);
    assert_eq!((role, selected.as_str()), (Role::Document, "Count"));
    cx.simulate_input("x");
    draw(cx, &ws, DESK);
    assert_eq!(caret(cx).1, text, "nothing is typed into it");
}

#[gpui::test]
fn text_being_composed_is_told(cx: &mut TestAppContext) {
    use gpui::EntityInputHandler;
    let (ws, cx) = open_with_text(cx, TWO);
    listen(cx, &ws, DESK);
    press(cx, "Then the cars.");
    draw(cx, &ws, DESK);
    ws.update_in(cx, |w, window, cx| {
        let ed = w.editor.clone().expect("the note is open");
        ed.update(cx, |e, cx| {
            e.replace_and_mark_text_in_range(None, "ting che ", None, window, cx);
        });
    });
    draw(cx, &ws, DESK);
    let (_, text, _, at) = caret(cx);
    assert!(text.ends_with("\nting che Then the cars."), "{text:?}");
    assert_eq!(at, BEFORE.len() + "Count the spaces.\nting che ".len());
}

#[gpui::test]
fn a_long_paragraph_is_told_in_the_pages_lines(cx: &mut TestAppContext) {
    let words = format!("{}end", "word ".repeat(150));
    let (ws, cx) = open_with_text(cx, &format!("# Parking\n\n{words}\n"));
    listen(cx, &ws, DESK);
    let update = cx.update(|window, _| window.a11y_tree_for_test().expect("a tree was sent"));
    let lines: Vec<_> = update
        .nodes
        .iter()
        .map(|(_, node)| node)
        .filter(|node| {
            node.role() == Role::TextRun && node.value().is_some_and(|v| v.starts_with("word"))
        })
        .collect();
    assert!(lines.len() > 1, "one run a line on the page");
    let said: String = lines.iter().filter_map(|node| node.value()).collect();
    assert_eq!(said, words);
    let mut above = f64::MIN;
    for line in lines {
        let characters = line.character_lengths().len();
        assert_eq!(
            line.character_positions().map(<[f32]>::len),
            Some(characters)
        );
        assert_eq!(line.character_widths().map(<[f32]>::len), Some(characters));
        assert!(!line.word_starts().is_empty());
        let top = line.bounds().expect("a drawn line has a place").y0;
        assert!(top > above);
        above = top;
    }
}

#[gpui::test]
fn links_in_a_list_follow_their_items(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(
        cx,
        "# Parking\n\n- [the plan](https://example.com/plan)\n- see [the map](https://example.com/map) first\n",
    );
    listen(cx, &ws, DESK);
    assert_eq!(
        note(cx)[2..],
        [
            r#"Link "the plan" (bullet, 1 of 2, link)"#,
            r#"ListItem "see the map first" (bullet, 2 of 2)"#,
            r#"Link "the map""#,
        ]
    );
    press(cx, "the plan");
    assert_eq!(cx.opened_url().as_deref(), Some("https://example.com/plan"));
}

#[gpui::test]
fn a_caption_field_is_read_only_while_it_has_the_keys(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, "# Parking\n\n```rust\nfn main() {}\n```\n");
    listen(cx, &ws, DESK);
    draw(cx, &ws, DESK);
    assert!(!has(&said(cx), "Enter code block name"), "{:#?}", said(cx));
}

#[gpui::test]
fn rows_with_keys_are_called_by_their_words(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    listen(cx, &ws, DESK);
    let tree = said(cx);
    for name in ["New note", "Graph", "Search or do anything\u{2026}"] {
        assert!(find(&tree, name).pressable, "{name}");
    }
}

// ---- the kept lines ----

/// The note and every node under it: the rest of the window may still be moving.
fn note_tree(cx: &mut VisualTestContext) -> Vec<(gpui::accesskit::NodeId, gpui::accesskit::Node)> {
    let update = sent(cx);
    let (note, _) = note_node(&update).expect("the note");
    let mut under = vec![*note];
    let mut tree = Vec::new();
    while let Some(id) = under.pop() {
        let (_, node) = update
            .nodes
            .iter()
            .find(|(other, _)| *other == id)
            .expect("a child is in the update");
        under.extend(node.children());
        tree.push((id, node.clone()));
    }
    tree
}

/// What is told now, and what would be told with every line cut anew: the same.
fn kept_lines_are_right(cx: &mut VisualTestContext, ws: &Entity<Workspace>, size: (f32, f32)) {
    draw(cx, ws, size);
    draw(cx, ws, size);
    let told = note_tree(cx);
    ws.update(cx, |w, cx| {
        let ed = w.editor.clone().expect("the note is open");
        ed.update(cx, |e, cx| {
            e.forget_lines();
            cx.notify();
        });
    });
    draw(cx, ws, size);
    assert_eq!(told, note_tree(cx));
}

#[gpui::test]
fn lines_are_cut_once_and_stay_right(cx: &mut TestAppContext) {
    use crate::editor::a11y::CUT;
    let long = "word ".repeat(80);
    let (ws, cx) = open_with_text(
        cx,
        &format!("# Parking\n\n{long}\n\nCount the spaces.\n\nThen the cars.\n"),
    );
    let kept = |cx: &mut VisualTestContext| {
        ws.read_with(cx, |w, cx| {
            let ed = w.editor.as_ref().expect("the note is open");
            ed.read(cx).kept_lines()
        })
    };
    draw(cx, &ws, DESK);
    assert_eq!(kept(cx), 0, "nothing is kept with no reader");
    listen(cx, &ws, DESK);
    draw(cx, &ws, DESK);
    let all = kept(cx);
    let cut = CUT.get();
    draw(cx, &ws, DESK);
    assert_eq!(CUT.get(), cut, "a still note is not cut again");

    press(cx, "Count the spaces.");
    cx.simulate_input("Do ");
    kept_lines_are_right(cx, &ws, DESK);
    let cut = CUT.get();
    cx.simulate_input("x");
    draw(cx, &ws, DESK);
    assert_eq!(CUT.get(), cut + 1, "only the block typed in");

    // a narrower window, then bigger text: each wraps the long paragraph anew
    let cut = CUT.get();
    draw(cx, &ws, PHONE);
    draw(cx, &ws, PHONE);
    assert!(CUT.get() > cut, "narrower");
    kept_lines_are_right(cx, &ws, PHONE);
    kept_lines_are_right(cx, &ws, DESK);
    let cut = CUT.get();
    cx.dispatch_action(crate::zoom::ZoomInText);
    draw(cx, &ws, DESK);
    draw(cx, &ws, DESK);
    assert!(CUT.get() > cut, "bigger text");
    kept_lines_are_right(cx, &ws, DESK);

    // the last paragraph goes, and its lines with it
    press(cx, "Then the cars.");
    cx.simulate_keystrokes("cmd-shift-right backspace backspace");
    kept_lines_are_right(cx, &ws, DESK);
    assert_eq!(kept(cx), all - 1);
}

/// An adapter's side of an update, for the cost of applying one.
struct Unheard;

impl accesskit_consumer::TreeChangeHandler for Unheard {
    fn node_added(&mut self, _: &accesskit_consumer::NodeRef<'_>) {}
    fn node_updated(
        &mut self,
        _: &accesskit_consumer::NodeRef<'_>,
        _: &accesskit_consumer::NodeRef<'_>,
    ) {
    }
    fn focus_moved(
        &mut self,
        _: Option<&accesskit_consumer::NodeRef<'_>>,
        _: Option<&accesskit_consumer::NodeRef<'_>>,
    ) {
    }
    fn node_removed(&mut self, _: &accesskit_consumer::NodeRef<'_>) {}
}

/// This process's resident memory, in KiB, as `ps` has it.
fn resident() -> u64 {
    let pid = std::process::id().to_string();
    let out = std::process::Command::new("ps")
        .args(["-o", "rss=", "-p", &pid])
        .output()
        .expect("ps runs");
    String::from_utf8_lossy(&out.stdout)
        .trim()
        .parse()
        .expect("a number")
}

/// The best of 31 runs of `timed`, each after `before`: what it costs when nothing else on the
/// machine is in the way.
fn best<S>(mut before: impl FnMut() -> S, mut timed: impl FnMut(S)) -> std::time::Duration {
    (0..31)
        .map(|_| {
            let state = before();
            let from = std::time::Instant::now();
            timed(state);
            from.elapsed()
        })
        .min()
        .expect("31 runs")
}

/// One whole frame of the window.
fn frame(cx: &mut VisualTestContext) {
    cx.update(|window, app| {
        window.refresh();
        window.draw(app).clear(app);
    });
}

fn sent(cx: &mut VisualTestContext) -> gpui::accesskit::TreeUpdate {
    cx.update(|window, _| window.a11y_tree_for_test().expect("a tree was sent"))
}

/// What the platform was handed since the last call.
fn handed(cx: &mut VisualTestContext) -> Vec<gpui::accesskit::TreeUpdate> {
    cx.update(|window, _| window.take_a11y_handed_for_test())
}

/// What an adapter does with the updates that follow `before`.
fn apply(
    before: &gpui::accesskit::TreeUpdate,
    after: &[gpui::accesskit::TreeUpdate],
) -> std::time::Duration {
    best(
        || {
            (
                accesskit_consumer::Tree::new(before.clone(), true),
                after.to_vec(),
            )
        },
        |(mut tree, after)| {
            for update in after {
                tree.update_and_process_changes(update, &mut Unheard);
            }
        },
    )
}

/// Feeds an adapter what was handed to it since the last call, and holds what it then has against
/// the whole tree of the last frame. Returns how many nodes the largest of those updates had.
fn heard_as_sent(
    cx: &mut VisualTestContext,
    adapter: &mut accesskit_consumer::Tree,
    nodes: &mut std::collections::HashMap<gpui::accesskit::NodeId, gpui::accesskit::Node>,
) -> usize {
    let mut largest = 0;
    for update in handed(cx) {
        largest = largest.max(update.nodes.len());
        nodes.extend(update.nodes.iter().cloned());
        adapter.update_and_process_changes(update, &mut Unheard);
    }
    let whole = sent(cx);
    // what no parent lists any more, an adapter drops
    let root = whole.tree.as_ref().expect("a root").root;
    let mut reached = std::collections::HashMap::new();
    let mut next = vec![root];
    while let Some(id) = next.pop() {
        let node = nodes.get(&id).expect("a listed child was handed over");
        next.extend(node.children().iter().copied());
        reached.insert(id, node.clone());
    }
    *nodes = reached;
    assert_eq!(*nodes, whole.nodes.into_iter().collect());
    largest
}

#[gpui::test]
fn only_what_changed_is_sent_and_the_reader_hears_the_same(cx: &mut TestAppContext) {
    let paragraphs: String = (0..40).map(|i| format!("Paragraph {i}.\n\n")).collect();
    let (ws, cx) = open_with_text(cx, &format!("# Parking\n\n{paragraphs}"));
    draw(cx, &ws, DESK);
    cx.update(|window, _| window.activate_a11y_for_test());
    draw(cx, &ws, DESK);
    let mut first = handed(cx).into_iter();
    let start = first.next().expect("the first tree");
    let mut nodes: std::collections::HashMap<_, _> = start.nodes.iter().cloned().collect();
    let all = nodes.len();
    let mut adapter = accesskit_consumer::Tree::new(start, true);
    for update in first {
        nodes.extend(update.nodes.iter().cloned());
        adapter.update_and_process_changes(update, &mut Unheard);
    }

    let block = block_with_text(&ws, cx, "Paragraph 2.");
    ws.update_in(cx, |w, window, cx| {
        let ed = w.editor.clone().expect("the note is open");
        window.focus(&ed.read(cx).focus.clone(), cx);
        ed.update(cx, |e, cx| {
            use delu_doc::editor::core::{Pos, Selection};
            e.core.sel = Selection::caret(Pos::new(block, 0));
            e.changed(window, cx);
        });
    });
    draw(cx, &ws, DESK);
    heard_as_sent(cx, &mut adapter, &mut nodes);

    // a letter, a caret move, a new line, a line gone and Undo: a few nodes each
    for keys in ["a", "right", "enter", "backspace", "cmd-z"] {
        cx.simulate_keystrokes(keys);
        draw(cx, &ws, DESK);
        let largest = heard_as_sent(cx, &mut adapter, &mut nodes);
        assert!(largest < all / 2, "{keys}: {largest} of {all} nodes");
    }

    // a reader that connects again holds nothing, and is handed all of it
    cx.update(|window, _| window.activate_a11y_for_test());
    draw(cx, &ws, DESK);
    let again = handed(cx);
    assert_eq!(again[0].nodes.len(), sent(cx).nodes.len());
}

/// What a reader costs on a note of `blocks` paragraphs: a frame with none and with one, what an
/// adapter then does with the first tree, after a typed letter and after a caret move, and the
/// memory.
fn what_a_reader_costs(cx: &mut TestAppContext, blocks: usize) {
    let paragraphs: String = (0..blocks)
        .map(|i| format!("Paragraph {i} says a little about the parking spaces.\n\n"))
        .collect();
    let (ws, cx) = open_with_text(cx, &format!("# Parking\n\n{paragraphs}"));
    draw(cx, &ws, DESK);
    let block = block_with_text(
        &ws,
        cx,
        "Paragraph 2 says a little about the parking spaces.",
    );
    ws.update_in(cx, |w, window, cx| {
        let ed = w.editor.clone().expect("the note is open");
        window.focus(&ed.read(cx).focus.clone(), cx);
        ed.update(cx, |e, cx| {
            use delu_doc::editor::core::{Pos, Selection};
            e.core.sel = Selection::caret(Pos::new(block, 0));
            e.changed(window, cx);
        });
    });
    draw(cx, &ws, DESK);
    let still = |cx: &mut VisualTestContext| best(|| (), |()| frame(cx));
    let off = still(cx);
    let without = resident();

    cx.update(|window, _| window.activate_a11y_for_test());
    let from = std::time::Instant::now();
    frame(cx);
    let first = from.elapsed();
    draw(cx, &ws, DESK);
    let on = still(cx);
    let start = sent(cx);
    // a test build keeps a copy of each update it sends, which no other build does
    let copy = best(|| (), |()| drop(start.clone()));
    let tree = accesskit_consumer::Tree::new(start.clone(), true);
    let with = resident();
    drop(tree);
    let build_first = best(
        || start.clone(),
        |update| drop(accesskit_consumer::Tree::new(update, true)),
    );

    handed(cx);
    cx.simulate_input("a");
    draw(cx, &ws, DESK);
    let typed = handed(cx);
    let after_typing = sent(cx);
    cx.simulate_keystrokes("right");
    draw(cx, &ws, DESK);
    let moved = handed(cx);
    let count = |updates: &[gpui::accesskit::TreeUpdate]| {
        updates.iter().map(|u| u.nodes.len()).sum::<usize>()
    };
    let text_bytes = |update: &gpui::accesskit::TreeUpdate| {
        let values = update.nodes.iter().filter_map(|(_, n)| n.value());
        values.map(str::len).sum::<usize>()
    };
    println!(
        "{blocks} blocks, {} nodes, {} bytes of words\n  \
         a frame: {off:?} with no reader, {on:?} with one; the first with one {first:?}\n  \
         an adapter: the first tree {build_first:?}, after a typed letter {:?}, after a caret \
         move {:?}; nodes handed over: {} and {}\n  resident memory with the tree sent and an adapter's copy: +{} KiB\n  \
         of each frame with a reader, the test build's own copy of the update: {copy:?}",
        start.nodes.len(),
        text_bytes(&start),
        apply(&start, &typed),
        apply(&after_typing, &moved),
        count(&typed),
        count(&moved),
        with.saturating_sub(without),
    );
}

/// Run on request, alone and optimised as a release is:
/// `cargo test -p delu-pad --config profile.test.opt-level=3
/// --config profile.test.package.delu-pad.opt-level=3 what_a_reader_costs -- --ignored
/// --nocapture --test-threads=1`.
#[gpui::test]
#[ignore = "a measurement: run it alone, on request"]
fn what_a_reader_costs_on_a_hundred_blocks(cx: &mut TestAppContext) {
    what_a_reader_costs(cx, 100);
}

#[gpui::test]
#[ignore = "a measurement: run it alone, on request"]
fn what_a_reader_costs_on_three_thousand_blocks(cx: &mut TestAppContext) {
    what_a_reader_costs(cx, 3000);
}
