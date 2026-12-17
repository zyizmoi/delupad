//! ↩ and space on a menu row that has a submenu open it, as → does, with its first row lit.

use super::*;
use crate::app::RowMenu;
use crate::editor::table::{CellSel, CellSelKind};
use crate::editor::view::{CtxSub, Menu};
use delu_doc::model::{Align, BlockKind};
use gpui::{Anchor, Modifiers, MouseButton, point, px};

fn down(cx: &mut VisualTestContext, n: usize) {
    for _ in 0..n {
        cx.simulate_keystrokes("down");
        asked(cx);
    }
}

/// A whole press: `simulate_keystrokes` sends only the key down, and a row is clicked on the
/// release (GPUI's keyboard click).
fn press(cx: &mut VisualTestContext, key: &'static str) {
    let stroke = gpui::Keystroke::parse(key).expect("a keystroke");
    cx.update(|window, cx| {
        for event in [
            gpui::PlatformInput::KeyDown(gpui::KeyDownEvent {
                keystroke: stroke.clone(),
                is_held: false,
                prefer_character_input: false,
            }),
            gpui::PlatformInput::KeyUp(gpui::KeyUpEvent { keystroke: stroke }),
        ] {
            window.dispatch_event(event, cx);
        }
    });
    asked(cx);
}

#[gpui::test]
fn return_opens_a_text_menu_row_as_right_does(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(
        cx,
        "# N\n\nfirst paragraph\n\n## A second heading to turn\n",
    );
    draw(cx, &ws, (1200., 800.));
    let block = block_with_text(&ws, cx, "A second");
    let at = caret_point(&ws, cx, block, 3);
    cx.simulate_mouse_down(at, MouseButton::Right, Modifiers::none());
    cx.simulate_mouse_up(at, MouseButton::Right, Modifiers::none());
    asked(cx);
    let sub = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| {
        ws.read_with(cx, |w, cx| {
            match &w.editor.as_ref().expect("the note").read(cx).menu {
                Some(Menu::Ctx { sub, .. }) => *sub,
                _ => None,
            }
        })
    };
    // walk to 转换为 with → (the rows before it are not counted here), shutting each submenu
    let mut found = false;
    for _ in 0..20 {
        down(cx, 1);
        cx.simulate_keystrokes("right");
        asked(cx);
        if sub(&ws, cx) == Some(CtxSub::Turn) {
            found = true;
            break;
        }
        if sub(&ws, cx).is_some() {
            cx.simulate_keystrokes("left");
            asked(cx);
        }
    }
    assert!(found, "→ opened 转换为");
    cx.simulate_keystrokes("left");
    asked(cx);
    assert_eq!(sub(&ws, cx), None, "← shut it");
    cx.simulate_keystrokes("enter");
    asked(cx);
    assert_eq!(
        sub(&ws, cx),
        Some(CtxSub::Turn),
        "↩ opened the submenu as → does"
    );
    // its first row (Text) is lit: ↓ goes to Heading 1, and ↩ turns the heading into it
    cx.simulate_keystrokes("down");
    asked(cx);
    press(cx, "enter");
    let kind = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .core
            .kind_of(block)
            .cloned()
    });
    assert!(
        matches!(kind, Some(BlockKind::Heading { level: 1, .. })),
        "the first row was lit: {kind:?}"
    );
}

/// A table's own toolbar keeps its list: it used to be cleared by the text toolbar's draw, so
/// Turn into, Align and the colour lists never opened.
#[gpui::test]
fn a_table_toolbar_list_opens_and_picks(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(
        cx,
        "# N\n\n| a | b |\n| - | - |\n| cell one | two |\n\nafter\n",
    );
    draw(cx, &ws, (1200., 800.));
    let table = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        let mut id = None;
        e.core.doc.for_each_block(|b| {
            if id.is_none() && matches!(b.kind, delu_doc::model::BlockKind::Table(_)) {
                id = Some(b.id);
            }
        });
        id.expect("a table")
    });
    let cell = block_with_text(&ws, cx, "cell one");
    // the keyboard was used last, so the list opens on its first row
    cx.simulate_keystrokes("f13");
    asked(cx);
    ws.update(cx, |w, cx| {
        let ed = w.editor.clone().expect("the note");
        ed.update(cx, |e, cx| {
            e.core.select_cells(CellSel {
                table,
                anchor: (1, 0),
                head: (1, 0),
                kind: CellSelKind::Range,
            });
            e.menu = Some(Menu::Align);
            cx.notify();
        });
    });
    draw(cx, &ws, (1200., 800.));
    assert_eq!(
        ws.read_with(cx, |w, cx| {
            w.editor.as_ref().expect("the note").read(cx).menu.clone()
        }),
        Some(Menu::Align),
        "the table's list stayed open"
    );
    // the first row (left) is lit: ↓ is centre, and ↩ picks it
    cx.simulate_keystrokes("down");
    asked(cx);
    press(cx, "enter");
    let align = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .core
            .block(cell)
            .map(|b| b.align)
    });
    assert_eq!(align, Some(Align::Center), "the lit row was picked");
}

#[gpui::test]
fn return_opens_a_sidebar_row_menu_submenu(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, "# N\n\nbody\n");
    draw(cx, &ws, (1200., 800.));
    let note = ws.read_with(cx, |w, _| w.current.clone().expect("a note"));
    ws.update(cx, |w, _| {
        w.row_menu = Some(RowMenu {
            id: note,
            pos: point(px(300.), px(300.)),
            corner: Anchor::TopLeft,
            sub: false,
            batch: false,
            from: None,
        });
    });
    asked(cx);
    // find the row that opens a submenu (下载) with →, then shut it with ←
    let mut found = false;
    for _ in 0..40 {
        down(cx, 1);
        cx.simulate_keystrokes("right");
        asked(cx);
        if ws.read_with(cx, |w, _| w.row_menu.as_ref().is_some_and(|m| m.sub)) {
            found = true;
            break;
        }
    }
    assert!(found, "a row opens a submenu");
    cx.simulate_keystrokes("left");
    asked(cx);
    assert!(
        !ws.read_with(cx, |w, _| w.row_menu.as_ref().is_some_and(|m| m.sub)),
        "← shut it"
    );
    cx.simulate_keystrokes("enter");
    asked(cx);
    assert!(
        ws.read_with(cx, |w, _| w.row_menu.as_ref().is_some_and(|m| m.sub)),
        "↩ opens it as → does"
    );
}

/// A Markdown table cell keeps only inline text: the toolbar offers no Turn into (the file would
/// not keep a heading, list, quote or code block), while a native note's table keeps it.
#[gpui::test]
fn a_markdown_table_toolbar_offers_no_turn_into(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(
        cx,
        "# N\n\n| a | b |\n| - | - |\n| cell one | two |\n\nafter\n",
    );
    draw(cx, &ws, (1200., 800.));
    let table = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        let mut id = None;
        e.core.doc.for_each_block(|b| {
            if id.is_none() && matches!(b.kind, delu_doc::model::BlockKind::Table(_)) {
                id = Some(b.id);
            }
        });
        id.expect("a table")
    });
    ws.update(cx, |w, cx| {
        let ed = w.editor.clone().expect("the note");
        ed.update(cx, |e, cx| {
            e.core.select_cells(CellSel {
                table,
                anchor: (1, 0),
                head: (1, 0),
                kind: CellSelKind::Range,
            });
            cx.notify();
        });
    });
    draw(cx, &ws, (1200., 800.));
    assert!(cx.debug_bounds("ttb-align").is_some(), "the toolbar is up");
    assert!(
        cx.debug_bounds("ttb-turn").is_none(),
        "a Markdown cell cannot hold a heading, list, quote or code block"
    );
    // the same table drawn as a native note keeps the list
    ws.update(cx, |w, cx| {
        let ed = w.editor.clone().expect("the note");
        ed.update(cx, |e, cx| {
            e.markdown = false;
            cx.notify();
        });
    });
    draw(cx, &ws, (1200., 800.));
    assert!(
        cx.debug_bounds("ttb-turn").is_some(),
        "a native note's table keeps Turn into"
    );
}

/// A submenu the pointer merely passed over takes no keys, whatever was pressed before: ← is the
/// parent menu's (it ignores it), so the submenu stays.
#[gpui::test]
fn a_hovered_submenu_after_a_key_borrows_no_keys(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, "# N\n\nbody\n");
    draw(cx, &ws, (1200., 800.));
    ws.update(cx, |w, cx| {
        w.doc_menu = true;
        cx.notify();
    });
    asked(cx);
    // a key first: the focus ring flag is on
    cx.simulate_keystrokes("down");
    asked(cx);
    let view = cx.debug_bounds("dm-view").expect("the View row").center();
    cx.simulate_mouse_move(view, None, Modifiers::none());
    asked(cx);
    assert_eq!(
        ws.read_with(cx, |w, _| w.doc_sub),
        Some(crate::docmenu::DocSub::View),
        "the pointer opened the submenu"
    );
    cx.simulate_keystrokes("left");
    asked(cx);
    assert_eq!(
        ws.read_with(cx, |w, _| w.doc_sub),
        Some(crate::docmenu::DocSub::View),
        "the hovered submenu took no keys: ← was the parent menu's"
    );
}
