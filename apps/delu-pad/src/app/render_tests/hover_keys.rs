//! A panel the pointer opened borrows no keys: resting on a callout's palette or on the link
//! card's 更多 leaves typing where it was, and a press or the keyboard may still take them.

use super::*;
use gpui::{Modifiers, point, px};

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
            .into()
    })
}

fn count(hay: &str, needle: &str) -> usize {
    hay.matches(needle).count()
}

fn menu_has_keys(cx: &mut VisualTestContext) -> bool {
    cx.update(|window, _| crate::design::menu::menu_has_focus(window))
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

#[gpui::test]
fn a_hovered_callout_palette_borrows_no_keys(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, "# N\n\n> [!note]\n> aside words\n\nafter\n");
    draw(cx, &ws, (1200., 800.));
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
    // the caret in the callout, the pointer over the callout, then over its palette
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
    ws.read_with(cx, |w, cx| {
        assert!(
            matches!(
                w.editor.as_ref().expect("the note").read(cx).menu,
                Some(crate::editor::view::Menu::CalloutColor { .. })
            ),
            "the palette opened on hover"
        );
    });
    assert!(!menu_has_keys(cx), "a hovered panel borrows no keys");
    letters_reach_the_note(&ws, cx, "callout palette");
}

#[gpui::test]
fn a_hovered_link_more_borrows_no_keys(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(
        cx,
        "# Parking\n\nRead [site](https://example.com) about the town\n\nafter\n",
    );
    draw(cx, &ws, (1200., 800.));
    let block = block_with_text(&ws, cx, "Read");
    let over = caret_point(&ws, cx, block, 7);
    cx.simulate_mouse_move(
        point(over.x + px(1.), over.y + px(8.)),
        None,
        Modifiers::none(),
    );
    // the card comes after its delay
    for _ in 0..3 {
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(1));
        draw(cx, &ws, (1200., 800.));
    }
    let more = cx
        .debug_bounds("lc-more")
        .expect("the link card drew")
        .center();
    cx.simulate_mouse_move(more, None, Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    draw(cx, &ws, (1200., 800.));
    assert!(
        cx.debug_bounds("link-card-more").is_some(),
        "更多 opened on hover"
    );
    assert!(!menu_has_keys(cx), "a hovered panel borrows no keys");
    letters_reach_the_note(&ws, cx, "link card 更多");
}
