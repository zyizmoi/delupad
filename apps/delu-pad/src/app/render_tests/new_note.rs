//! The persistent New note button (design-notes §11.3): the first quick row in
//! the sidebar (or the tablet drawer), pen-plus-words in the top bar with no
//! sidebar beside the page, one tap on the phone library and on an open note --
//! every form running `new_doc`, the ⌘N action, so each creates where ⌘N does
//! with the caret in the title.

use super::{
    Harness, Held, Setup, draw, editor_focused, open_files_with, open_in_subfolder,
    open_in_subfolder_root, open_with_note, sweep_widths,
};
use crate::app::View;
use gpui::{TestAppContext, px};

/// The first letter in the empty page of a new note, which makes its file.
fn first_letter(cx: &mut gpui::VisualTestContext) {
    cx.simulate_input("a");
    cx.run_until_parked();
}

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
        w.open_folder(&w.store.key(&id), window, cx);
        cx.notify();
    });
    cx.run_until_parked();
    (ws, cx)
}

/// The top bar from 600 to 1600 wide with no AI: with the sidebar closed the search
/// trigger (field or its icon), the New note pen and Check me are always there
/// (owner, 2026-12-15 -- they never disappear); with the sidebar beside the
/// page its search field and New note row are. No two right-hand controls
/// overlap at any width, and everything stays inside the window. The status
/// words fold first, then the New note label, then the search field to its
/// icon (the plan's own pins are in delu_shell.rs's unit tests).
#[gpui::test]
fn top_bar_keeps_search_new_note_and_check_me_from_600_to_1600(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    ws.update(cx, |w, _| {
        w.reader.held = crate::delu_reader::state::Hold::NoProvider
    });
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
        // The old fixture the owner's decision was made on: the long hashed
        // library root. The bar's rule keeps the words at 1440 with it.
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
    let h = Harness::open(
        cx,
        Setup {
            touch: true,
            size: (768., 1024.),
            ..Setup::default()
        },
    );
    let (ws, cx) = (h.ws.clone(), &mut *h.cx);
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
}

/// The phone: one tap from the library screen (the footer's labelled pill) and one
/// tap from an open note (the dock pen's 48 dp button). Each creates and opens a
/// note with the caret in its empty title.
#[gpui::test]
fn phone_library_and_open_note_each_have_one_tap_new_note(cx: &mut TestAppContext) {
    let h = Harness::open(
        cx,
        Setup {
            touch: true,
            size: (360., 844.),
            ..Setup::default()
        },
    );
    let (ws, cx) = (h.ws.clone(), &mut *h.cx);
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
    first_letter(cx);
    let (after, opened) = ws.update(cx, |w, _| (w.store.list().len(), w.current.clone()));
    assert_eq!(after, before + 1, "the dock pen created one note");
    assert_ne!(opened, old, "and opened it");
    // The library screen: the footer's pill, one tap, the same result. (The
    // guard's window is aged first: two deliberate taps in one test would
    // otherwise read as one double tap -- that case has its own test below.)
    ws.update(cx, |w, cx| {
        w.last_new_note_press =
            Some(cx.background_executor().now() - std::time::Duration::from_secs(1));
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
    assert!(editor_focused(&ws, cx), "it opens focused");
    first_letter(cx);
    assert_eq!(
        ws.update(cx, |w, _| w.store.list().len()),
        after + 1,
        "the library pill created one note"
    );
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
    assert!(editor_focused(&ws, cx), "the new note is focused");
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the new note is open").read(cx);
        assert_eq!(
            e.core.sel.head.block,
            delu_doc::editor::core::TITLE,
            "the caret starts in the title"
        );
    });
    first_letter(cx);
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
    // ⌘N itself lands in the same folder: one path, two doors.
    cx.simulate_keystrokes("cmd-n");
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    first_letter(cx);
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
    assert!(editor_focused(&ws, cx), "the new note takes the keys");
    first_letter(cx);
    assert!(
        ws.update(cx, |w, _| w.store.list().len()) > before,
        "Enter on the row created a note"
    );
}

/// Tab-walk until the focused control is the one painted at `selector`'s bounds,
/// identified by its reported bounds (the shared focus path's `report_bounds`),
/// never by answering stops on the way (the palette trap). Starts from the
/// workspace root handle, whose Tab indents in the editor.
fn tab_to_selector(
    ws: &gpui::Entity<crate::app::Workspace>,
    cx: &mut gpui::VisualTestContext,
    selector: &'static str,
) -> bool {
    tab_walk(ws, cx, selector, false)
}

/// `tab_to_selector` backwards (⇧Tab): from the root the walk wraps to the last
/// stop -- the way to a layered drawer's row, whose stops sit past the editor's
/// (where a forward Tab indents instead of moving on).
fn tab_to_selector_backwards(
    ws: &gpui::Entity<crate::app::Workspace>,
    cx: &mut gpui::VisualTestContext,
    selector: &'static str,
) -> bool {
    tab_walk(ws, cx, selector, true)
}

fn tab_walk(
    ws: &gpui::Entity<crate::app::Workspace>,
    cx: &mut gpui::VisualTestContext,
    selector: &'static str,
    backwards: bool,
) -> bool {
    let target = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is drawn"));
    let (_tx, ty, tw, th) = (
        f32::from(target.origin.x),
        f32::from(target.origin.y),
        f32::from(target.size.width),
        f32::from(target.size.height),
    );
    let on_it = |cx: &mut gpui::VisualTestContext| {
        ws.update_in(cx, |_, window, cx| {
            let Some(focused) = window.focused(cx) else {
                return false;
            };
            match crate::design::focus::bounds_of(&focused) {
                // x excluded: a sliding drawer's painted bounds carry its slide
                // offset, its reported (layout) bounds do not; y and size are the
                // row's own either way.
                Some(b) => {
                    (f32::from(b.origin.y) - ty).abs() < 1.
                        && (f32::from(b.size.width) - tw).abs() < 1.
                        && (f32::from(b.size.height) - th).abs() < 1.
                }
                None => false,
            }
        })
    };
    let mut reached = on_it(cx);
    for _ in 0..80 {
        if reached {
            break;
        }
        cx.simulate_keystrokes(if backwards { "shift-tab" } else { "tab" });
        cx.run_until_parked();
        reached = on_it(cx);
    }
    reached
}

/// Enter on the focused control: the keystroke, plus the key release GPUI
/// clicks on, which the test platform's dispatch does not send.
fn enter_on_focused(cx: &mut gpui::VisualTestContext) {
    cx.simulate_keystrokes("enter");
    let keystroke = gpui::Keystroke::parse("enter").expect("enter parses");
    cx.update(|window, cx| {
        use gpui::InputEvent as _;
        window.dispatch_event(gpui::KeyUpEvent { keystroke }.to_platform_input(), cx);
    });
    cx.run_until_parked();
}

/// F1: a fast double click on a New note button makes one note, not two -- the
/// second press of the double click is ignored (count or the tap window) --
/// and ⌘N on a new note that is still empty stays on it.
#[gpui::test]
fn a_double_press_makes_one_note_and_cmd_n_on_an_empty_one_stays(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    ws.update(cx, |w, cx| {
        w.sidebar_open = true;
        w.sidebar_auto_hidden = false;
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    draw(cx, &ws, (1440., 900.));
    let before = ws.update(cx, |w, _| w.store.list().len());
    let btn = cx
        .debug_bounds("sb-new-note")
        .expect("the sidebar New note");
    cx.simulate_click(btn.center(), gpui::Modifiers::none());
    let pressed = crate::clock::now();
    // the letter lands between the two presses, so a second note would show
    first_letter(cx);
    let first = ws.read_with(cx, |w, _| w.current.clone());
    assert!(first.is_some(), "the press and a letter made a note");
    cx.simulate_click(btn.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        ws.read_with(cx, |w, _| w.current.clone()),
        first,
        "the double press stays on the one note"
    );
    // The window is the app clock's: just inside it (399 ms after the press) a press is still
    // the double press; just outside (401 ms) it is a new one. The draw above took a frame.
    crate::clock::advance(
        std::time::Duration::from_millis(399).saturating_sub(crate::clock::since(pressed)),
    );
    cx.simulate_click(btn.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    assert_eq!(
        ws.read_with(cx, |w, _| w.current.clone()),
        first,
        "a press just inside the window makes no note"
    );
    crate::clock::advance(std::time::Duration::from_millis(2));
    cx.simulate_click(btn.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    assert!(
        ws.read_with(cx, |w, _| w.fresh_note().is_some()),
        "a press just outside the window opens a new one"
    );
    cx.simulate_keystrokes("cmd-n");
    cx.simulate_keystrokes("cmd-n");
    first_letter(cx);
    assert_eq!(
        ws.update(cx, |w, _| w.store.list().len()),
        before + 2,
        "⌘N on an empty new note is that note"
    );
}

/// F2: with the sidebar closed, Today, Inbox, Pinned and Trash carry the same
/// ghost button at the right of their top bar (pen, or pen plus words); with
/// the sidebar beside them the row is the entry and no top-bar form draws.
#[gpui::test]
fn list_pages_carry_new_note_with_the_sidebar_closed(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    let views = [
        View::Quick(crate::delu_shell::Quick::Today),
        View::Quick(crate::delu_shell::Quick::Inbox),
        View::Quick(crate::delu_shell::Quick::Pinned),
        View::Trash,
    ];
    for view in views {
        ws.update(cx, |w, cx| {
            w.sidebar_open = false;
            w.sidebar_auto_hidden = false;
            w.show_view(view, cx);
            cx.notify();
        });
        draw(cx, &ws, (1440., 900.));
        draw(cx, &ws, (1440., 900.));
        assert!(
            cx.debug_bounds("tb-new-note").is_some(),
            "the ghost New note on {view:?} with the sidebar closed"
        );
        ws.update(cx, |w, cx| {
            w.sidebar_open = true;
            cx.notify();
        });
        draw(cx, &ws, (1440., 900.));
        draw(cx, &ws, (1440., 900.));
        assert!(
            cx.debug_bounds("tb-new-note").is_none(),
            "no top-bar New note beside the sidebar on {view:?}"
        );
        assert!(
            cx.debug_bounds("sb-new-note").is_some(),
            "the sidebar row covers {view:?} with the sidebar open"
        );
    }
    // And it works: the ghost on Today creates at the top level, where ⌘N does.
    ws.update(cx, |w, cx| {
        w.sidebar_open = false;
        w.show_view(View::Quick(crate::delu_shell::Quick::Today), cx);
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    draw(cx, &ws, (1440., 900.));
    let before = ws.update(cx, |w, _| w.store.list().len());
    assert_eq!(
        ws.read_with(cx, |w, _| w.new_note_folder()),
        None,
        "from Today ⌘N creates at the top level, and the tooltip says so"
    );
    let btn = cx
        .debug_bounds("tb-new-note")
        .expect("Today's ghost button");
    cx.simulate_click(btn.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    first_letter(cx);
    assert_eq!(
        ws.update(cx, |w, _| w.store.list().len()),
        before + 1,
        "the ghost on Today created one note"
    );
}

/// Item 45: with the sidebar closed, a quick page (Today here) carries the
/// same search trigger a note page does; with it open, the sidebar's own field
/// is the one entry and the header carries none.
#[gpui::test]
fn quick_pages_carry_the_search_trigger_with_the_sidebar_closed(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    ws.update(cx, |w, cx| {
        w.sidebar_open = false;
        w.sidebar_auto_hidden = false;
        w.show_view(View::Quick(crate::delu_shell::Quick::Today), cx);
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    draw(cx, &ws, (1440., 900.));
    assert!(
        cx.debug_bounds("palette-trigger").is_some()
            || cx.debug_bounds("palette-trigger-icon").is_some(),
        "Today carries a search trigger with the sidebar closed"
    );
    ws.update(cx, |w, cx| {
        w.sidebar_open = true;
        w.show_view(View::Quick(crate::delu_shell::Quick::Today), cx);
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    draw(cx, &ws, (1440., 900.));
    assert!(
        cx.debug_bounds("palette-trigger").is_none(),
        "no second search entry beside the sidebar's field"
    );
}

/// F2 (Graph): the crowded graph bar carries the pen alone at its right with
/// the sidebar closed, and none with it open.
#[gpui::test]
fn graph_carries_the_pen_with_the_sidebar_closed(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    ws.update(cx, |w, cx| {
        w.sidebar_open = false;
        w.sidebar_auto_hidden = false;
        w.gx_open(crate::delu_graph::ui::Mode::Graph, cx);
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    draw(cx, &ws, (1440., 900.));
    let btn = cx
        .debug_bounds("tb-new-note")
        .expect("the pen on the graph bar with the sidebar closed");
    assert!(
        f32::from(btn.size.height) == 28.,
        "the pen alone, at bar height: {btn:?}"
    );
    let before = ws.update(cx, |w, _| w.store.list().len());
    cx.simulate_click(btn.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    first_letter(cx);
    assert_eq!(
        ws.update(cx, |w, _| w.store.list().len()),
        before + 1,
        "the graph pen created one note"
    );
    // Reopen the graph (creation opened the note) with the sidebar beside it.
    ws.update(cx, |w, cx| {
        w.sidebar_open = true;
        w.gx_open(crate::delu_graph::ui::Mode::Graph, cx);
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    draw(cx, &ws, (1440., 900.));
    assert!(
        cx.debug_bounds("tb-new-note").is_none(),
        "no pen on the graph bar beside the sidebar"
    );
}

/// F4: the tablet drawer's New note row is Tab reachable through the shared
/// focus path, and Enter on it creates in the open note's folder.
#[gpui::test]
fn touch_drawer_new_note_row_is_tab_reachable(cx: &mut TestAppContext) {
    let _held = Held::new().touch_app(cx);
    let (ws, cx, _dir) = open_in_subfolder(cx);
    draw(cx, &ws, (768., 1024.));
    draw(cx, &ws, (768., 1024.));
    ws.update(cx, |w, cx| {
        w.mobile.drawer = true;
        w.mobile.notify_layer(cx);
        cx.notify();
    });
    // Let the drawer's slide finish: its row is painted off-screen until it lands.
    for _ in 0..6 {
        draw(cx, &ws, (768., 1024.));
        cx.run_until_parked();
    }
    let essays = ws.update(cx, |w, _| {
        w.entries
            .iter()
            .find(|e| e.meta.folder.is_some() && e.title == "Essays")
            .expect("the Essays folder")
            .id
            .clone()
    });
    let before = ws.update(cx, |w, _| w.store.list().len());
    ws.update_in(cx, |w, window, cx| {
        let root = w.focus.clone();
        window.focus(&root, cx);
    });
    assert!(
        tab_to_selector_backwards(&ws, cx, "tr-new-note-new-note"),
        "Tab reached the drawer New note row"
    );
    enter_on_focused(cx);
    draw(cx, &ws, (768., 1024.));
    first_letter(cx);
    assert_eq!(
        ws.update(cx, |w, _| w.store.list().len()),
        before + 1,
        "Enter on the row created one note"
    );
    let parent = ws.update(cx, |w, _| {
        let id = w.current.clone().expect("a note is open");
        w.entries
            .iter()
            .find(|e| e.id == id)
            .and_then(|e| e.meta.parent.clone())
    });
    assert_eq!(parent.as_deref(), Some(essays.as_str()), "in Essays");
    assert!(
        !ws.read_with(cx, |w, _| w.mobile.drawer),
        "the drawer closed over the new note"
    );
}

/// F5: the search glyph (the palette trigger's icon form, drawn whenever the
/// sidebar is closed and the field does not fit) is Tab reachable, and Enter
/// on it opens the palette.
#[gpui::test]
fn palette_search_icon_is_tab_reachable(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    ws.update(cx, |w, cx| {
        w.sidebar_open = false;
        w.sidebar_auto_hidden = false;
        w.reader.held = crate::delu_reader::state::Hold::NoProvider;
        cx.notify();
    });
    draw(cx, &ws, (640., 800.));
    draw(cx, &ws, (640., 800.));
    assert!(
        cx.debug_bounds("palette-trigger").is_none(),
        "the icon form at 640 (the field folds to it)"
    );
    assert!(
        cx.debug_bounds("palette-trigger-icon").is_some(),
        "the search glyph is drawn"
    );
    ws.update_in(cx, |w, window, cx| {
        let root = w.focus.clone();
        window.focus(&root, cx);
    });
    assert!(
        tab_to_selector(&ws, cx, "palette-trigger-icon"),
        "Tab reached the search icon"
    );
    enter_on_focused(cx);
    assert!(
        ws.read_with(cx, |w, _| w.search_open),
        "Enter opened the palette"
    );
}

/// Every control the bars assert on, fully inside the window at `w` and
/// pairwise non-overlapping (x-ranges disjoint). Panics naming the width.
fn assert_bar_controls_fit(
    cx: &mut gpui::VisualTestContext,
    w: f32,
    sels: &[&'static str],
    what: &str,
) {
    let mut boxes: Vec<(&'static str, f32, f32)> = Vec::new();
    for s in sels {
        if let Some(b) = cx.debug_bounds(s) {
            let x = f32::from(b.origin.x);
            boxes.push((s, x, x + f32::from(b.size.width)));
        }
    }
    for (name, x0, x1) in &boxes {
        assert!(
            *x0 >= 0. && *x1 <= w,
            "{what}: {name} fully inside {w}: {x0}..{x1}"
        );
    }
    for i in 0..boxes.len() {
        for j in i + 1..boxes.len() {
            let (a, b) = (&boxes[i], &boxes[j]);
            assert!(
                a.2 <= b.1 || b.2 <= a.1,
                "{what}: {} and {} overlap at {w}: {a:?} vs {b:?}",
                a.0,
                b.0
            );
        }
    }
}

/// What the bars' controls draw at one width: whether each is drawn, and how wide. See
/// [`sweep_widths`].
fn bar_form(cx: &mut gpui::VisualTestContext, names: &[&'static str]) -> Vec<(bool, f32)> {
    names
        .iter()
        .map(|s| match cx.debug_bounds(s) {
            Some(b) => (true, f32::from(b.size.width)),
            None => (false, 0.),
        })
        .collect()
}

/// F7 (Graph): from 600 to 1600, sidebar open and closed, the close
/// button and (with no sidebar beside the page) the pen are fully inside the
/// window -- the wide form's switch point is the measured sum of the parts
/// actually drawn (F8), so no width band pushes the close button out. Every
/// mix of the variable parts: Tensions 0 / 99, and
/// the scope All notes / its longest label (Edited in the last 30 days).
/// Drawn every 20 px and, where the bar changes form, at the last width of the
/// old form and the first of the new one and a pixel beyond each ([`sweep_widths`]).
#[gpui::test]
fn graph_bar_fits_every_width_600_to_1600(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    ws.update(cx, |w, cx| {
        w.sidebar_open = false;
        w.sidebar_auto_hidden = false;
        w.gx_open(crate::delu_graph::ui::Mode::Graph, cx);
        cx.notify();
    });
    let scopes = [
        crate::delu_graph::ui::scope::Scope::All,
        crate::delu_graph::ui::scope::Scope::EditedWithin { days: 30 },
        crate::delu_graph::ui::scope::Scope::Folder(
            "Everything I have ever written about parking, streets and the city".into(),
        ),
    ];
    let controls = [
        "graph-close",
        "tb-new-note",
        "gx-scope",
        "gx-find-btn",
        "gx-layout",
        "gx-pill-tb-tens",
        "gx-more",
    ];
    for scope in scopes {
        for tens in [0, 1, 99] {
            ws.update(cx, |w, cx| {
                w.gx.scope.scope = scope.clone();
                w.gx_force_counts(tens);
                cx.notify();
            });
            for open in [false, true] {
                ws.update(cx, |w, cx| {
                    w.sidebar_open = open;
                    cx.notify();
                });
                sweep_widths(600, 1600, 20, |w| {
                    let w = w as f32;
                    draw(cx, &ws, (w, 800.));
                    let ctx = format!("tens {tens}, sidebar open: {open}");
                    assert!(
                        cx.debug_bounds("graph-close").is_some(),
                        "the close button drawn at {w} ({ctx})"
                    );
                    assert!(
                        cx.debug_bounds("gx-scope").is_some(),
                        "the scope drawn at {w} ({ctx})"
                    );
                    if open && w >= 1000. {
                        assert!(
                            cx.debug_bounds("tb-new-note").is_none(),
                            "no pen beside the sidebar at {w} ({ctx})"
                        );
                    } else {
                        assert!(
                            cx.debug_bounds("tb-new-note").is_some(),
                            "the pen drawn at {w} ({ctx})"
                        );
                    }
                    assert_bar_controls_fit(cx, w, &controls, "graph bar");
                    bar_form(cx, &controls)
                });
            }
        }
    }
}

/// The scope button holds its name or cuts it with "…": the name stays clear of the arrow and
/// the arrow inside the button, at every width, sidebar away and shown. In Tensions the way back
/// keeps its place, however short the bar.
#[gpui::test]
fn the_scope_button_fits_or_cuts_its_name(cx: &mut TestAppContext) {
    use crate::delu_graph::ui::Mode;
    use crate::delu_graph::ui::scope::Scope;
    let (ws, cx) = open_with_note(cx);
    ws.update(cx, |w, cx| {
        w.sidebar_auto_hidden = false;
        w.gx_open(Mode::Graph, cx);
        cx.notify();
    });
    let long = "Everything I have ever written about parking, streets and the city";
    for scope in [Scope::All, Scope::Folder(long.into())] {
        for mode in [Mode::Graph, Mode::Tensions] {
            for open in [false, true] {
                ws.update(cx, |w, cx| {
                    w.sidebar_open = open;
                    w.gx.scope.scope = scope.clone();
                    w.gx_set_mode(mode, cx);
                    cx.notify();
                });
                for width in (600..=1600).step_by(20) {
                    let width = width as f32;
                    draw(cx, &ws, (width, 800.));
                    draw(cx, &ws, (width, 800.));
                    let at = format!("{scope:?} {mode:?} {width}, sidebar open: {open}");
                    let mut of = |id: &'static str| {
                        cx.debug_bounds(id).unwrap_or_else(|| panic!("{id}, {at}"))
                    };
                    let (button, name) = (of("gx-scope"), of("gx-scope-label"));
                    let (arrow, close) = (of("gx-scope-chevron"), of("graph-close"));
                    assert!(name.size.width > px(0.), "some name, {at}: {name:?}");
                    assert!(name.right() <= arrow.left(), "clear of the arrow, {at}");
                    assert!(arrow.right() <= button.right(), "the arrow is in, {at}");
                    assert!(button.size.width <= px(280.), "{at}: {button:?}");
                    assert!(close.right() <= px(width), "{at}: {close:?}");
                    if mode == Mode::Tensions && cx.debug_bounds("gx-crumb-graph").is_some() {
                        let back = cx.debug_bounds("gx-crumb-graph").expect("drawn");
                        assert!(back.right() <= button.left(), "the way back, {at}");
                        assert!(back.size.width > px(30.), "whole, {at}: {back:?}");
                    }
                }
            }
        }
    }
}

/// F7 (Trash): from 600 to 1600, empty and with notes, sidebar open
/// and closed, close, search, the pen, the auto-delete button and the empty
/// button are fully inside the window and never overlap -- the label folds
/// first, then the auto-delete label, before anything would crowd out. Drawn
/// every 20 px and at each change of form, as the Graph's bar is ([`sweep_widths`]).
#[gpui::test]
fn trash_bar_fits_every_width_600_to_1600(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    let entry = crate::store::TrashEntry {
        id: "trashed-for-the-sweep".into(),
        title: "Old page".into(),
        icon: None,
        deleted: 0,
        parent: None,
        meta: crate::store::Meta::default(),
        top: String::new(),
    };
    let controls = [
        "trash-close",
        "trash-search-box",
        "trash-auto",
        "trash-empty",
        "tb-new-note",
    ];
    for with_notes in [false, true] {
        ws.update_in(cx, |w, window, cx| {
            w.sidebar_open = false;
            w.sidebar_auto_hidden = false;
            w.show_view(View::Trash, cx);
            let _ = window;
            // after show_view: opening Trash reloads its entries from the store
            w.trash = if with_notes {
                vec![entry.clone()]
            } else {
                Vec::new()
            };
            cx.notify();
        });
        for open in [false, true] {
            ws.update(cx, |w, cx| {
                w.sidebar_open = open;
                cx.notify();
            });
            sweep_widths(600, 1600, 20, |w| {
                let w = w as f32;
                draw(cx, &ws, (w, 800.));
                for s in ["trash-close", "trash-search-box", "trash-auto"] {
                    assert!(
                        cx.debug_bounds(s).is_some(),
                        "{s} drawn at {w} (sidebar open: {open}, notes: {with_notes})"
                    );
                }
                if with_notes {
                    assert!(
                        cx.debug_bounds("trash-empty").is_some(),
                        "the empty button drawn at {w} (sidebar open: {open})"
                    );
                }
                if open && w >= 1000. {
                    assert!(
                        cx.debug_bounds("tb-new-note").is_none(),
                        "no pen beside the sidebar at {w}"
                    );
                } else {
                    assert!(
                        cx.debug_bounds("tb-new-note").is_some(),
                        "the pen drawn at {w} (sidebar open: {open}, notes: {with_notes})"
                    );
                }
                assert_bar_controls_fit(cx, w, &controls, "trash bar");
                bar_form(cx, &controls)
            });
        }
    }
}

/// F6: right-clicking the New note row (a row with no entry and no menu, like
/// the quick rows) sets no dangling menu state and does not steal the keys.
#[gpui::test]
fn right_click_on_new_note_row_steals_no_focus(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    ws.update(cx, |w, cx| {
        w.sidebar_open = true;
        w.sidebar_auto_hidden = false;
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    draw(cx, &ws, (1440., 900.));
    assert!(editor_focused(&ws, cx), "the editor holds the keys");
    let root = ws.read_with(cx, |w, _| w.focus.clone());
    let btn = cx
        .debug_bounds("sb-new-note")
        .expect("the sidebar New note");
    cx.simulate_mouse_down(
        btn.center(),
        gpui::MouseButton::Right,
        gpui::Modifiers::none(),
    );
    cx.run_until_parked();
    assert!(
        ws.read_with(cx, |w, _| w.row_menu.is_none()),
        "no dangling row menu state"
    );
    let focused = ws.update_in(cx, |_, window, cx| window.focused(cx));
    assert_ne!(
        focused,
        Some(root),
        "the handler did not move the keys to the workspace root"
    );
}

/// A new note from a list page (Inbox, Today, Pinned, Trash, Graph) starts
/// empty with the caret in its title, by ⌘N and by the New note button alike,
/// however many placeholder-named notes the library already holds: the file
/// it is created under (`Untitled`, `Untitled (2)`, …) is a name, never title
/// text for the first Enter to split into the body. Keys are dispatched as
/// the self-test dispatches them; after a typed title, Enter and body words
/// the file on disk holds exactly those words, under the typed title's name.
#[gpui::test]
fn a_new_note_from_a_list_page_starts_empty_and_saves_only_what_was_typed(cx: &mut TestAppContext) {
    fn type_words(cx: &mut gpui::VisualTestContext, words: &str) {
        cx.update(|window, cx| {
            for ch in words.chars() {
                let s = ch.to_string();
                window.dispatch_keystroke(
                    gpui::Keystroke {
                        modifiers: gpui::Modifiers::default(),
                        key: if ch == ' ' { "space".into() } else { s.clone() },
                        key_char: Some(s),
                    },
                    cx,
                );
            }
        });
        cx.run_until_parked();
    }

    for existing in 0..=2usize {
        for via_button in [false, true] {
            for (page, view) in [
                ("Inbox", View::Quick(crate::delu_shell::Quick::Inbox)),
                ("Today", View::Quick(crate::delu_shell::Quick::Today)),
                ("Pinned", View::Quick(crate::delu_shell::Quick::Pinned)),
                ("Trash", View::Trash),
                ("Graph", View::Graph),
            ] {
                let door = if via_button { "button" } else { "cmd-n" };
                let where_ =
                    format!("from {page} by {door} with {existing} Untitled already there");
                let files: Vec<(String, String)> = (0..existing)
                    .map(|i| {
                        (
                            if i == 0 {
                                "Untitled".to_string()
                            } else {
                                format!("Untitled ({})", i + 1)
                            },
                            String::new(),
                        )
                    })
                    .collect();
                let (ws, cx) = open_files_with(cx, &files, false);
                ws.update(cx, |w, cx| {
                    w.sidebar_open = false;
                    w.sidebar_auto_hidden = false;
                    if page == "Graph" {
                        w.gx_open(crate::delu_graph::ui::Mode::Graph, cx);
                    } else {
                        w.show_view(view, cx);
                    }
                    cx.notify();
                });
                draw(cx, &ws, (1440., 900.));
                draw(cx, &ws, (1440., 900.));
                if via_button {
                    let btn = cx
                        .debug_bounds("tb-new-note")
                        .unwrap_or_else(|| panic!("the New note button is drawn {where_}"));
                    cx.simulate_click(btn.center(), gpui::Modifiers::none());
                } else {
                    cx.simulate_keystrokes("cmd-n");
                }
                cx.run_until_parked();
                draw(cx, &ws, (1440., 900.));
                draw(cx, &ws, (1440., 900.));
                assert!(
                    editor_focused(&ws, cx),
                    "the new note takes the keys {where_}"
                );
                ws.read_with(cx, |w, cx| {
                    let e = w
                        .editor
                        .as_ref()
                        .expect("the new note is open")
                        .read(cx);
                    assert_eq!(
                        e.core.doc.title.text, "",
                        "the title starts empty {where_}: the placeholder file name is not title text"
                    );
                    assert_eq!(
                        e.core.sel.head.block,
                        delu_doc::editor::core::TITLE,
                        "the caret starts in the title {where_}"
                    );
                    assert!(
                        e.core.doc.blocks.iter().all(|b| b.text.text.is_empty()),
                        "the body starts empty {where_}"
                    );
                });
                type_words(cx, "typed title words");
                cx.update(|window, cx| {
                    let enter = crate::shortcuts::parse_key("enter").expect("enter parses");
                    window.dispatch_keystroke(enter, cx);
                });
                cx.run_until_parked();
                type_words(cx, "body words here");
                draw(cx, &ws, (1440., 900.));
                ws.read_with(cx, |w, cx| {
                    let e = w.editor.as_ref().expect("the new note is open").read(cx);
                    assert_eq!(
                        e.core.doc.title.text, "typed title words",
                        "only the typed words are the title {where_}"
                    );
                    assert_eq!(
                        e.core.doc.blocks.first().map(|b| b.text.text.as_str()),
                        Some("body words here"),
                        "only the typed words are the body {where_}"
                    );
                });
                let id = ws.update(cx, |w, cx| {
                    assert!(w.flush(cx), "the save lands {where_}");
                    w.current.clone().expect("the new note is open")
                });
                cx.run_until_parked();
                // The rename to the typed title lands as a tree write; wait
                // (bounded) for the file to appear under its title's name.
                let mut disk = None;
                for _ in 0..100 {
                    cx.run_until_parked();
                    draw(cx, &ws, (1440., 900.));
                    let named = ws.read_with(cx, |w, _| w.store.file_path(&w.store.key(&id)));
                    if let Some(path) = named
                        && path
                            .file_name()
                            .is_some_and(|n| n == "typed title words.md")
                        && let Ok(text) = std::fs::read_to_string(&path)
                    {
                        disk = Some(text);
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
                let disk = disk
                    .unwrap_or_else(|| panic!("the note was renamed to its typed title {where_}"));
                assert_eq!(
                    disk.trim(),
                    "body words here",
                    "the file on disk holds only the typed body {where_}: {disk:?}"
                );
            }
        }
    }
}

/// The bar's one rule, drawn: 360 to 1800 in 20 px steps, sidebar open and closed,
/// idle, waiting, a held status, reading, failed and stopped. No part may go down as
/// the window grows, the right-hand controls, Check me and More among them, never overlap and stay inside the window, and the title
/// keeps its minimum where the bar can hold it. Below 600 the phone's own bar is
/// drawn, so only its fit is checked there; with the sidebar open the walk starts
/// at 1000, where the page pane begins to shrink by the sidebar's width.
#[gpui::test]
fn the_top_bar_only_grows_with_the_window(cx: &mut TestAppContext) {
    let (ws, cx, _dir) = open_in_subfolder_root(cx, "P", "Stop making cities build parking");
    // "palette" is the field or its icon, whichever form is drawn: one part
    // that only grows (the icon never shrinks while the field replaces it).
    const PARTS: [&str; 6] = [
        "top-bar-title",
        "top-bar-crumb",
        "palette",
        "tb-conn-label",
        "tb-new-note-label",
        "reader-state-word",
    ];
    // The state passes: idle, waiting, the held words (never folded), reading,
    // failed and stopped.
    for state in 0..6 {
        let word_state = matches!(state, 1 | 3 | 4 | 5);
        ws.update(cx, |w, cx| {
            w.reader_sync_client(cx);
            let key = w.reader.note_key().expect("a note").to_owned();
            let now = crate::delu_reader::clock::now_ms();
            w.reader.held = if state == 2 {
                crate::delu_reader::state::Hold::NoProvider
            } else {
                crate::delu_reader::state::Hold::None
            };
            w.reader.wake_at = (state == 1).then(|| now.saturating_add(60_000));
            w.reader.runs.remove(&key);
            w.reader.failures.remove(&key);
            w.reader.errors.remove(&key);
            w.reader.stopped = None;
            match state {
                3 => {
                    w.reader.runs.insert(
                        key,
                        crate::delu_reader::state::Run {
                            progress: Some(crate::delu_reader::state::Progress::new(now)),
                            ..Default::default()
                        },
                    );
                }
                4 => w
                    .reader
                    .set_trouble_at(&key, "Something went wrong.".into()),
                5 => {
                    w.reader.stopped = Some(crate::delu_reader::state::Stopped {
                        line: "plan limit used up".into(),
                        action: delu_reader::FailureAction::ChangeModel,
                        until_ms: now + 3_600_000,
                        reset_ms: None,
                        provider: String::new(),
                        model: String::new(),
                        gone: false,
                    });
                }
                _ => {}
            }
            cx.notify();
        });
        for open in [false, true] {
            ws.update(cx, |v, cx| {
                v.sidebar_open = open;
                v.sidebar_auto_hidden = false;
                cx.notify();
            });
            let mut last = [0f32; PARTS.len()];
            // The phone's bar below 600, then the desktop bar (600 and up with the
            // sidebar closed, 1000 and up with it open).
            let (from, to) = if open { (1000, 1800) } else { (360, 1800) };
            for w in (from..=to).step_by(20) {
                let w = w as f32;
                draw(cx, &ws, (w, 900.));
                draw(cx, &ws, (w, 900.));
                let desktop = w >= 600.;
                let mut boxes: Vec<(&str, f32, f32)> = Vec::new();
                for (i, s) in PARTS.iter().enumerate() {
                    let b = if *s == "palette" {
                        cx.debug_bounds("palette-trigger")
                            .or_else(|| cx.debug_bounds("palette-trigger-icon"))
                    } else {
                        cx.debug_bounds(s)
                    };
                    let width = b.as_ref().map_or(0., |b| f32::from(b.size.width));
                    if desktop && width < last[i] {
                        // The owner's rule (2026-12-16) lets the title give way to the
                        // state word it now always draws from 700: the word takes the
                        // count's slot, and the title pays for it first. Every other
                        // part still only grows.
                        let word = cx
                            .debug_bounds("reader-state-word")
                            .map_or(0., |b| f32::from(b.size.width));
                        assert_eq!(
                            *s, "top-bar-title",
                            "{s} went down at {w} (sidebar {open}, state {state}): {width} < {}",
                            last[i]
                        );
                        assert!(word_state, "only a state word is new to the fixed side");
                        assert!(
                            width + word + 10. >= last[i],
                            "the title gave up more than the word at {w}: {width} < {} (word {word})",
                            last[i]
                        );
                    }
                    last[i] = width;
                    if let Some(b) = b {
                        let (x0, x1) = (f32::from(b.origin.x), f32::from(b.origin.x) + width);
                        assert!(
                            x0 >= 0. && x1 <= w + 1.,
                            "{s} outside the window at {w}: {x0}..{x1}"
                        );
                        boxes.push((s, x0, x1));
                    }
                }
                // Check me and More do not grow, so they join for the overlap only.
                for s in ["reader-check", "doc-more"] {
                    if let Some(b) = cx.debug_bounds(s) {
                        let (x0, x1) = (f32::from(b.left()), f32::from(b.right()));
                        assert!(x0 >= 0. && x1 <= w + 1., "{s} outside at {w}: {x0}..{x1}");
                        boxes.push((s, x0, x1));
                    }
                }
                for i in 0..boxes.len() {
                    for j in i + 1..boxes.len() {
                        let (a, b) = (boxes[i], boxes[j]);
                        assert!(
                            a.2 <= b.1 + 1. || b.2 <= a.1 + 1.,
                            "{} and {} overlap at {w}: {a:?} vs {b:?}",
                            a.0,
                            b.0
                        );
                    }
                }
                // The title keeps its minimum once the bar can hold it: the
                // fixed side and the minimum need about 750 px at a pointer
                // below the sidebar's docking width, and the waiting word the
                // title pays for pushes that width out by the word.
                let word = if word_state {
                    boxes
                        .iter()
                        .find(|(s, _, _)| *s == "reader-state-word")
                        .map_or(0., |(_, a, b)| b - a)
                } else {
                    0.
                };
                if desktop && w >= if open { 1000. } else { 760. } + word {
                    let title = cx
                        .debug_bounds("top-bar-title")
                        .map_or(0., |b| f32::from(b.size.width));
                    assert!(title >= 200. - 1., "the title is {title} at {w}");
                }
            }
        }
    }
}

/// With the sidebar closed the search field stands from Delu's face as far as
/// Connections stands from the comment count, at a pointer and with touch controls.
#[gpui::test]
fn the_search_field_keeps_the_bars_gap_before_delus_face(cx: &mut TestAppContext) {
    let _held = Held::new().touches();
    for touch in [false, true] {
        cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, touch));
        let (ws, cx) = open_with_note(cx);
        super::seed_comments(&ws, cx, 5);
        ws.update(cx, |w, cx| {
            w.sidebar_open = false;
            w.sidebar_auto_hidden = false;
            cx.notify();
        });
        for w in [1440., 1280., 1100.] {
            draw(cx, &ws, (w, 900.));
            draw(cx, &ws, (w, 900.));
            let mut at = |s: &'static str| {
                cx.debug_bounds(s)
                    .unwrap_or_else(|| panic!("{s} is drawn at {w} (touch {touch})"))
            };
            let before = f32::from(at("reader-status").left() - at("palette-trigger").right());
            let after = f32::from(at("tb-conn").left() - at("reader-count").right());
            assert!(
                (before - after).abs() <= 0.5,
                "{w} (touch {touch}): {before} before the face, {after} after the count"
            );
        }
        // A state word takes the count's slot, so the same gap follows it.
        ws.update(cx, |w, cx| {
            w.reader_sync_client(cx);
            // an AI is connected: with none, the bar has no words
            w.reader.refusal = None;
            w.reader.held = crate::delu_reader::state::Hold::None;
            w.reader.wake_at = Some(crate::delu_reader::clock::now_ms().saturating_add(60_000));
            cx.notify();
        });
        for w in [1440., 900., 700.] {
            draw(cx, &ws, (w, 900.));
            draw(cx, &ws, (w, 900.));
            let mut at = |s: &'static str| {
                cx.debug_bounds(s)
                    .unwrap_or_else(|| panic!("{s} is drawn at {w} (touch {touch})"))
            };
            let after = f32::from(at("tb-conn").left() - at("reader-state-word").right());
            let want = if touch { 14. } else { 18. };
            assert!(
                (after - want).abs() <= 0.5,
                "{w} (touch {touch}): {after} after the state word, want {want}"
            );
        }
    }
}

/// 700 to 1600 in 10 px steps, sidebar closed, five comments, at a pointer and with
/// touch controls: the wider gap before the face pushes nothing out of the window and
/// nothing onto its neighbour.
#[gpui::test]
fn nothing_is_pushed_out_of_the_bar_from_700_up(cx: &mut TestAppContext) {
    let _held = Held::new().touches();
    for touch in [false, true] {
        cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, touch));
        let (ws, cx) = open_with_note(cx);
        super::seed_comments(&ws, cx, 5);
        ws.update(cx, |w, cx| {
            w.sidebar_open = false;
            w.sidebar_auto_hidden = false;
            cx.notify();
        });
        for w in (700..=1600).step_by(10) {
            let w = w as f32;
            draw(cx, &ws, (w, 900.));
            draw(cx, &ws, (w, 900.));
            let mut boxes: Vec<(&str, f32, f32)> = Vec::new();
            for s in [
                "top-bar-crumb-row",
                "palette-trigger",
                "palette-trigger-icon",
                "reader-status",
                "tb-conn",
                "reader-check",
                "tb-new-note",
                "doc-more",
            ] {
                if let Some(b) = cx.debug_bounds(s) {
                    boxes.push((s, f32::from(b.left()), f32::from(b.right())));
                }
            }
            for s in ["reader-status", "reader-check", "tb-new-note", "doc-more"] {
                assert!(
                    boxes.iter().any(|b| b.0 == s),
                    "{s} is drawn at {w} (touch {touch})"
                );
            }
            for pair in boxes.windows(2) {
                assert!(
                    pair[0].2 <= pair[1].1 + 0.5,
                    "{w} (touch {touch}): {:?} runs into {:?}",
                    pair[0],
                    pair[1]
                );
            }
            assert!(
                boxes.iter().all(|b| b.1 >= 0. && b.2 <= w + 0.5),
                "{w} (touch {touch}): outside the window: {boxes:?}"
            );
        }
    }
}
