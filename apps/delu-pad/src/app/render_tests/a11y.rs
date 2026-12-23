//! What a screen reader is told: every control has a name and a role, the open note is read block
//! by block, what a layer covers is out of reach, and no key is in the tree.

use super::ai_page::press_add_key;
use super::{caret_point, draw, open_with_note, open_with_text, text_block};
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
#[derive(Debug)]
struct Said {
    role: Role,
    name: String,
    pressable: bool,
    toggled: Option<Toggled>,
    live: bool,
}

/// The frame's tree, without the nodes a screen reader skips (the unnamed containers). A
/// container that takes a press, holds nothing and is smaller than the window is kept: that is a
/// control nobody named (a scrim is the window's size).
fn said(cx: &mut VisualTestContext) -> Vec<Said> {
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
fn listen(cx: &mut VisualTestContext, ws: &Entity<Workspace>, size: (f32, f32)) {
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
fn press(cx: &mut VisualTestContext, name: &str) {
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
    assert!(!has(&tree, "More"), "{tree:#?}");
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
    let switch = find(&tree, "Keep my line in the middle");
    assert_eq!(switch.role, Role::Switch);
    assert!(switch.pressable);
    let on = |on: bool| Some(Toggled::from(on));
    assert_eq!(switch.toggled, on(crate::settings::typewriter()));
    let before = crate::settings::typewriter();
    press(cx, "Keep my line in the middle");
    draw(cx, &ws, size);
    assert_eq!(crate::settings::typewriter(), !before);
    assert_eq!(
        find(&said(cx), "Keep my line in the middle").toggled,
        on(!before)
    );
}

#[gpui::test]
fn a_typed_key_is_not_in_the_tree(cx: &mut TestAppContext) {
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
