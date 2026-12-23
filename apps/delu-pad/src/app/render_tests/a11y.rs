//! What a screen reader is told: every control has a name and a role, the open note is read block
//! by block, what a layer covers is out of reach, and no key is in the tree.

use super::ai_page::press_add_key;
use super::{
    block_with_text, caret_point, draw, open_files, open_with_note, open_with_text, text_block,
};
use crate::app::{View, Workspace};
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

/// What stands under the note, in reading order: one line a node, indented as it nests.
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
    let root = update
        .nodes
        .iter()
        .find(|(_, node)| node.role() == Role::Document);
    let mut out = vec![];
    if let Some((_, root)) = root {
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
    toggled: Option<Toggled>,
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
            Role::Window => false,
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
            .find(|(_, node)| node.label().or_else(|| node.value()) == Some(name))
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
            r#"Label "fn main() {}" (code, Rust)"#,
        ]
    );
    let tree = said(cx);
    assert_all_named(&tree);
    // the rows draw no button of their own for a number or a box
    assert!(!has(&tree, "1."), "{tree:#?}");
    let page = find(&tree, "Note");
    assert_eq!(page.role, Role::Group, "not an edit box");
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
        r#"Group "toggle, folded""#,
        r#"  Label "Sources""#,
    ];
    assert_eq!(note(cx), folded);
    // the chevron draws no second button for it
    assert!(!has(&said(cx), "Toggle"));

    press(cx, "toggle, folded");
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
            .find(|(_, node)| {
                node.role() == role && node.label().or_else(|| node.value()) == Some(name)
            })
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
            .find(|(_, node)| node.label().or_else(|| node.value()) == Some(name))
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
            r#"Table "table, 3 rows, 2 columns""#,
            r#"  Row """#,
            r#"    Cell "Item""#,
            r#"    Cell "Price""#,
            r#"  Row """#,
            r#"    Cell "Item: Pen""#,
            r#"    Cell "Price: 12""#,
            r#"  Row """#,
            r#"    Cell "Item: Ink""#,
            r#"    Cell "Price: empty""#,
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
            r#"  Link "the plan""#,
            r#"Label "The area is formula \\pi r^2 today.""#,
            r#"Label "Open the map""#,
            r#"  Button "Open the map""#,
            r#"Image "picture, the old map""#,
            r#"Image "picture, no description""#,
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
    // the button says its words twice: its line and itself
    press_the(cx, Role::Button, "Open the map");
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
    for key in ["Add a block", "To-do", "Check me", "Hide keyboard"] {
        assert!(find(&bar, key).pressable, "{key}");
    }
    for key in ["Outdent", "Indent"] {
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
