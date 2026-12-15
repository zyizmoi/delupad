//! The persistent New note button (design-notes §11.3): the first quick row in
//! the sidebar (or the tablet drawer), pen-plus-words in the top bar with no
//! sidebar beside the page, one tap on the phone library and on an open note --
//! every form running `new_doc`, the ⌘N action, so each creates where ⌘N does
//! with the caret in the title.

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

/// The top bar from 600 to 1600 wide with the longest status the bar can carry
/// ("idle · paused: no provider ready"): with the sidebar closed the search
/// trigger (field or its icon), the New note pen and Check me are always there
/// (owner, 2026-12-15 -- they never disappear); with the sidebar beside the
/// page its search field and New note row are. No two right-hand controls
/// overlap at any width, and everything stays inside the window. The status
/// words fold first, then the New note label, then the search field to its
/// icon (the plan's own pins are in delu_shell.rs's unit tests).
#[gpui::test]
fn top_bar_keeps_search_new_note_and_check_me_from_600_to_1600(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    ws.update(cx, |w, _| w.reader.held = "no provider ready");
    let check = |cx: &mut gpui::VisualTestContext, w: f32, open: bool| {
        let mut right: Vec<(String, f32, f32)> = Vec::new();
        for s in [
            "reader-status",
            "reader-check",
            "tb-new-note",
            "palette-trigger",
            "palette-trigger-icon",
            "doc-more",
        ] {
            if let Some(b) = cx.debug_bounds(s) {
                let x = f32::from(b.origin.x);
                right.push((s.to_string(), x, x + f32::from(b.size.width)));
            }
        }
        assert!(
            cx.debug_bounds("reader-check").is_some(),
            "Check me at {w} (sidebar open: {open})"
        );
        for (name, x0, x1) in &right {
            assert!(
                *x0 >= 0. && *x1 <= w,
                "{name} inside the window at {w} (sidebar open: {open}): {x0}..{x1}"
            );
        }
        for i in 0..right.len() {
            for j in i + 1..right.len() {
                let (a, b) = (&right[i], &right[j]);
                assert!(
                    a.2 <= b.1 || b.2 <= a.1,
                    "{} and {} overlap at {w} (sidebar open: {open}): {:?} vs {:?}",
                    a.0,
                    b.0,
                    a,
                    b
                );
            }
        }
    };
    for w in (600..=1600).step_by(50) {
        let w = w as f32;
        // Sidebar closed: the pen, a way into search and Check me never leave.
        ws.update(cx, |v, cx| {
            v.sidebar_open = false;
            v.sidebar_auto_hidden = false;
            cx.notify();
        });
        draw(cx, &ws, (w, 800.));
        draw(cx, &ws, (w, 800.));
        assert!(
            cx.debug_bounds("tb-new-note").is_some(),
            "the New note pen with the sidebar closed at {w}"
        );
        assert!(
            cx.debug_bounds("palette-trigger").is_some()
                || cx.debug_bounds("palette-trigger-icon").is_some(),
            "a way into search with the sidebar closed at {w}"
        );
        check(cx, w, false);
        // Sidebar beside the page (the expanded widths): its field and row.
        if w >= 1000. {
            ws.update(cx, |v, cx| {
                v.sidebar_open = true;
                v.sidebar_auto_hidden = false;
                cx.notify();
            });
            draw(cx, &ws, (w, 800.));
            draw(cx, &ws, (w, 800.));
            assert!(
                cx.debug_bounds("sb-new-note").is_some(),
                "the sidebar New note row at {w}"
            );
            assert!(
                cx.debug_bounds("dl-search").is_some() || cx.debug_bounds("sb-search").is_some(),
                "the sidebar search field at {w}"
            );
            assert!(
                cx.debug_bounds("tb-new-note").is_none(),
                "no top-bar pen beside the sidebar at {w}"
            );
            check(cx, w, true);
        }
    }
}

/// Every width, sidebar open and closed: exactly one labelled form with the sidebar
/// (`sb-new-note` on the desktop, the touch row in the tablet drawer), exactly the
/// compact form in the top bar without it (pen and words while the bar has room).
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
                    f32::from(btn.size.height) == 28. && f32::from(btn.size.width) > 120.,
                    "the 28 px quick row beside Today at {w}: {btn:?}"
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
                if w >= 1440. {
                    assert!(
                        cx.debug_bounds("tb-new-note-label").is_some(),
                        "its words show while the wide bar has room at {w}"
                    );
                }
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
        .debug_bounds("tr-new-note-new-note")
        .expect("the labelled drawer New note row with the drawer open");
    assert!(
        f32::from(btn.size.height) >= 44. && f32::from(btn.size.width) > 48.,
        "the New note row at the tablet drawer's touch height, not an icon: {btn:?}"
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
    // The library screen: the footer's pill, one tap, the same result. (The
    // guard's window is aged first: two deliberate taps in one test would
    // otherwise read as one double tap -- that case has its own test below.)
    ws.update(cx, |w, _| {
        w.last_new_note_press = Some(std::time::Instant::now() - std::time::Duration::from_secs(1));
    });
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

/// From a note inside a folder the button's tooltip names that folder ("New note
/// in Essays"; the label itself stays plain "New note"), and it creates there --
/// beside the open note, in its folder -- exactly as ⌘N itself then does.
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
        "the target folder its tooltip names is the open note's folder"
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

/// An empty folder: the sidebar button stays -- a button the owner relies on
/// must not move or vanish -- while the top-bar pen stands down and the centred
/// block's primary owns the page's action.
#[gpui::test]
fn sidebar_new_note_stays_on_an_empty_folder(cx: &mut TestAppContext) {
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
        if open {
            assert!(
                cx.debug_bounds("sb-new-note").is_some(),
                "the sidebar New note stays on an empty folder (sidebar open: {open})"
            );
        }
        assert!(
            cx.debug_bounds("tb-new-note").is_none(),
            "no top-bar New note on an empty folder (sidebar open: {open})"
        );
    }
}

/// Keyboard reachable: Tab-walking from the window's root handle (the editor's Tab
/// indents, so the keys start there) must reach the row -- identified by its
/// `NewNoteRow` key context in the focused element's context stack, as
/// getting_started.rs identifies its primary -- and Enter on it must create
/// the note, the shared `focus::control` path every Button takes. The walk
/// only observes focus, so stops before it (the search field among them) are
/// passed over without being answered (answering the search field would open
/// the palette and trap the walk inside it).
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
    let before = ws.update(cx, |w, _| w.store.list().len());
    ws.update_in(cx, |w, window, cx| {
        let root = w.focus.clone();
        window.focus(&root, cx);
    });
    let on_row = |cx: &mut gpui::VisualTestContext| {
        ws.update_in(cx, |_, window, _| {
            window
                .context_stack()
                .iter()
                .any(|c| c.contains("NewNoteRow"))
        })
    };
    let mut reached = on_row(cx);
    for _ in 0..60 {
        if reached {
            break;
        }
        cx.simulate_keystrokes("tab");
        cx.run_until_parked();
        reached = on_row(cx);
    }
    assert!(reached, "Tab reached the sidebar New note row");
    cx.simulate_keystrokes("enter");
    // GPUI clicks a focused control on the key release, which the test
    // platform's keystroke dispatch does not send (as in getting_started.rs).
    let keystroke = gpui::Keystroke::parse("enter").expect("enter parses");
    cx.update(|window, cx| {
        use gpui::InputEvent as _;
        window.dispatch_event(gpui::KeyUpEvent { keystroke }.to_platform_input(), cx);
    });
    cx.run_until_parked();
    assert!(
        ws.update(cx, |w, _| w.store.list().len()) > before,
        "Enter on the row created a note"
    );
    assert!(editor_focused(&ws, cx), "the created note takes the keys");
}
