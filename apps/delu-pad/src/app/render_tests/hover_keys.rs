//! A panel the pointer opened borrows no keys: resting on a callout's palette or on the link
//! card's 更多 leaves typing where it was, and a press or the keyboard may still take them.

use super::*;
use gpui::{Bounds, Modifiers, Pixels, point, px};

/// The whole document's text, to see what a typed letter reached.
fn note_text(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> String {
    ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .core
            .doc
            .plain_text()
    })
}

fn count(hay: &str, needle: &str) -> usize {
    hay.matches(needle).count()
}

/// The first callout's colours, to see whether a menu row changed them.
fn callout_kind(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> Option<(
    Option<delu_doc::model::ColorName>,
    Option<delu_doc::model::ColorName>,
    Option<delu_doc::model::ColorName>,
)> {
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        let mut id = None;
        e.core.doc.for_each_block(|b| {
            if id.is_none() && matches!(b.kind, delu_doc::model::BlockKind::Callout { .. }) {
                id = Some(b.id);
            }
        });
        match id.and_then(|b| e.core.kind_of(b)) {
            Some(delu_doc::model::BlockKind::Callout {
                bg,
                border,
                text_color,
                ..
            }) => Some((bg.clone(), border.clone(), text_color.clone())),
            _ => None,
        }
    })
}

fn palette_open(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> bool {
    ws.read_with(cx, |w, cx| {
        matches!(
            w.editor.as_ref().expect("the note").read(cx).menu,
            Some(crate::editor::view::Menu::CalloutColor { .. })
        )
    })
}

fn more_open(cx: &mut VisualTestContext) -> bool {
    cx.debug_bounds("link-card-more").is_some()
}

/// A letter goes to the note, whether the pointer rests on the panel or has left it.
fn letters_reach_the_note(ws: &Entity<Workspace>, cx: &mut VisualTestContext, panel: &str) {
    let before = note_text(ws, cx);
    cx.simulate_input("ʘ");
    asked(cx);
    assert_eq!(
        count(&note_text(ws, cx), "ʘ"),
        count(&before, "ʘ") + 1,
        "{panel}: the first letter did not reach the note"
    );
    cx.simulate_mouse_move(point(px(80.), px(760.)), None, Modifiers::none());
    asked(cx);
    cx.simulate_input("ʘ");
    asked(cx);
    assert_eq!(
        count(&note_text(ws, cx), "ʘ"),
        count(&before, "ʘ") + 2,
        "{panel}: a letter after the pointer left did not reach the note"
    );
}

/// A letter does not reach the note: `panel` has the keys.
fn letters_are_held(ws: &Entity<Workspace>, cx: &mut VisualTestContext, panel: &str) {
    let before = note_text(ws, cx);
    cx.simulate_input("ʘ");
    asked(cx);
    assert_eq!(
        note_text(ws, cx),
        before,
        "{panel}: the letter should have been its key, not the note's"
    );
}

/// The caret in the callout, the pointer over the callout, then over its palette button, which
/// opens it. The callout's bounds are returned.
fn callout_palette_hovered(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> Bounds<Pixels> {
    draw(cx, ws, (1200., 800.));
    let callout = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        let mut id = None;
        e.core.doc.for_each_block(|b| {
            if id.is_none() && matches!(b.kind, delu_doc::model::BlockKind::Callout { .. }) {
                id = Some(b.id);
            }
        });
        id.expect("a callout")
    });
    let b = ws
        .read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .block_bounds
                .borrow()
                .get(&callout)
                .copied()
        })
        .expect("the callout was laid out");
    let inside = point(b.left() + px(24.), b.top() + px(12.));
    cx.simulate_click(inside, Modifiers::none());
    asked(cx);
    cx.simulate_mouse_move(inside, None, Modifiers::none());
    asked(cx);
    // the bar floats 9 px above the callout, 40 px tall, the palette centred in it
    cx.simulate_mouse_move(
        point(b.center().x, b.top() - px(29.)),
        None,
        Modifiers::none(),
    );
    asked(cx);
    assert!(palette_open(ws, cx), "the palette opened on hover");
    b
}

/// The caret in the note, the pointer over the link, the card after its delay, then the pointer
/// over 更多, which opens it.
fn link_more_hovered(ws: &Entity<Workspace>, cx: &mut VisualTestContext) {
    draw(cx, ws, (1200., 800.));
    let block = block_with_text(ws, cx, "Read");
    let over = caret_point(ws, cx, block, 7);
    cx.simulate_mouse_move(
        point(over.x + px(1.), over.y + px(8.)),
        None,
        Modifiers::none(),
    );
    // the card comes after its delay
    for _ in 0..3 {
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(1));
        draw(cx, ws, (1200., 800.));
    }
    let more = cx
        .debug_bounds("lc-more")
        .expect("the link card drew")
        .center();
    cx.simulate_mouse_move(more, None, Modifiers::none());
    draw(cx, ws, (1200., 800.));
    draw(cx, ws, (1200., 800.));
    assert!(more_open(cx), "更多 opened on hover");
}

#[gpui::test]
fn a_hovered_callout_palette_borrows_no_keys(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, "# N\n\n> [!note]\n> aside words\n\nafter\n");
    callout_palette_hovered(&ws, cx);
    assert!(!menu_has_keys(cx), "a hovered panel borrows no keys");
    letters_reach_the_note(&ws, cx, "callout palette");
}

/// The same, a key pressed last: the focus ring flag is on, but the palette was opened by the
/// pointer passing over it and takes no keys.
#[gpui::test]
fn a_hovered_callout_palette_after_a_key_borrows_no_keys(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, "# N\n\n> [!note]\n> aside words\n\nafter\n");
    callout_palette_hovered(&ws, cx);
    // shut it, type in the note, and open it by hover again with a key last
    ws.update(cx, |w, cx| {
        w.editor.as_ref().expect("the note").update(cx, |e, cx| {
            e.menu = None;
            cx.notify();
        });
    });
    asked(cx);
    cx.simulate_input("A");
    asked(cx);
    assert!(
        cx.update(|_, _| crate::design::focus::visible()),
        "setup: the last input was a key"
    );
    let b = ws
        .read_with(cx, |w, cx| {
            let e = w.editor.as_ref().expect("the note").read(cx);
            let mut id = None;
            e.core.doc.for_each_block(|b| {
                if id.is_none() && matches!(b.kind, delu_doc::model::BlockKind::Callout { .. }) {
                    id = Some(b.id);
                }
            });
            let callout = id.expect("a callout");
            e.block_bounds.borrow().get(&callout).copied()
        })
        .expect("the callout was laid out");
    // the pointer over the callout again (typing may have dropped its hover), then the palette
    cx.simulate_mouse_move(
        point(b.left() + px(24.), b.top() + px(12.)),
        None,
        Modifiers::none(),
    );
    asked(cx);
    cx.simulate_mouse_move(
        point(b.center().x, b.top() - px(29.)),
        None,
        Modifiers::none(),
    );
    asked(cx);
    assert!(palette_open(&ws, cx), "the palette opened on hover");
    letters_reach_the_note(&ws, cx, "callout palette after a key");
}

#[gpui::test]
fn a_pressed_callout_palette_takes_keys_and_esc_gives_them_back(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, "# N\n\n> [!note]\n> aside words\n\nafter\n");
    callout_palette_hovered(&ws, cx);
    let at = cx
        .debug_bounds("callout-palette")
        .expect("the palette button")
        .center();
    cx.simulate_click(at, Modifiers::none());
    asked(cx);
    assert!(palette_open(&ws, cx), "a press keeps it open");
    assert!(menu_has_keys(cx), "a pressed panel takes the keys");
    letters_are_held(&ws, cx, "callout palette");
    // the panel's swatches are not menu rows: nothing is lit, so Return and Down run nothing
    let kind = callout_kind(&ws, cx);
    press(cx, "enter");
    assert!(palette_open(&ws, cx), "Return ran no row");
    cx.simulate_keystrokes("down");
    asked(cx);
    press(cx, "enter");
    assert_eq!(callout_kind(&ws, cx), kind, "Down lit no row to run");
    cx.simulate_keystrokes("escape");
    asked(cx);
    assert!(!palette_open(&ws, cx), "Esc shuts it");
    letters_reach_the_note(&ws, cx, "callout palette after Esc");
}

#[gpui::test]
fn a_hovered_link_more_borrows_no_keys(cx: &mut TestAppContext) {
    // The pointer rests while the page holds still: a page that moves under it ends the hover.
    let _held = Held::new().frozen(std::time::Duration::ZERO);
    let (ws, cx) = open_with_text(
        cx,
        "# Parking\n\nRead [site](https://example.com) about the town\n\nafter\n",
    );
    link_more_hovered(&ws, cx);
    assert!(!menu_has_keys(cx), "a hovered panel borrows no keys");
    letters_reach_the_note(&ws, cx, "link card 更多");
}

#[gpui::test]
fn a_hovered_link_more_after_a_key_borrows_no_keys(cx: &mut TestAppContext) {
    // The pointer rests while the page holds still: a page that moves under it ends the hover.
    let _held = Held::new().frozen(std::time::Duration::ZERO);
    let (ws, cx) = open_with_text(
        cx,
        "# Parking\n\nRead [site](https://example.com) about the town\n\nafter\n",
    );
    draw(cx, &ws, (1200., 800.));
    let block = block_with_text(&ws, cx, "Read");
    // at the start, so the words the helper looks for stay whole
    let at = caret_point(&ws, cx, block, 0);
    cx.simulate_click(at, Modifiers::none());
    asked(cx);
    cx.simulate_input("M");
    asked(cx);
    assert!(
        cx.update(|_, _| crate::design::focus::visible()),
        "setup: the last input was a key"
    );
    link_more_hovered(&ws, cx);
    letters_reach_the_note(&ws, cx, "link card 更多 after a key");
}

#[gpui::test]
fn a_pressed_link_more_takes_keys_and_esc_gives_them_back(cx: &mut TestAppContext) {
    // The pointer rests while the page holds still: a page that moves under it ends the hover.
    let _held = Held::new().frozen(std::time::Duration::ZERO);
    let (ws, cx) = open_with_text(
        cx,
        "# Parking\n\nRead [site](https://example.com) about the town\n\nafter\n",
    );
    link_more_hovered(&ws, cx);
    let at = cx
        .debug_bounds("lc-more")
        .expect("the 更多 button")
        .center();
    cx.simulate_click(at, Modifiers::none());
    asked(cx);
    assert!(more_open(cx), "a press keeps it open");
    assert!(menu_has_keys(cx), "a pressed panel takes the keys");
    letters_are_held(&ws, cx, "link card 更多");
    // no row is lit: Return runs nothing
    let clip = cx.read_from_clipboard().and_then(|i| i.text());
    press(cx, "enter");
    assert!(more_open(cx), "Return ran no row");
    assert_eq!(
        cx.read_from_clipboard().and_then(|i| i.text()),
        clip,
        "Return copied nothing"
    );
    // Down lights the only row (复制原始网页链接), and Return runs it
    cx.simulate_keystrokes("down");
    asked(cx);
    press(cx, "enter");
    assert!(!more_open(cx), "the lit row ran and shut the list");
    assert_eq!(
        cx.read_from_clipboard().and_then(|i| i.text()),
        Some("https://example.com".to_string()),
        "the first row copied the link"
    );
    letters_reach_the_note(&ws, cx, "link card 更多 after the pick");
}
