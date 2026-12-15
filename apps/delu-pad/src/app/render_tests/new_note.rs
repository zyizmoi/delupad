//! The persistent New note button (design-notes §11.3): labelled in the sidebar by
//! the search field, compact in the top bar with no sidebar beside the page, one tap
//! on the phone library and on an open note -- every form running `new_doc`, the ⌘N
//! action, so each creates where ⌘N does with the caret in the title.

use super::{draw, editor_focused, open_in_subfolder, open_with_note};
use crate::app::View;
use gpui::TestAppContext;

/// Make an empty top-level folder through the app's own create path, cancel its
/// rename, and land on its page (as in empty_states.rs).
fn open_empty_folder(
    cx: &mut TestAppContext,
) -> (
    gpui::Entity<crate::app::Workspace>,
    &mut gpui::VisualTestContext,
) {
    let (ws, cx) = open_with_note(cx);
    ws.update_in(cx, |w, window, cx| {
        w.new_folder(None, window, cx);
        w.rename = None;
        let id = w.folder_current.clone().expect("the new folder is open");
        w.open_folder(&id, window, cx);
        cx.notify();
    });
    cx.run_until_parked();
    (ws, cx)
}

/// Every width, sidebar open and closed: exactly one labelled form with the sidebar
/// (`sb-new-note` on the desktop, `sb-new` in the tablet drawer), exactly the compact
/// form in the top bar without it. Touch forms are 48 dp targets.
#[gpui::test]
fn new_note_is_present_at_every_width_sidebar_open_and_closed(cx: &mut TestAppContext) {
    for (w, h) in [(1024., 800.), (1440., 900.)] {
        let (ws, cx) = open_with_note(cx);
        for open in [true, false] {
            ws.update(cx, |v, cx| {
                v.sidebar_open = open;
                v.sidebar_auto_hidden = false;
                cx.notify();
            });
            draw(cx, &ws, (w, h));
            draw(cx, &ws, (w, h));
            if open {
                let btn = cx
                    .debug_bounds("sb-new-note")
                    .expect("the labelled sidebar New note with the sidebar open");
                assert!(
                    f32::from(btn.size.height) >= 34. && f32::from(btn.size.width) > 120.,
                    "a labelled Lg button at {w}: {btn:?}"
                );
                assert!(
                    cx.debug_bounds("tb-new-note").is_none(),
                    "no second New note in the top bar beside the sidebar at {w}"
                );
            } else {
                assert!(
                    cx.debug_bounds("tb-new-note").is_some(),
                    "the compact top-bar New note with the sidebar closed at {w}"
                );
                assert!(
                    cx.debug_bounds("sb-new-note").is_none(),
                    "no sidebar button without a sidebar at {w}"
                );
            }
        }
    }
    // Tablet (768, touch): the drawer is the open sidebar, the top bar the closed one.
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (768., 1024.));
    draw(cx, &ws, (768., 1024.));
    assert!(
        cx.debug_bounds("tb-new-note").is_some(),
        "the compact top-bar New note on the tablet with the drawer shut"
    );
    ws.update(cx, |w, cx| {
        w.mobile.drawer = true;
        w.mobile.notify_layer(cx);
        cx.notify();
    });
    draw(cx, &ws, (768., 1024.));
    draw(cx, &ws, (768., 1024.));
    let btn = cx
        .debug_bounds("sb-new")
        .expect("the labelled drawer New note with the drawer open");
    assert!(
        f32::from(btn.size.height) >= 48. && f32::from(btn.size.width) > 48.,
        "a labelled 48 dp touch button in the tablet drawer, not an icon: {btn:?}"
    );
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// The phone: one tap from the library screen (the footer's labelled pill) and one
/// tap from an open note (the dock pen's 48 dp button). Each creates and opens a
/// note with the caret in its empty title.
#[gpui::test]
fn phone_library_and_open_note_each_have_one_tap_new_note(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (360., 844.));
    draw(cx, &ws, (360., 844.));
    let btn = cx
        .debug_bounds("phone-new-note")
        .expect("the open note's New note button");
    assert!(
        f32::from(btn.size.height) >= 48. && f32::from(btn.size.width) >= 48.,
        "a 48 dp target in the phone dock: {btn:?}"
    );
    let (before, old) = ws.update(cx, |w, _| (w.store.list().len(), w.current.clone()));
    cx.simulate_click(btn.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    draw(cx, &ws, (360., 844.));
    let (after, opened) = ws.update(cx, |w, _| (w.store.list().len(), w.current.clone()));
    assert_eq!(after, before + 1, "the dock pen created one note");
    assert_ne!(opened, old, "and opened it");
    assert!(editor_focused(&ws, cx), "the new note takes the keys");
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the new note is open").read(cx);
        assert_eq!(
            e.core.sel.head.block,
            delu_doc::editor::core::TITLE,
            "the caret starts in the title"
        );
        assert_eq!(e.core.doc.title.text, "", "the title starts empty");
    });
    // The library screen: the footer's pill, one tap, the same result.
    ws.update(cx, |w, cx| w.show_view(View::Default, cx));
    draw(cx, &ws, (360., 844.));
    draw(cx, &ws, (360., 844.));
    let pill = cx
        .debug_bounds("lib-new")
        .expect("the library New note pill");
    assert!(
        f32::from(pill.size.height) >= 48. && f32::from(pill.size.width) > 48.,
        "the labelled 48 dp pill: {pill:?}"
    );
    cx.simulate_click(pill.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    draw(cx, &ws, (360., 844.));
    assert_eq!(
        ws.update(cx, |w, _| w.store.list().len()),
        after + 1,
        "the library pill created one note"
    );
    assert!(editor_focused(&ws, cx), "and it opens focused");
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// From a note inside a folder the button's label names that folder ("New note ·
/// in Essays" -- its one line, so no sidebar row ever moves), and it creates
/// there -- beside the open note, in its folder -- exactly as ⌘N itself then does.
#[gpui::test]
fn sidebar_new_note_creates_where_cmd_n_does_in_the_open_folder(cx: &mut TestAppContext) {
    let (ws, cx, _dir) = open_in_subfolder(cx);
    ws.update(cx, |w, cx| {
        w.sidebar_open = true;
        w.sidebar_auto_hidden = false;
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        ws.read_with(cx, |w, _| w.new_note_folder()),
        Some("Essays".to_string()),
        "the target folder the label names is the open note's folder"
    );
    let (essays, before) = ws.update(cx, |w, _| {
        (
            w.entries
                .iter()
                .find(|e| e.meta.folder.is_some() && e.title == "Essays")
                .expect("the Essays folder")
                .id
                .clone(),
            w.store.list().len(),
        )
    });
    let parent_of_open = |ws: &gpui::Entity<crate::app::Workspace>,
                          cx: &mut gpui::VisualTestContext| {
        ws.update(cx, |w, _| {
            let id = w.current.clone().expect("a note is open");
            w.entries
                .iter()
                .find(|e| e.id == id)
                .and_then(|e| e.meta.parent.clone())
        })
    };
    let btn = cx
        .debug_bounds("sb-new-note")
        .expect("the sidebar New note");
    cx.simulate_click(btn.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        ws.update(cx, |w, _| w.store.list().len()),
        before + 1,
        "the button created one note"
    );
    assert_eq!(
        parent_of_open(&ws, cx).as_deref(),
        Some(essays.as_str()),
        "in the open note's folder, where ⌘N creates"
    );
    assert!(editor_focused(&ws, cx), "the new note is focused");
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the new note is open").read(cx);
        assert_eq!(
            e.core.sel.head.block,
            delu_doc::editor::core::TITLE,
            "the caret starts in the title"
        );
    });
    // ⌘N itself lands in the same folder: one path, two doors.
    cx.simulate_keystrokes("cmd-n");
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        ws.update(cx, |w, _| w.store.list().len()),
        before + 2,
        "⌘N created one more"
    );
    assert_eq!(
        parent_of_open(&ws, cx).as_deref(),
        Some(essays.as_str()),
        "⌘N and the button create in the same folder"
    );
}

/// An empty folder keeps one New note on screen: the centred block's primary. The
/// persistent sidebar and top-bar buttons stand down there.
#[gpui::test]
fn an_empty_folder_shows_one_new_note(cx: &mut TestAppContext) {
    let (ws, cx) = open_empty_folder(cx);
    for open in [true, false] {
        ws.update(cx, |w, cx| {
            w.sidebar_open = open;
            w.sidebar_auto_hidden = false;
            cx.notify();
        });
        draw(cx, &ws, (1280., 800.));
        draw(cx, &ws, (1280., 800.));
        assert!(
            cx.debug_bounds("folder-new-note").is_some(),
            "the empty block's primary (sidebar open: {open})"
        );
        assert!(
            cx.debug_bounds("sb-new-note").is_none(),
            "no sidebar New note competing with it (sidebar open: {open})"
        );
        assert!(
            cx.debug_bounds("tb-new-note").is_none(),
            "no top-bar New note competing with it (sidebar open: {open})"
        );
    }
}

/// Keyboard reachable: Tab-walking from the window's root handle (the editor's Tab
/// indents, so the keys start there) must reach the button, and Enter on it must
/// create the note -- the shared `focus::control` path every Button takes, whose
/// ring shows under keyboard modality. Stops before it (the sidebar toggle) answer
/// Enter without creating; the walk puts each one back and moves on.
#[gpui::test]
fn tab_reaches_sidebar_new_note_and_enter_creates(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    ws.update(cx, |w, cx| {
        w.sidebar_open = true;
        w.sidebar_auto_hidden = false;
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    draw(cx, &ws, (1440., 900.));
    let (note, before) = ws.update(cx, |w, _| {
        (
            w.current.clone().expect("a note is open"),
            w.store.list().len(),
        )
    });
    ws.update_in(cx, |w, window, cx| {
        let root = w.focus.clone();
        window.focus(&root, cx);
    });
    let mut created = false;
    for _ in 0..60 {
        cx.simulate_keystrokes("tab");
        cx.run_until_parked();
        cx.simulate_keystrokes("enter");
        // GPUI clicks a focused control on the key release, which the test
        // platform's keystroke dispatch does not send (as in getting_started.rs).
        let keystroke = gpui::Keystroke::parse("enter").expect("enter parses");
        cx.update(|window, cx| {
            use gpui::InputEvent as _;
            window.dispatch_event(gpui::KeyUpEvent { keystroke }.to_platform_input(), cx);
        });
        cx.run_until_parked();
        if ws.update(cx, |w, _| w.store.list().len()) > before {
            created = true;
            break;
        }
        // Not the button: put back whatever Enter answered (a shut sidebar, an
        // opened palette or page) and walk on from the next stop.
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        ws.update_in(cx, |w, window, cx| {
            w.sidebar_open = true;
            w.sidebar_auto_hidden = false;
            w.shell.lib_open = false;
            if w.view != View::Doc {
                w.open(&note, window, cx);
            }
            cx.notify();
        });
        cx.run_until_parked();
        draw(cx, &ws, (1440., 900.));
    }
    assert!(created, "Tab + Enter reached New note and created a note");
    assert!(editor_focused(&ws, cx), "the created note takes the keys");
}
