//! Library, folders, trash, back pages, drawer rows and F6.
//!
//! Tests moved verbatim from `app::render_tests`; library data is temporary.

#[cfg(unix)]
use super::PermGuard;
#[cfg_attr(
    not(feature = "voice"),
    allow(unused_imports, reason = "WORDS serves only the voice filing tests")
)]
use super::{
    SIZES, WORDS, assert_inside, block_with_text, caret_point, draw, editor_focused, long_note,
    note_place, open, open_files, open_in_subfolder, open_in_subfolder_titled, open_with_note,
    open_with_text, open_with_two_notes, set_note_place, touch_device,
};
use crate::app::{View, Workspace};
use crate::delu_graph::ui::Mode;
use gpui::{Entity, TestAppContext, VisualTestContext, px};

#[gpui::test]
fn trash_graph_and_folder_pages_close_back_to_the_note(cx: &mut TestAppContext) {
    let (ws, cx) = open_files(
        cx,
        &[(
            "Project/Alpha".to_owned(),
            long_note().replace("# Parking", "# Alpha"),
        )],
    );
    draw(cx, &ws, (1440., 900.));
    let (note, folder) = ws.read_with(cx, |w, _| {
        let note = w
            .entries
            .iter()
            .find(|e| e.meta.folder.is_none())
            .map(|e| e.id.clone())
            .expect("the note");
        let folder = w
            .entries
            .iter()
            .find(|e| e.meta.folder.is_some())
            .map(|e| e.id.clone())
            .expect("the folder");
        (note, folder)
    });
    cx.update(|window, cx| ws.update(cx, |w, cx| w.open(&note, window, cx)));
    draw(cx, &ws, (1440., 900.));
    set_note_place(&ws, cx, "nobody checks the numbers", 3);
    draw(cx, &ws, (1440., 900.));
    let want = ws.read_with(cx, note_place);
    // a folder is a place in the library, not a view over it: Back leaves it
    let cases: [(&str, &str); 3] = [
        ("trash", "trash-close"),
        ("graph", "graph-close"),
        ("folder", "nav-back"),
    ];
    for (what, probe) in cases {
        ws.update_in(cx, |w, window, cx| match what {
            "trash" => w.show_view(View::Trash, cx),
            "graph" => w.gx_open(Mode::Graph, cx),
            _ => w.open(&folder, window, cx),
        });
        draw(cx, &ws, (1440., 900.));
        let b = cx
            .debug_bounds(probe)
            .unwrap_or_else(|| panic!("the close on {what}"));
        cx.simulate_click(b.center(), gpui::Modifiers::none());
        draw(cx, &ws, (1440., 900.));
        draw(cx, &ws, (1440., 900.));
        assert_eq!(ws.read_with(cx, |w, _| w.view), View::Doc, "{what}");
        assert_eq!(
            ws.read_with(cx, |w, _| w.current.clone()),
            Some(note.clone()),
            "{what}"
        );
        let got = ws.read_with(cx, note_place);
        assert_eq!(got.0, want.0, "the selection, {what}");
        assert_eq!(got.1, want.1, "the scroll, {what}");
        assert!(
            editor_focused(&ws, cx),
            "the caret has the focus after {what}"
        );
    }
}

/// The Move dialog lists the folders as the sidebar does: the library's folder order, and not the folders it hides.
#[gpui::test]
fn the_move_dialog_follows_the_sidebars_folder_order(cx: &mut TestAppContext) {
    let f = |n: &str, t: &str| (n.to_owned(), t.to_owned());
    let files = [
        f("Archive/Old", "# Old\n\nOld.\n"),
        f("Essays/Parking", "# Parking\n\nCars.\n"),
        f("Journal/Today", "# Today\n\nHi.\n"),
        f(".delu/folder-order", "Journal\nEssays\n- Archive\n"),
    ];
    let (ws, cx) = open_files(cx, &files);
    // the saved preference may have the sidebar closed
    ws.update(cx, |w, _| w.sidebar_open = true);
    draw(cx, &ws, (1360., 900.));
    draw(cx, &ws, (1360., 900.));
    let (sidebar, moving): (Vec<String>, Vec<String>) = ws.read_with(cx, |w, _| {
        let sidebar = w
            .sidebar_model
            .rows
            .iter()
            .filter(|r| r.folder)
            .map(|r| r.title.to_string())
            .collect();
        let tree = crate::tree::Tree::new(&w.entries);
        // the dialog opens the library's own folder; its sub-folders are the sidebar's
        let open = w
            .entries
            .iter()
            .filter(|e| e.meta.folder.is_some())
            .map(crate::store::Entry::key)
            .collect();
        let moving = w
            .move_rows(&tree, &open)
            .into_iter()
            .filter(|(e, d)| *d == 1 && e.meta.folder.is_some() && e.note.is_none())
            .map(|(e, _)| e.title.to_string())
            .collect();
        (sidebar, moving)
    });
    let dbg = ws.read_with(cx, |w, _| {
        (
            w.sidebar_model.rows.len(),
            w.shell.order().map(|o| o.to_vec()),
            w.entries
                .iter()
                .map(|e| e.meta.rel.clone())
                .collect::<Vec<_>>(),
        )
    });
    assert_eq!(sidebar, ["Journal", "Essays"], "the sidebar {dbg:?}");
    assert_eq!(moving, sidebar, "the Move dialog");
}

/// PO-FINDINGS 79: after moving the open note from top folder One to Two,
/// the header path line must say Two, not the folder it left.
#[gpui::test]
fn the_header_crumb_follows_a_note_moved_to_another_top_folder(cx: &mut TestAppContext) {
    let f = |n: &str, t: &str| (n.to_owned(), t.to_owned());
    let files = [
        f("One/Note", "# Note\n\nWords here.\n"),
        f("Two/Other", "# Other\n\nText.\n"),
    ];
    let (ws, cx) = open_files(cx, &files);
    draw(cx, &ws, (1360., 900.));
    let note_id = ws
        .read_with(cx, |w, _| {
            w.entries
                .iter()
                .find(|e| e.meta.rel == "One/Note.md")
                .map(|e| e.id.clone())
        })
        .expect("the Note entry");
    ws.update_in(cx, |w, window, cx| w.open(&note_id, window, cx));
    cx.run_until_parked();
    draw(cx, &ws, (1360., 900.));
    let two_id = ws
        .read_with(cx, |w, _| {
            w.entries
                .iter()
                .find(|e| e.meta.rel == "Two" && e.meta.folder.is_some())
                .map(|e| e.id.clone())
        })
        .expect("the Two folder");
    ws.update(cx, |w, cx| {
        w.move_docs(std::slice::from_ref(&note_id), Some(two_id.clone()), cx)
    });
    cx.run_until_parked();
    draw(cx, &ws, (1360., 900.));
    cx.run_until_parked();
    draw(cx, &ws, (1360., 900.));
    let top_title = ws.read_with(cx, |w, _| {
        w.ancestors(&note_id)
            .iter()
            .find(|e| crate::shared_store::top_of_row(&e.id).is_none())
            .map(|e| e.title.clone())
    });
    assert_eq!(
        top_title.as_deref(),
        Some("Two"),
        "the header crumb's folder is where the note now lives"
    );
}

/// The sidebar's open folders are kept by path: a reload opens them again.
#[gpui::test]
fn the_open_folders_come_back_after_a_reload(cx: &mut TestAppContext) {
    let f = |n: &str| (n.to_owned(), "# N\n\nText.\n".to_owned());
    let files = [f("Essays/Parking"), f("Journal/Today"), f("Top")];
    let (ws, cx) = open_files(cx, &files);
    ws.update(cx, |w, _| w.sidebar_open = true);
    draw(cx, &ws, (1360., 900.));
    let essays = |w: &Workspace| {
        w.entries
            .iter()
            .find(|e| e.meta.rel == "Essays" && e.meta.folder.is_some())
            .map(|e| e.id.clone())
            .expect("the Essays folder")
    };
    ws.update(cx, |w, cx| {
        w.expanded.clear();
        let id = essays(w);
        w.expanded.insert(w.store.key(&id));
        cx.notify();
    });
    draw(cx, &ws, (1360., 900.));
    let saved = crate::settings::prefs()
        .open_folders
        .iter()
        .any(|(_, v)| v.iter().any(|r| r == "Essays") && !v.iter().any(|r| r == "Journal"));
    assert!(
        saved,
        "written by path: {:?}",
        crate::settings::prefs().open_folders
    );
    // the reload: nothing open, nothing remembered by the window
    ws.update(cx, |w, cx| {
        w.expanded.clear();
        w.shell.open_seen = None;
        cx.notify();
    });
    draw(cx, &ws, (1360., 900.));
    ws.read_with(cx, |w, _| {
        assert!(
            w.expanded.contains(&w.store.key(&essays(w))),
            "Essays is open again"
        );
        assert!(
            !w.entries
                .iter()
                .any(|e| e.meta.rel == "Journal" && w.expanded.contains(&e.key())),
            "Journal stays shut"
        );
    });
}

/// Files into the open note, undoes, and the file holds the original bytes again; the open editor
/// shows them too and a later save does not put the filing back.
#[cfg(feature = "voice")]
#[gpui::test]
fn undoing_a_filing_into_the_open_note_restores_the_bytes(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1360., 900.));
    ws.update(cx, |w, cx| w.voice_test_card(WORDS, cx));
    let (path, before) = ws.read_with(cx, |w, _| {
        let id = w.current.clone().expect("open");
        let p = w.store.file_path(&w.store.key(&id)).expect("path");
        let b = std::fs::read(&p).expect("read");
        (p, b)
    });
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| {
            let ix = w
                .voice
                .session
                .suggestion()
                .and_then(|s| {
                    s.options
                        .iter()
                        .position(|o| matches!(o.target, delu_voice::Target::Note(_)))
                })
                .expect("the note is offered");
            w.voice_choose(Some(ix), cx);
            w.voice_put_here(window, cx);
        })
    });
    cx.run_until_parked();
    let filed = std::fs::read(&path).expect("read");
    assert_ne!(filed, before, "the words were filed");
    cx.update(|window, cx| ws.update(cx, |w, cx| w.voice_undo(window, cx)));
    cx.run_until_parked();
    assert_eq!(
        std::fs::read(&path).expect("read"),
        before,
        "bytes restored"
    );
    // the editor follows, and saving it keeps the file as it is
    ws.update(cx, |w, cx| {
        let text = w
            .editor
            .as_ref()
            .expect("editor")
            .read(cx)
            .core
            .doc
            .plain_text();
        assert!(!text.contains("quota from each other"), "{text}");
        w.flush(cx);
    });
    cx.run_until_parked();
    assert_eq!(
        std::fs::read(&path).expect("read"),
        before,
        "still restored"
    );
}

/// Filing to Inbox from a note in a subfolder writes the library's Inbox.md (spec 7.6), not a
/// note beside the open one.
#[cfg(feature = "voice")]
#[gpui::test]
fn inbox_is_the_librarys_even_from_a_subfolder(cx: &mut TestAppContext) {
    let (ws, cx, dir) = open_in_subfolder(cx);
    draw(cx, &ws, (1360., 900.));
    ws.update(cx, |w, cx| w.voice_test_card(WORDS, cx));
    ws.update(cx, |w, cx| w.voice_file_inbox(cx));
    cx.run_until_parked();
    let inbox = std::fs::read_to_string(dir.join("Inbox.md")).expect("Inbox.md at the root");
    assert!(inbox.contains("parking quota"), "{inbox}");
    assert!(
        !dir.join("Essays/Inbox.md").exists(),
        "not in the open note's folder"
    );
    // a second filing appends to the same file
    ws.update(cx, |w, cx| {
        w.voice_test_card("Second thought about kerbs.", cx)
    });
    ws.update(cx, |w, cx| w.voice_file_inbox(cx));
    cx.run_until_parked();
    let inbox = std::fs::read_to_string(dir.join("Inbox.md")).expect("read");
    assert!(
        inbox.contains("parking quota") && inbox.contains("kerbs"),
        "{inbox}"
    );
    assert_eq!(
        std::fs::read_dir(dir.join("Essays")).expect("dir").count(),
        1
    );
}

/// Edit the filed paragraph, then Undo: the file keeps the edit and the toast says why
/// ("You edited that paragraph, so I left it."); the filed toast itself lasts the spec's 8 s.
#[cfg(feature = "voice")]
#[gpui::test]
fn undo_after_editing_the_filed_paragraph_leaves_it_and_says_so(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1360., 900.));
    ws.update(cx, |w, cx| w.voice_test_card(WORDS, cx));
    let path = ws.read_with(cx, |w, _| {
        let id = w.current.clone().expect("open");
        w.store.file_path(&w.store.key(&id)).expect("path")
    });
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| {
            let ix = w
                .voice
                .session
                .suggestion()
                .and_then(|s| {
                    s.options
                        .iter()
                        .position(|o| matches!(o.target, delu_voice::Target::Note(_)))
                })
                .expect("the note is offered");
            w.voice_choose(Some(ix), cx);
            w.voice_put_here(window, cx);
        })
    });
    cx.run_until_parked();
    let edited = std::fs::read_to_string(&path).expect("read").replace(
        "parking quota from each other",
        "parking quota from each other, really",
    );
    std::fs::write(&path, &edited).expect("edit");
    cx.update(|window, cx| ws.update(cx, |w, cx| w.voice_undo(window, cx)));
    cx.run_until_parked();
    assert_eq!(
        std::fs::read_to_string(&path).expect("read"),
        edited,
        "the edit stays"
    );
    // the Undo toast outlives the 8 s the spec asks for; a plain one does not
    let with =
        crate::design::Toast::new(crate::ui::ToastKind::Success, "x").action("Undo", |_, _| {});
    assert_eq!(with.life(), 8.);
    let shown = cx.update(|_, cx| crate::design::toast::titles(cx));
    assert!(
        shown
            .iter()
            .any(|t| t == "You edited that paragraph, so I left it."),
        "{shown:?}"
    );
}

/// Back and Forward: the arrows draw at phone, tablet and desktop sizes with and without a
/// history, the history list draws under each, and a full-page view's Back is never greyed.
#[gpui::test]
fn navigation_draws(cx: &mut TestAppContext) {
    use crate::nav_history::{Dir, Place};
    let (ws, cx) = open(cx);
    for s in SIZES {
        // a fresh window: nowhere to go from the default page
        ws.update(cx, |w, cx| w.show_view(View::Default, cx));
        draw(cx, &ws, s);
        for v in [View::Graph, View::Trash, View::Settings, View::Default] {
            ws.update(cx, |w, cx| w.show_view(v, cx));
            draw(cx, &ws, s);
        }
        // Default, Graph, Trash, Settings, Default: Back leads to Settings
        ws.update(cx, |w, cx| {
            assert_eq!(w.nav_dest(Dir::Back), Some(Place::Settings));
            assert_eq!(w.back_name(), "Settings");
            w.nav_menu = Some(Dir::Back);
            cx.notify();
        });
        draw(cx, &ws, s);
        ws.update(cx, |w, cx| {
            w.nav_menu = Some(Dir::Forward);
            cx.notify();
        });
        draw(cx, &ws, s);
        ws.update(cx, |w, cx| {
            w.nav_menu = None;
            cx.notify();
        });
    }
}

/// In Settings, the Graph and Trash Back is never greyed: with nothing before it goes to "Notes".
#[gpui::test]
fn back_is_never_greyed_on_a_full_page(cx: &mut TestAppContext) {
    use crate::nav_history::{Dir, Place};
    let (ws, cx) = open(cx);
    ws.update(cx, |w, cx| {
        w.show_view(View::Settings, cx);
        // Default (first visit) is behind Settings, so drop it: a window that opened on Settings
        w.nav = Default::default();
        w.nav_here(cx);
        assert_eq!(w.nav_dest(Dir::Back), Some(Place::Default));
        assert_eq!(w.back_name(), "Notes");
    });
}

/// QA 54 B: Back is never greyed. On a fresh note (no place before it) it goes to the default
/// page, the library the button names ("Back to Notes"), instead of doing nothing.
#[gpui::test]
fn back_on_a_fresh_note_goes_to_the_library(cx: &mut TestAppContext) {
    use crate::nav_history::{Dir, Place};
    let (ws, cx) = open_with_note(cx);
    ws.update(cx, |w, cx| {
        // a window that opened on the note: one place, nothing behind it
        w.nav = Default::default();
        w.nav_here(cx);
        assert_eq!(w.nav_dest(Dir::Back), Some(Place::Default));
        assert_eq!(w.back_name(), "Notes");
    });
    draw(cx, &ws, (1440., 900.));
    assert!(
        cx.debug_bounds("nav-back").is_some(),
        "Back is drawn (never greyed) on a fresh note"
    );
}

/// Sanity P4: a wikilink chip click opens the linked note (the real mouse path:
/// press remembers the link, release opens it), and Back — the arrow here —
/// returns to the note the chip was in. A repeated Back never goes forward: with
/// nothing behind the first note it lands on the library, as on a fresh note.
#[gpui::test]
fn back_after_a_wikilink_chip_click_returns_on_desktop(cx: &mut TestAppContext) {
    let files = [
        (
            "Parking".to_owned(),
            "# Parking\n\nSee [[Newsletter]].\n".to_owned(),
        ),
        (
            "Newsletter".to_owned(),
            "# Newsletter\n\nWords.\n".to_owned(),
        ),
    ];
    let (ws, cx) = open_files(cx, &files);
    let (parking, newsletter) = ws.read_with(cx, |w, _| {
        let find = |title: &str| {
            w.entries
                .iter()
                .find(|e| e.title == title)
                .map(|e| e.id.clone())
                .expect("the note is listed")
        };
        (find("Parking"), find("Newsletter"))
    });
    // a window that opened on Parking: one place, nothing behind it
    ws.update_in(cx, |w, window, cx| {
        w.open(&parking, window, cx);
        w.nav = Default::default();
        w.nav_here(cx);
    });
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        ws.read_with(cx, |w, _| w.current.clone()),
        Some(parking.clone())
    );
    // the real chip click: down on the chip, up on the chip
    let block = block_with_text(&ws, cx, "Newsletter");
    let at = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .core
            .text_of(block)
            .and_then(|t| t.text.find("Newsletter"))
            .expect("the chip's words")
    });
    let press = caret_point(&ws, cx, block, at + 2) + gpui::point(px(1.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_up(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        ws.read_with(cx, |w, _| w.current.clone()),
        Some(newsletter.clone()),
        "the chip opened the linked note"
    );
    assert_eq!(
        ws.read_with(cx, |w, _| w.back_entry_label()),
        Some("Back to Parking".into()),
        "history names the note the chip was in"
    );
    let back = cx.debug_bounds("nav-back").expect("the Back arrow");
    cx.simulate_click(back.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        ws.read_with(cx, |w, _| w.current.clone()),
        Some(parking.clone()),
        "Back returned to the note the chip was in"
    );
    // a repeated Back never goes forward again: nothing is behind Parking, so
    // it lands on the library (View::Default), not back on Newsletter.
    let back = cx.debug_bounds("nav-back").expect("the Back arrow again");
    cx.simulate_click(back.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    assert_ne!(
        ws.read_with(cx, |w, _| w.current.clone()),
        Some(newsletter.clone()),
        "the second Back went forward to the linked note"
    );
    assert!(
        matches!(
            ws.read_with(cx, |w, _| w.view),
            View::Default | View::Folder
        ),
        "the second Back landed on the library (the default page, drawn as its folder page), view={:?}",
        ws.read_with(cx, |w, _| w.view),
    );
}

/// Sanity P4 (palette leg): with the tour card up — the first-run state the
/// Linux run was in — the palette's "Go back" row names the chip's note and,
/// when chosen, steps history there. It is a deliberate move out of the
/// palette, so the tour layer does not keep it standing on the linked note.
#[gpui::test]
fn palette_go_back_steps_after_a_chip_open_with_the_tour_up(cx: &mut TestAppContext) {
    use crate::delu_palette::{COMMANDS, Row};
    let files = [
        (
            "Parking".to_owned(),
            "# Parking\n\nSee [[Newsletter]].\n".to_owned(),
        ),
        (
            "Newsletter".to_owned(),
            "# Newsletter\n\nWords.\n".to_owned(),
        ),
    ];
    let (ws, cx) = open_files(cx, &files);
    let (parking, newsletter) = ws.read_with(cx, |w, _| {
        let find = |title: &str| {
            w.entries
                .iter()
                .find(|e| e.title == title)
                .map(|e| e.id.clone())
                .expect("the note is listed")
        };
        (find("Parking"), find("Newsletter"))
    });
    // a window that opened on Parking (one place, nothing behind it) with the
    // getting-started flow up, as on first launch
    ws.update_in(cx, |w, window, cx| {
        w.open(&parking, window, cx);
        w.nav = Default::default();
        w.nav_here(cx);
        w.set_pref(|p| p.getting_started_seen = false, cx);
        w.gs_open_at(1, false, cx);
    });
    draw(cx, &ws, (1440., 900.));
    assert!(
        ws.read_with(cx, |w, _| w.getting_started.open),
        "the flow is up before the chip opens its note"
    );
    // the chip's own handler (the mouse routing to the chip is covered by
    // back_after_a_wikilink_chip_click_returns_on_desktop)
    ws.update_in(cx, |w, window, cx| {
        w.open_relative("delu-wiki:Newsletter", window, cx)
    });
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        ws.read_with(cx, |w, _| w.current.clone()),
        Some(newsletter.clone()),
        "the chip opened the linked note"
    );
    assert_eq!(
        ws.read_with(cx, |w, _| w.back_entry_label()),
        Some("Back to Parking".into())
    );
    // the palette's Go back row, chosen with Enter
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| {
            w.open_search(window, cx);
            w.search.update(cx, |f, cx| f.set_text("Go back", cx));
            let ix = w
                .palette_rows(cx)
                .iter()
                .position(|r| matches!(r, Row::Command(c) if COMMANDS[*c].title == "Go back"))
                .expect("Go back is listed");
            w.run_palette_row(ix, window, cx);
        })
    });
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        ws.read_with(cx, |w, _| w.current.clone()),
        Some(parking.clone()),
        "the palette's Go back returned to the note the chip was in"
    );
}

/// Android's system back (spec 6.3 case 5 then 6): a note whose history is empty goes to the
/// library as a step, not a move, so the back stack stays empty and the next press is unhandled
/// and the system leaves the app. The button's `nav_dest` (always Some for Back) must not decide
/// it: that made every press "history", which bounced between the note and the library.
#[gpui::test]
fn android_back_from_a_fresh_note_leaves_after_the_library(cx: &mut TestAppContext) {
    use crate::nav_history::{BackStep, Dir, Place};
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (390., 844.));
    let note = ws.read_with(cx, |w, _| w.current.clone().expect("a note"));
    ws.update_in(cx, |w, window, cx| {
        // a window that opened on the note: one place, nothing behind it
        w.nav = Default::default();
        w.nav_here(cx);
        assert_eq!(w.android_back_step(window, cx), BackStep::Library);
        w.android_back(window, cx);
        assert_eq!(w.view, View::Default);
        assert!(
            w.nav.peek(Dir::Back, |_| true).is_none(),
            "Back added a back entry: the next press would return to the note"
        );
        assert_eq!(
            w.nav.peek(Dir::Forward, |_| true).cloned(),
            Some(Place::Note(w.store.key(&note))),
            "Forward returns to the note it left"
        );
        assert_eq!(w.android_back_step(window, cx), BackStep::Unhandled);
        // From here the press leaves: Android moves the task to the background, so nothing in the
        // app moves (the host test platform has no task to move).
        w.android_back(window, cx);
        assert_eq!(w.view, View::Default);
    });
}

/// Nav audit finding 1: the note sheet is a Back layer. System Back closes it on the same
/// note (history untouched); only the next Back steps. Leaving the note clears it.
#[gpui::test]
fn note_sheet_is_a_back_layer_on_the_phone(cx: &mut TestAppContext) {
    use crate::nav_history::{BackStep, Dir, Place};
    let (ws, cx) = open_with_two_notes(cx);
    draw(cx, &ws, (390., 844.));
    let (first, second) = ws.read_with(cx, |w, _| {
        let first = w.current.clone().expect("a note open");
        let second = w
            .entries
            .iter()
            .find(|e| e.meta.folder.is_none() && e.id != first)
            .map(|e| e.id.clone())
            .expect("a second note");
        (first, second)
    });
    fn mirror_of(
        ws: &Entity<Workspace>,
        cx: &mut VisualTestContext,
    ) -> (Option<Place>, Option<Place>, Option<Place>) {
        ws.read_with(cx, |w, _| {
            (
                w.nav.here().cloned(),
                w.nav.peek(Dir::Back, |_| true).cloned(),
                w.nav.peek(Dir::Forward, |_| true).cloned(),
            )
        })
    }
    cx.update(|window, cx| ws.update(cx, |w, cx| w.open(&second, window, cx)));
    draw(cx, &ws, (390., 844.));
    let mirror = mirror_of(&ws, cx);
    let (on, under) = ws.read_with(cx, |w, _| (w.store.key(&second), w.store.key(&first)));
    assert_eq!(mirror.0, Some(Place::Note(on)));
    assert_eq!(mirror.1, Some(Place::Note(under)));
    cx.update(|window, cx| ws.update(cx, |w, cx| w.open_note_sheet(window, cx)));
    draw(cx, &ws, (390., 844.));
    assert!(
        ws.read_with(cx, |w, _| w.doc_sheet.is_some()),
        "the sheet is open"
    );
    ws.update_in(cx, |w, window, cx| {
        assert_eq!(w.android_back_step(window, cx), BackStep::CloseLayer);
        w.android_back(window, cx);
        assert!(w.doc_sheet.is_none(), "Back closed the sheet");
        assert_eq!(w.view, View::Doc);
        assert_eq!(w.current.as_deref(), Some(second.as_str()));
    });
    assert_eq!(
        mirror_of(&ws, cx),
        mirror,
        "closing the sheet spent history"
    );
    ws.update_in(cx, |w, window, cx| w.android_back(window, cx));
    draw(cx, &ws, (390., 844.));
    assert_eq!(
        ws.read_with(cx, |w, _| w.current.as_deref().map(str::to_owned)),
        Some(first.clone()),
        "the next Back steps to the note behind"
    );
    // Leaving the note's surface clears the sheet with it.
    cx.update(|window, cx| ws.update(cx, |w, cx| w.open_note_sheet(window, cx)));
    draw(cx, &ws, (390., 844.));
    ws.update(cx, |w, cx| w.show_view(View::Settings, cx));
    assert!(
        ws.read_with(cx, |w, _| w.doc_sheet.is_none()),
        "the sheet outlived its note"
    );
}

/// Nav audit finding 7: Back in Focus mode exits Focus on the note, as Esc does on the
/// desktop, instead of stepping history out of the note.
#[gpui::test]
fn focus_back_exits_focus_on_the_phone(cx: &mut TestAppContext) {
    use crate::nav_history::{BackStep, Place};
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (390., 844.));
    let note = ws.read_with(cx, |w, _| w.current.clone().expect("a note"));
    ws.update(cx, |w, cx| w.enter_focus(cx));
    draw(cx, &ws, (390., 844.));
    ws.update_in(cx, |w, window, cx| {
        assert!(w.focus_mode.on(), "Focus is on");
        assert_eq!(w.android_back_step(window, cx), BackStep::CloseLayer);
        w.android_back(window, cx);
        assert!(!w.focus_mode.on(), "Back exited Focus");
        assert_eq!(w.view, View::Doc);
        assert_eq!(w.current.as_deref(), Some(note.as_str()));
        assert_eq!(w.nav.here(), Some(&Place::Note(w.store.key(&note))));
    });
}

/// Nav audit finding 8: the workspace (library) popover is a Back layer; Back closes it
/// in place instead of stepping under it.
#[gpui::test]
fn workspace_popover_is_a_back_layer_on_the_phone(cx: &mut TestAppContext) {
    use crate::nav_history::{BackStep, Dir, Place};
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (390., 844.));
    let note = ws.read_with(cx, |w, _| w.current.clone().expect("a note"));
    ws.update(cx, |w, cx| {
        w.shell.lib_open = true;
        cx.notify();
    });
    ws.update_in(cx, |w, window, cx| {
        assert_eq!(w.android_back_step(window, cx), BackStep::CloseLayer);
        w.android_back(window, cx);
        assert!(!w.shell.lib_open, "Back closed the popover");
        assert_eq!(w.view, View::Doc);
        assert_eq!(w.nav.here(), Some(&Place::Note(w.store.key(&note))));
        assert!(w.nav.peek(Dir::Forward, |_| true).is_none());
    });
}

/// Nav audit finding 2 (host path of the same root): a history step landing on the
/// library (Default) stays there — the no-home frame must not reopen the latest note as
/// a move, which would clear Forward. Forward onto Default included (the web popstate
/// path lands by `target_seq`, the same `visit`).
#[gpui::test]
fn a_step_onto_the_library_keeps_forward(cx: &mut TestAppContext) {
    use crate::nav_history::{Dir, Place};
    let (ws, cx) = open_with_two_notes(cx);
    draw(cx, &ws, (1440., 900.));
    let (a, b) = ws.read_with(cx, |w, _| {
        let a = w.current.clone().expect("a note open");
        let b = w
            .entries
            .iter()
            .find(|e| e.meta.folder.is_none() && e.id != a)
            .map(|e| e.id.clone())
            .expect("a second note");
        (a, b)
    });
    let go = |dir: Dir, ws: &Entity<Workspace>, cx: &mut VisualTestContext| {
        ws.update_in(cx, |w, window, cx| w.go(dir, window, cx));
        draw(cx, ws, (1440., 900.));
    };
    ws.update(cx, |w, _| {
        w.nav = Default::default();
        w.nav.visit(Place::Default);
        w.nav.visit(Place::Note(w.store.key(&a)));
        w.nav.visit(Place::Default);
        w.nav.visit(Place::Note(w.store.key(&b)));
    });
    go(Dir::Back, &ws, cx);
    assert_eq!(
        ws.read_with(cx, |w, _| (w.view, w.nav.here().cloned())),
        // At a wide width the Default entry draws as the default folder's page.
        (View::Folder, Some(Place::Default)),
        "the first Back lands on the library"
    );
    go(Dir::Back, &ws, cx);
    assert_eq!(
        ws.read_with(cx, |w, _| w.current.as_deref().map(str::to_owned)),
        Some(a.clone()),
        "two Backs land on the first note"
    );
    go(Dir::Forward, &ws, cx);
    let mirror = ws.read_with(cx, |w, _| {
        (
            w.view,
            w.nav.here().cloned(),
            w.nav.peek(Dir::Back, |_| true).cloned(),
            w.nav.peek(Dir::Forward, |_| true).cloned(),
        )
    });
    assert_eq!(
        mirror,
        (
            View::Folder,
            Some(Place::Default),
            Some(Place::Note(ws.read_with(cx, |w, _| w.store.key(&a)))),
            Some(Place::Note(ws.read_with(cx, |w, _| w.store.key(&b)))),
        ),
        "Forward onto the library reopened a note over it or spent Forward"
    );
    go(Dir::Forward, &ws, cx);
    assert_eq!(
        ws.read_with(cx, |w, _| (w.view, w.current.clone())),
        (View::Doc, Some(b)),
        "Forward still reaches the note it left"
    );
}

/// Nav audit finding 10: the Keyboard shortcuts drawer closes on Esc, and counts as a
/// Back layer on the phone.
#[gpui::test]
fn shortcuts_drawer_closes_on_esc_and_back(cx: &mut TestAppContext) {
    use crate::nav_history::BackStep;
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1440., 900.));
    ws.update(cx, |w, cx| {
        w.shortcuts = true;
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    cx.simulate_keystrokes("escape");
    draw(cx, &ws, (1440., 900.));
    assert!(
        !ws.read_with(cx, |w, _| w.shortcuts),
        "Esc left the shortcuts drawer open"
    );
    assert_eq!(ws.read_with(cx, |w, _| w.view), View::Doc);
    draw(cx, &ws, (390., 844.));
    ws.update(cx, |w, cx| {
        w.shortcuts = true;
        cx.notify();
    });
    ws.update_in(cx, |w, window, cx| {
        assert_eq!(w.android_back_step(window, cx), BackStep::CloseLayer);
        w.android_back(window, cx);
        assert!(!w.shortcuts, "Back left the shortcuts drawer open");
        assert_eq!(w.view, View::Doc);
    });
}

/// The sidebar builds the rows in view, whatever the library's size, and its model is rebuilt
/// when the library or the unfolded folders change, not by a frame.
#[gpui::test]
fn the_sidebar_builds_the_rows_in_view_and_rebuilds_on_change(cx: &mut TestAppContext) {
    let files: Vec<(String, String)> = (0..400)
        .map(|i| {
            (
                format!("Area/Note {i:03}"),
                format!("# Note {i:03}\n\nA note.\n"),
            )
        })
        .chain((0..60).map(|i| {
            (
                format!("Folder {i:02}/Inside"),
                "# Inside\n\nx\n".to_owned(),
            )
        }))
        .collect();
    let (ws, cx) = open_files(cx, &files);
    // `open_files` opens the entry with the smallest id, and ids hash the (random) library path, so
    // which note that is changes per run: open one in "Area" from a clean tree instead
    ws.update_in(cx, |w, window, cx| {
        w.expanded.clear();
        let id = w
            .entries
            .iter()
            .find(|e| e.title == "Note 000")
            .map(|e| e.id.clone())
            .expect("an Area note");
        w.open(&id, window, cx);
    });
    cx.run_until_parked();
    // the saved preference may have the sidebar closed
    ws.update(cx, |w, _| w.sidebar_open = true);
    draw(cx, &ws, (1360., 900.));
    draw(cx, &ws, (1360., 900.));
    let (rows, built, rebuilds) = ws.read_with(cx, |w, _| {
        (
            w.sidebar_model.rows.len(),
            w.sidebar_model.built.get(),
            w.sidebar_model.rebuilds,
        )
    });
    // the open note unfolds its folder: 60 folders, "Area" and its 400 notes
    assert_eq!(rows, 461, "tree rows");
    // a 900 px window shows at most 900 / 29 rows; the list builds those and a couple more
    assert!(
        built > 0 && built <= 900 / 29 + 2,
        "{built} rows built of {rows}"
    );
    // frames at rest and a Workspace notify rebuild nothing
    for _ in 0..3 {
        draw(cx, &ws, (1360., 900.));
    }
    assert_eq!(ws.read_with(cx, |w, _| w.sidebar_model.rebuilds), rebuilds);
    // folding "Area" rebuilds the rows once
    ws.update(cx, |w, cx| {
        let id = w
            .entries
            .iter()
            .find(|e| e.title == "Area" && e.meta.folder.is_some())
            .map(|e| e.id.clone())
            .expect("the Area folder");
        w.expanded.remove(&w.store.key(&id));
        cx.notify();
    });
    cx.run_until_parked();
    draw(cx, &ws, (1360., 900.));
    let (rows2, built2, rebuilds2) = ws.read_with(cx, |w, _| {
        (
            w.sidebar_model.rows.len(),
            w.sidebar_model.built.get(),
            w.sidebar_model.rebuilds,
        )
    });
    assert_eq!(rows2, rows - 400);
    assert_eq!(rebuilds2, rebuilds + 1);
    assert!(
        built2 > 0 && built2 <= 900 / 29 + 2,
        "{built2} rows built of {rows2}"
    );
}

/// A window over one top-level folder lists that library's notes and folders: the library's own
/// row goes and its contents take its place. (Dropping the depth-1 rows too emptied the whole
/// Notes list of a one-library window.)
#[gpui::test]
fn a_single_library_lists_its_notes(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_two_notes(cx);
    draw(cx, &ws, (1360., 900.));
    ws.read_with(cx, |w, _| {
        let names: Vec<&str> = w
            .sidebar_model
            .rows
            .iter()
            .map(|r| r.title.as_ref())
            .collect();
        assert!(
            names.contains(&"Newsletter") && names.contains(&"Parking"),
            "{names:?}"
        );
        assert!(
            w.sidebar_model
                .rows
                .iter()
                .all(|r| !r.id.starts_with("top:")),
            "the library's own row is not drawn: {names:?}"
        );
    });
}

/// The phone's library draws its notes from a virtual list: a frame builds the rows in view and
/// its overdraw, not the library (the sidebar's model supplies the rows, as for the desktop
/// `uniform_list`; `zed:crates/project_panel/src/project_panel.rs:7784`).
#[gpui::test]
fn the_phone_library_builds_only_the_rows_in_view(cx: &mut TestAppContext) {
    let files: Vec<(String, String)> = (0..200)
        .map(|i| (format!("Note {i}"), format!("# Note {i}\n\nx\n")))
        .collect();
    let (ws, cx) = open_files(cx, &files);
    // The layout has to be the phone's before the view changes: at a wider one the next frame
    // opens the note again (see the refused-file test).
    draw(cx, &ws, (390., 844.));
    ws.update(cx, |w, cx| {
        w.view = View::Default;
        w.mobile.drawer = false;
        w.sidebar_open = false;
        w.sidebar_auto_hidden = false;
        cx.notify();
    });
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    let (rows, items, built, head) = ws.read_with(cx, |w, _| {
        (
            w.sidebar_model.rows.len(),
            w.mobile.library_list.as_ref().map_or(0, |l| l.item_count()),
            w.mobile.library_built.get(),
            // Today, Inbox, Pinned, Graph and the label: fixed rows, never expanding.
            5,
        )
    });
    assert!(rows >= 200, "{rows} rows");
    assert_eq!(
        items,
        rows + head,
        "the tree plus the fixed quick rows (Today, Inbox, Pinned, Graph) and the label"
    );
    assert!(
        built > 0 && built < 80,
        "{built} rows built of {items}: the list built the library"
    );
    println!("phone library: {items} items, {built} rows built in a frame");
}

/// A block's visual rows are built once and reused: a frame with nothing changed (a scroll, a
/// blink) does not walk every line of every visible block again; a width change does.
#[gpui::test]
fn an_unchanged_frame_reuses_the_blocks_rows(cx: &mut TestAppContext) {
    let text: String = (0..24)
        .map(|i| {
            format!(
                "Paragraph {i} with enough words to wrap at least once when the page is narrower than the window.\n\n"
            )
        })
        .collect();
    let (ws, cx) = open_with_text(cx, &text);
    draw(cx, &ws, (1280., 800.));
    draw(cx, &ws, (1280., 800.));
    let ed = ws
        .read_with(cx, |w, _| w.editor.clone())
        .expect("a note is open");
    let counters = |cx: &mut VisualTestContext| {
        ed.read_with(cx, |e, _| {
            let c = e.cache.borrow();
            (c.rows_built(), c.rows_reused())
        })
    };
    let (built, _) = counters(cx);
    assert!(built > 0, "the first frames built rows");
    // A frame is evidence only when the page had nothing to change. A frame with nothing changed
    // reuses the rows the block already has; in isolation every one does (14 rows, and 21 with
    // the editor invalidated by hand). The layout key includes the theme generation, which covers
    // theme, font and zoom changes, and those are process-wide: another test running in parallel
    // applies its own look (`settings::apply` on every setup), so one of our frames legitimately
    // shapes the blocks again. That frame is not evidence; the next one at the new look is. So a
    // frame counts only when the generation held still across it and across the frame before it,
    // a still frame that builds rows is a real miss, and 256 frames without one is a failure.
    let mut settled: Option<u64> = None;
    let mut again = built;
    let mut reused = 0;
    let mut frames = 0;
    let mut still_frames = 0;
    for _ in 0..256 {
        let look = crate::themes::generation();
        let before = counters(cx);
        draw(cx, &ws, (1280., 800.));
        let after = counters(cx);
        let held = crate::themes::generation();
        let still = held == look;
        let evidence = still && settled == Some(look);
        settled = still.then_some(look);
        frames += 1;
        again = after.0;
        if !evidence {
            still_frames += usize::from(still);
            continue;
        }
        assert_eq!(
            after.0, before.0,
            "an unchanged frame built rows again (frame {frames})"
        );
        reused = after.1 - before.1;
        break;
    }
    assert!(
        reused > 0,
        "{frames} frames ({still_frames} at a still look) reused no block's rows: {built} built, \
         {again} after"
    );
    draw(cx, &ws, (1000., 800.));
    let narrower = counters(cx).0;
    assert!(
        narrower > again,
        "a narrower page wraps again, so its rows are built again"
    );
    println!(
        "rows built: first frame {built}, unchanged frame {again} ({reused} blocks reused after {frames} frame(s)), narrower page {narrower}"
    );
}

/// The Delu sidebar's Rename opens an inline field in the row: typing and Enter rename the note,
/// Esc leaves the name as it was (QA 25, 29: the row menu's Rename did nothing).
#[gpui::test]
fn the_sidebar_rename_edits_the_row_in_place(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_two_notes(cx);
    ws.update(cx, |w, _| w.sidebar_open = true);
    draw(cx, &ws, (1360., 900.));
    let id = ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .find(|e| e.title == "Newsletter")
            .map(|e| e.id.clone())
            .expect("the note")
    });
    let title = |ws: &Entity<Workspace>, cx: &mut VisualTestContext, id: &str| {
        ws.read_with(cx, |w, _| {
            w.entries
                .iter()
                .find(|e| e.id == id)
                .map(|e| e.title.clone())
        })
    };
    // Esc: the field closes and the name stays
    cx.update(|window, cx| ws.update(cx, |w, cx| w.start_rename(&id, window, cx)));
    draw(cx, &ws, (1360., 900.));
    assert!(
        ws.read_with(cx, |w, _| w.rename.is_some()),
        "the field opens"
    );
    let focused = cx.update(|window, cx| {
        ws.read(cx)
            .rename
            .as_ref()
            .is_some_and(|r| r.field.read(cx).is_focused(window))
    });
    assert!(focused, "the rename field takes the keys");
    cx.simulate_input("Scratch");
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(ws.read_with(cx, |w, _| w.rename.is_none()), "Esc closes it");
    assert_eq!(title(&ws, cx, &id).as_deref(), Some("Newsletter"));
    // Enter: the note takes the new name
    cx.update(|window, cx| ws.update(cx, |w, cx| w.start_rename(&id, window, cx)));
    draw(cx, &ws, (1360., 900.));
    cx.simulate_input("Gamma");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    draw(cx, &ws, (1360., 900.));
    assert!(
        ws.read_with(cx, |w, _| w.rename.is_none()),
        "Enter closes it"
    );
    assert_eq!(title(&ws, cx, &id).as_deref(), Some("Gamma"));
}

/// The ⋯ menu's Note… opens one sheet on Details (the old 文档信息), its tabs switch
/// (Properties lists the front matter, read-only), and Esc closes it at both widths
/// without previewing anything (QA 29, ux-simplify slice 5).
#[gpui::test]
fn the_note_sheet_opens_on_details_switches_tabs_and_esc_closes(cx: &mut TestAppContext) {
    use crate::note_sheet::NoteTab;
    let (ws, cx) = open_with_text(
        cx,
        "---\ntitle: Parking\nstatus: draft\ntags: [cities]\n---\n\n# Parking\n\nBody.\n",
    );
    for (w, h) in [(1440., 900.), (390., 844.)] {
        cx.update(|window, cx| ws.update(cx, |w, cx| w.open_note_sheet(window, cx)));
        draw(cx, &ws, (w, h));
        draw(cx, &ws, (w, h));
        assert_eq!(
            ws.read_with(cx, |w, _| w.doc_sheet.as_ref().map(|s| s.tab)),
            Some(NoteTab::Details),
            "{w}: the sheet opens on Details"
        );
        assert!(
            cx.debug_bounds("note-sheet").is_some(),
            "{w}: the sheet is drawn"
        );
        assert!(
            cx.debug_bounds("note-sheet-mask").is_some(),
            "{w}: the scrim is drawn"
        );
        let (words, props) = ws
            .read_with(cx, |w, _| {
                w.doc_sheet
                    .as_ref()
                    .map(|s| (s.info.words, s.props.clone()))
            })
            .expect("the sheet is open");
        assert!(words > 0, "{w}: Details counts the words");
        assert!(
            props.contains(&("status".to_owned(), "draft".to_owned())),
            "{w}: {props:?}"
        );
        assert!(
            props.contains(&("tags".to_owned(), "cities".to_owned())),
            "{w}: {props:?}"
        );
        if w == 390. {
            // Compact stacks the Location card: the path wraps on full-width lines
            // inside the card instead of ellipsising beside the button.
            assert_inside(cx, "note-sheet-location", "note-sheet-path");
            let path = cx
                .debug_bounds("note-sheet-path")
                .expect("the Location path");
            assert!(
                path.size.height > px(21.),
                "390: the Location path wraps instead of ellipsising: {path:?}"
            );
        }
        for (probe, want) in [
            ("note-tab-properties", NoteTab::Properties),
            ("note-tab-history", NoteTab::History),
            ("note-tab-details", NoteTab::Details),
        ] {
            let b = cx
                .debug_bounds(probe)
                .unwrap_or_else(|| panic!("{w}: {probe}"));
            cx.simulate_click(b.center(), gpui::Modifiers::none());
            draw(cx, &ws, (w, h));
            assert_eq!(
                ws.read_with(cx, |w, _| w.doc_sheet.as_ref().map(|s| s.tab)),
                Some(want),
                "{w}: {probe} switches the tab"
            );
        }
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert!(
            ws.read_with(cx, |w, _| w.doc_sheet.is_none()),
            "{w}: Esc closes the sheet"
        );
        assert!(
            ws.read_with(cx, |w, _| w.preview.is_none() && w.history.is_none()),
            "{w}: Esc previews nothing"
        );
    }
}

/// Picking a version in the sheet's History tab closes the sheet and previews that
/// version through the existing history drawer flow (ux-simplify slice 5).
#[gpui::test]
fn picking_a_version_in_the_note_sheet_previews_it_and_closes_the_sheet(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, "# Parking\n\nFirst marker alpha.\n");
    let id = ws
        .read_with(cx, |w, _| w.current.clone())
        .expect("the note is open");
    draw(cx, &ws, (1440., 900.));
    ws.update(cx, |w, _| {
        assert!(
            w.store
                .save_version_now(&w.store.key(&id))
                .expect("the first version saves"),
            "the first version is written"
        );
    });
    cx.simulate_input(" beta");
    cx.run_until_parked();
    ws.update(cx, |w, cx| {
        w.flush(cx);
    });
    ws.update(cx, |w, _| {
        assert!(
            w.store
                .save_version_now(&w.store.key(&id))
                .expect("the second version saves"),
            "the edited text is a second version"
        );
    });
    let versions = ws.read_with(cx, |w, _| w.store.versions(&w.store.key(&id)));
    assert_eq!(versions.len(), 2, "two versions are kept: {versions:?}");
    let older = versions[1].name.clone();
    cx.update(|window, cx| ws.update(cx, |w, cx| w.open_note_sheet(window, cx)));
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        ws.read_with(cx, |w, _| w.doc_sheet.as_ref().map(|s| s.versions.len())),
        Some(2),
        "the History snapshot lists both versions"
    );
    let tab = cx
        .debug_bounds("note-tab-history")
        .expect("the History tab");
    cx.simulate_click(tab.center(), gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    let row = cx
        .debug_bounds("note-version-1")
        .expect("the older version's row");
    cx.simulate_click(row.center(), gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    assert!(
        ws.read_with(cx, |w, _| w.doc_sheet.is_none()),
        "the pick closes the sheet"
    );
    assert_eq!(
        ws.read_with(cx, |w, _| w.preview.as_ref().map(|p| p.name.clone())),
        Some(older.clone()),
        "the picked version is previewed"
    );
    assert_eq!(
        ws.read_with(cx, |w, _| {
            w.history.as_ref().and_then(|h| h.selected.clone())
        }),
        Some(older),
        "the history drawer has it selected"
    );
    let shown = ws.read_with(cx, |w, cx| {
        let ed = w.editor.clone().expect("the note is open");
        crate::docinfo::doc_text(&ed.read(cx).core.doc)
    });
    assert!(
        shown.contains("First marker alpha"),
        "the page shows the picked version: {shown:?}"
    );
}

/// At phone width the preview banner stacks and the history drawer starts below
/// it, so Restore this version stays reachable and works (the wide banner's
/// DRAWER_W reserve squeezed it under the drawer at 390dp).
#[gpui::test]
fn restore_this_version_is_reachable_at_phone_width(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, "# Parking\n\nFirst marker alpha.\n");
    let id = ws
        .read_with(cx, |w, _| w.current.clone())
        .expect("the note is open");
    draw(cx, &ws, (390., 844.));
    ws.update(cx, |w, _| {
        assert!(
            w.store
                .save_version_now(&w.store.key(&id))
                .expect("the first version saves"),
            "the first version is written"
        );
    });
    cx.simulate_input(" beta");
    cx.run_until_parked();
    ws.update(cx, |w, cx| {
        w.flush(cx);
    });
    ws.update(cx, |w, _| {
        assert!(
            w.store
                .save_version_now(&w.store.key(&id))
                .expect("the second version saves"),
            "the edited text is a second version"
        );
    });
    let versions = ws.read_with(cx, |w, _| w.store.versions(&w.store.key(&id)));
    assert_eq!(versions.len(), 2, "two versions are kept: {versions:?}");
    let older = versions[1].name.clone();
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| {
            w.open_history(&id, window, cx);
            w.preview_version(&older, window, cx);
        })
    });
    draw(cx, &ws, (390., 844.));
    let restore = cx
        .debug_bounds("history-restore")
        .expect("Restore this version");
    let drawer = cx
        .debug_bounds("history-drawer")
        .expect("the history drawer");
    assert!(
        restore.bottom() <= drawer.top(),
        "390: Restore clears the drawer instead of drawing under it: {restore:?} vs {drawer:?}"
    );
    cx.simulate_click(restore.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    draw(cx, &ws, (390., 844.));
    assert!(
        ws.read_with(cx, |w, _| w.preview.is_none()),
        "the restore leaves the preview"
    );
    let shown = ws.read_with(cx, |w, cx| {
        let ed = w.editor.clone().expect("the note is open");
        crate::docinfo::doc_text(&ed.read(cx).core.doc)
    });
    assert!(
        shown.contains("First marker alpha") && !shown.contains("beta"),
        "the older version is live again: {shown:?}"
    );
}

/// Restore after a failed flush keeps the unsaved tail in 版本历史 (A07-02): the
/// flush at open fails (here the library folder is read-only, so the save's
/// write cannot land), the failure clears, and restoring the older version
/// must not drop what was typed since the last good save.
#[cfg(unix)]
#[gpui::test]
fn restore_keeps_the_unsaved_tail_when_the_open_flush_failed(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, "# Parking\n\nFirst marker alpha.\n");
    let id = ws
        .read_with(cx, |w, _| w.current.clone())
        .expect("the note is open");
    let path = ws.read_with(cx, |w, _| {
        w.store
            .file_path(&w.store.key(&id))
            .expect("the note's file")
    });
    ws.update(cx, |w, _| {
        assert!(
            w.store
                .save_version_now(&w.store.key(&id))
                .expect("the first version saves"),
            "the first version is written"
        );
    });
    // Land a first tail by an explicit flush (left to itself the autosave timer
    // would race the steps below), and keep the saved bytes as the baseline.
    cx.simulate_input(" firsttail");
    cx.run_until_parked();
    assert!(ws.update(cx, |w, cx| w.flush(cx)), "the first tail saves");
    let baseline = std::fs::read(&path).expect("the saved note");
    ws.update(cx, |w, _| {
        assert!(
            w.store
                .save_version_now(&w.store.key(&id))
                .expect("the saved version saves"),
            "the first-tail text is a version"
        );
    });
    // Type the real tail; no parked run, so no autosave can land it.
    cx.simulate_input(" unsavedtail");
    ws.read_with(cx, |w, _| assert!(w.unsaved, "the tail is unsaved"));
    // A read-only library folder makes the flush at open_history fail: its
    // write cannot land, transiently (a full disk fails the same way).
    let dir = path.parent().expect("the note's folder").to_path_buf();
    let mut guard = PermGuard::new();
    guard.freeze(&dir, 0o555);
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| w.open_history(&id, window, cx));
    });
    ws.read_with(cx, |w, _| {
        assert!(w.unsaved, "the failed flush left the tail unsaved");
        assert!(w.history.is_some(), "the drawer still opened");
    });
    // The failure clears (the folder is writable again, with the saved
    // baseline bytes in place); restoring succeeds, and the tail must
    // survive as a kept version.
    guard.thaw();
    std::fs::write(&path, &baseline).expect("baseline restored");
    ws.update_in(cx, |w, window, cx| w.restore_selected(window, cx));
    cx.run_until_parked();
    ws.read_with(cx, |w, cx| {
        let shown =
            crate::docinfo::doc_text(&w.editor.as_ref().expect("the note").read(cx).core.doc);
        assert!(
            shown.contains("firsttail") && !shown.contains("unsavedtail"),
            "the restored version is live: {shown:?}"
        );
        let kept = w.store.versions(&w.store.key(&id)).iter().any(|v| {
            w.store
                .version_document(&w.store.key(&id), &v.name)
                .is_ok_and(|d| d.plain_text().contains("unsavedtail"))
        });
        assert!(kept, "the unsaved tail is in version history");
    });
}

/// The open note's title and words.
fn note_words(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> String {
    ws.read_with(cx, |w, cx| {
        crate::docinfo::doc_text(&w.editor.as_ref().expect("the note").read(cx).core.doc)
    })
}

/// Restore this version, from History, of the oldest version kept.
fn restore_oldest(ws: &Entity<Workspace>, cx: &mut VisualTestContext) {
    let id = ws.read_with(cx, |w, _| w.current.clone().expect("the note is open"));
    ws.update_in(cx, |w, window, cx| {
        w.open_history(&id, window, cx);
        let oldest = w
            .store
            .versions(&w.store.key(&id))
            .pop()
            .expect("a version")
            .name;
        w.preview_version(&oldest, window, cx);
        w.restore_selected(window, cx);
    });
    cx.run_until_parked();
}

/// A note with "First." kept as a version and "More." typed after it.
fn note_with_a_version(cx: &mut TestAppContext) -> (Entity<Workspace>, &mut VisualTestContext) {
    let (ws, cx) = open_with_text(cx, "# Parking\n\nFirst.\n");
    ws.update(cx, |w, _| {
        let id = w.current.clone().expect("the note is open");
        assert!(
            w.store
                .save_version_now(&w.store.key(&id))
                .expect("a version")
        );
    });
    cx.simulate_input(" More.");
    cx.run_until_parked();
    assert!(ws.update(cx, |w, cx| w.flush(cx)), "the edit saves");
    (ws, cx)
}

/// Restore this version is an edit: ⌘Z and the message's Undo take it back. A
/// save leaves the message up.
#[gpui::test]
fn a_restore_is_taken_back_by_cmd_z_and_by_its_message(cx: &mut TestAppContext) {
    let (ws, cx) = note_with_a_version(cx);
    let before = note_words(&ws, cx);
    restore_oldest(&ws, cx);
    assert!(!note_words(&ws, cx).contains("More."), "restored");
    cx.simulate_keystrokes("cmd-z");
    cx.run_until_parked();
    assert_eq!(note_words(&ws, cx), before, "⌘Z took it back");

    restore_oldest(&ws, cx);
    assert!(ws.update(cx, |w, cx| w.flush(cx)));
    cx.run_until_parked();
    assert!(
        cx.update(|window, cx| crate::design::toast::click_action(window, cx, "Undo")),
        "the message still offers Undo after a save"
    );
    cx.run_until_parked();
    assert_eq!(note_words(&ws, cx), before, "Undo took it back");
}

/// Typing on after a restore takes the message away, so its Undo cannot take
/// the typing. ⌘Z still walks back the typing, then the restore.
#[gpui::test]
fn typing_after_a_restore_takes_its_message_away(cx: &mut TestAppContext) {
    let (ws, cx) = note_with_a_version(cx);
    let before = note_words(&ws, cx);
    restore_oldest(&ws, cx);
    let restored = note_words(&ws, cx);
    cx.simulate_input(" Typed.");
    cx.run_until_parked();
    assert!(
        !cx.update(|window, cx| crate::design::toast::click_action(window, cx, "Undo")),
        "no Undo left to press"
    );
    assert!(note_words(&ws, cx).contains("Typed."));
    cx.simulate_keystrokes("cmd-z");
    cx.run_until_parked();
    assert_eq!(note_words(&ws, cx), restored);
    cx.simulate_keystrokes("cmd-z");
    cx.run_until_parked();
    assert_eq!(note_words(&ws, cx), before);
}

/// Beside the drawer the version bar ends where the drawer begins, and every
/// button stays inside it, the main one in full.
#[gpui::test]
fn the_version_bar_ends_where_the_drawer_begins(cx: &mut TestAppContext) {
    let (ws, cx) = note_with_a_version(cx);
    let id = ws.read_with(cx, |w, _| w.current.clone().expect("the note is open"));
    ws.update_in(cx, |w, window, cx| w.open_history(&id, window, cx));
    for size in [(1024., 800.), (1280., 800.), (1352., 800.), (1920., 1080.)] {
        draw(cx, &ws, size);
        let drawer = cx.debug_bounds("history-drawer").expect("the drawer");
        let bar = cx.debug_bounds("history-banner").expect("the bar");
        assert!(bar.right() <= drawer.left(), "{size:?}: {bar:?} {drawer:?}");
        for button in ["history-pick", "history-restore"] {
            assert_inside(cx, "history-banner", button);
        }
    }
}

/// A note that fits on the page whole opens at its top whatever place was
/// remembered; one that does not fit opens at that place.
#[gpui::test]
fn a_note_that_fits_opens_at_its_top(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, "# Parking\n\nFirst.\n");
    // The place is applied as the rows are rebuilt, which a new height does.
    let mut reopened_in = |height: f32| {
        ws.update(cx, |w, cx| {
            let editor = w.editor.clone().expect("the note");
            editor.update(cx, |e, cx| {
                e.restore_top = Some((1, 0.));
                cx.notify();
            });
        });
        draw(cx, &ws, (1280., height));
        draw(cx, &ws, (1280., height));
        ws.read_with(cx, |w, cx| {
            w.editor.as_ref().expect("the note").read(cx).scroll_top()
        })
    };
    assert_eq!(reopened_in(150.), Some((1, 0.)), "too tall for the page");
    assert_eq!(reopened_in(800.), None, "it fits");
}

/// Removing the top-level folder from the sidebar (A16-09): the folder leaves
/// the store and the rows, its files stay on disk untouched, and the window
/// that asked is left on the library list, not on a note from the folder.
#[gpui::test]
fn removing_a_folder_from_the_sidebar_keeps_its_files(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    let (key, file) = ws.read_with(cx, |w, _| {
        let key = w
            .store
            .top_folders()
            .into_iter()
            .next()
            .map(|(k, _, _, _)| k)
            .expect("one top-level folder");
        let id = w.current.clone().expect("a note is open");
        let file = w
            .store
            .file_path(&w.store.key(&id))
            .expect("the open note's file");
        (key, file)
    });
    let before = std::fs::read(&file).expect("the note on disk");
    ws.update_in(cx, |w, window, cx| w.remove_folder(&key, window, cx));
    cx.run_until_parked();
    ws.read_with(cx, |w, _| {
        assert!(
            w.store.top_folders().is_empty(),
            "the folder left the shared store"
        );
        assert!(
            w.entries.iter().all(|e| e.top != key),
            "no row is from the removed folder"
        );
        assert!(w.current.is_none(), "its open note closed with it");
    });
    assert_eq!(
        std::fs::read(&file).expect("still on disk"),
        before,
        "its files stay as they are"
    );
}

/// "#" in the palette lists the library's tags with counts, not one note (QA 29).
#[gpui::test]
fn a_hash_in_the_palette_lists_the_tags(cx: &mut TestAppContext) {
    use crate::delu_palette::Row;
    let (ws, cx) = open_files(
        cx,
        &[
            (
                "One".to_owned(),
                "---\ntags: [cities, housing]\n---\n# One\n\nx\n".to_owned(),
            ),
            (
                "Two".to_owned(),
                "# Two\n\nAbout #cities and more.\n".to_owned(),
            ),
            ("Three".to_owned(), "# Three\n\nNo tags.\n".to_owned()),
        ],
    );
    let (tags, rows) = cx.update(|_, cx| {
        ws.update(cx, |w, cx| {
            w.search.update(cx, |f, cx| f.set_text("#", cx));
            (w.palette_tags(), w.palette_rows(cx))
        })
    });
    assert_eq!(
        tags.counts,
        [("cities".to_owned(), 2), ("housing".to_owned(), 1)]
    );
    assert!(
        rows.iter().all(|r| matches!(r, Row::Tag(_))),
        "{} rows",
        rows.len()
    );
    assert_eq!(rows.len(), 2);
    // "#hou" narrows the tags and lists the notes under them
    let rows = cx.update(|_, cx| {
        ws.update(cx, |w, cx| {
            w.search.update(cx, |f, cx| f.set_text("#hou", cx));
            w.palette_rows(cx)
        })
    });
    assert!(matches!(rows[0], Row::Tag(1)));
    assert!(rows.iter().skip(1).all(|r| matches!(r, Row::Note(_))) && rows.len() == 2);
}

/// A library row shows "+" (folders) and "…" on hover, and each opens its menu (QA 42).
#[gpui::test]
fn a_sidebar_folder_row_has_a_plus_and_a_more_button(cx: &mut TestAppContext) {
    let (ws, cx, _dir) = open_in_subfolder(cx);
    ws.update(cx, |w, cx| {
        w.sidebar_open = true;
        w.sidebar_auto_hidden = false;
        cx.notify();
    });
    for _ in 0..3 {
        draw(cx, &ws, (1360., 900.));
    }
    let essays = ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .find(|e| e.meta.folder.as_deref() == Some("Essays"))
            .map(|e| e.id.clone())
            .expect("the Essays folder")
    });
    let at = |cx: &mut VisualTestContext, slot: String| {
        ws.read_with(cx, |w, _| w.more_bounds.borrow().get(&slot).copied())
            .unwrap_or_else(|| panic!("{slot} was not drawn"))
            .center()
    };
    let click = |cx: &mut VisualTestContext, p| {
        let m = gpui::Modifiers::none();
        cx.simulate_mouse_move(p, None, m);
        cx.simulate_mouse_down(p, gpui::MouseButton::Left, m);
        cx.simulate_mouse_up(p, gpui::MouseButton::Left, m);
        cx.run_until_parked();
    };
    let p = at(cx, format!("add-doc-{essays}"));
    click(cx, p);
    assert!(
        ws.read_with(cx, |w, _| w.create_menu.is_some()),
        "the + opens the New menu"
    );
    draw(cx, &ws, (1360., 900.));
    let p = at(cx, format!("doc-{essays}"));
    click(cx, p);
    assert!(
        ws.read_with(cx, |w, _| w
            .row_menu
            .as_ref()
            .is_some_and(|m| m.id == essays)),
        "the … opens the row's menu"
    );
}

/// A deleted note leaves no chip or status words in the empty pane (QA 42).
#[gpui::test]
fn an_empty_pane_keeps_no_chip_of_the_deleted_note(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1360., 900.));
    cx.run_until_parked();
    assert!(ws.read_with(cx, |w, cx| w.reader.path.is_some()
        && w.gx_chip(cx).is_some()));
    for slot in ["status-saved", "status-words", "status-format"] {
        assert!(cx.debug_bounds(slot).is_some(), "{slot} with a note open");
    }
    ws.update(cx, |w, cx| {
        w.current = None;
        w.editor = None;
        cx.notify();
    });
    draw(cx, &ws, (1360., 900.));
    assert!(ws.read_with(cx, |w, cx| w.gx_chip(cx).is_none()), "no chip");
    // QA 45 item 5: no dangling "saved", "0 words" or "Markdown" with no note open
    for slot in ["status-saved", "status-words", "status-format"] {
        assert!(cx.debug_bounds(slot).is_none(), "{slot} after the delete");
    }
}

/// A folder crumb opens that folder's page (QA 36): the library's own crumb and each folder's.
#[gpui::test]
fn a_folder_crumb_opens_the_folders_page(cx: &mut TestAppContext) {
    let (ws, cx, _dir) = open_in_subfolder(cx);
    draw(cx, &ws, (1360., 900.));
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| {
            let top = w
                .entries
                .iter()
                .find(|e| crate::shared_store::top_of_row(&e.id).is_some())
                .map(|e| e.id.clone())
                .expect("the library's row");
            let essays = w
                .entries
                .iter()
                .find(|e| e.meta.folder.as_deref() == Some("Essays"))
                .map(|e| e.id.clone())
                .expect("the Essays folder");
            for id in [essays, top] {
                w.open(&id, window, cx);
                assert!(w.current.is_none(), "a folder page, not a note");
                assert_eq!(w.folder_current.as_deref(), Some(id.as_str()));
            }
        })
    });
}

/// The top bar's folder crumb is a button: a press opens that folder's page (QA 42).
#[gpui::test]
fn clicking_the_top_bars_folder_crumb_opens_the_folder(cx: &mut TestAppContext) {
    let (ws, cx, _dir) = open_in_subfolder(cx);
    draw(cx, &ws, (1360., 900.));
    draw(cx, &ws, (1360., 900.));
    let essays = ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .find(|e| e.meta.folder.as_deref() == Some("Essays"))
            .map(|e| e.id.clone())
            .expect("the Essays folder")
    });
    let at = cx
        .debug_bounds("top-bar-crumb")
        .expect("the folder crumb is drawn")
        .center();
    let m = gpui::Modifiers::none();
    cx.simulate_mouse_move(at, None, m);
    cx.simulate_mouse_down(at, gpui::MouseButton::Left, m);
    cx.simulate_mouse_up(at, gpui::MouseButton::Left, m);
    cx.run_until_parked();
    ws.read_with(cx, |w, _| {
        assert!(w.current.is_none(), "a folder page, not a note");
        assert_eq!(w.folder_current.as_deref(), Some(essays.as_str()));
    });
}

/// QA 45/46: at phone widths the folder page's breadcrumb must keep the current folder's
/// name on screen — ellipsized into the room left, never squeezed to nothing behind the
/// folded "…" and the header actions.
#[gpui::test]
fn the_folder_crumb_title_keeps_room_at_phone_widths(cx: &mut TestAppContext) {
    let files = [
        (
            "Essays/Untitled folder/Deep note".to_owned(),
            "# Deep note\n\nWords.\n".to_owned(),
        ),
        (
            "Essays/Top note".to_owned(),
            "# Top note\n\nWords.\n".to_owned(),
        ),
    ];
    let (ws, cx) = open_files(cx, &files);
    let sub = ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .find(|e| e.meta.folder.is_some() && e.title == "Untitled folder")
            .map(|e| e.id.clone())
            .expect("the subfolder")
    });
    ws.update_in(cx, |w, window, cx| {
        w.open_folder(&w.store.key(&sub), window, cx);
    });
    // The macOS test host reserves the traffic-light inset (92px) that the web build
    // does not, so these widths understate a phone's room; the regression guarded is
    // the collapse to padding-only (8px) where the name was invisible.
    for (width, min) in [(360., 24.), (390., 40.)] {
        draw(cx, &ws, (width, 800.));
        draw(cx, &ws, (width, 800.));
        let w = cx
            .debug_bounds("folder-crumb-title")
            .map_or(0., |b| f32::from(b.size.width));
        assert!(w >= min, "crumb title width {w} at {width}");
    }
}

/// QA 47 item 7: deleting the open note left its crumb, `saved`, `0 words` and `Markdown` in the
/// bar and the status bar (and the editor gone): the window was between notes. A neighbour opens
/// and the bars are its own.
#[gpui::test]
fn deleting_the_open_note_opens_a_neighbour_without_leftovers(cx: &mut TestAppContext) {
    let files = [
        (
            "Umbrella".to_owned(),
            "# Umbrella\n\nOne two three.\n".to_owned(),
        ),
        ("Two".to_owned(), "# Two\n\nTwo.\n".to_owned()),
        ("Three".to_owned(), "# Three\n\nThree.\n".to_owned()),
    ];
    let (ws, cx) = open_files(cx, &files);
    draw(cx, &ws, (1360., 900.));
    let id = ws.read_with(cx, |w, _| w.current.clone().expect("a note is open"));
    ws.update_in(cx, |w, window, cx| {
        w.delete_rows(&[w.store.key(&id)], window, cx)
    });
    cx.run_until_parked();
    draw(cx, &ws, (1360., 900.));
    let (now, editor, in_entries) = ws.read_with(cx, |w, _| {
        (
            w.current.clone(),
            w.editor.is_some(),
            w.current
                .as_ref()
                .is_some_and(|c| w.entries.iter().any(|e| &e.id == c)),
        )
    });
    assert!(editor, "a note is open after the delete");
    assert!(
        now.as_deref() != Some(id.as_str()) && in_entries,
        "the neighbour is open, not the deleted id: {now:?}"
    );
    for slot in ["status-saved", "status-words", "status-format"] {
        assert!(cx.debug_bounds(slot).is_some(), "{slot} with the neighbour");
    }
    assert!(
        cx.debug_bounds("top-bar-title").is_some(),
        "the neighbour's title is drawn"
    );
    let title_w = cx
        .debug_bounds("top-bar-title")
        .map_or(0., |b| f32::from(b.size.width));
    assert!(title_w > 10., "not an empty title: {title_w}");
}

/// QA 47 item 8: a root note's Trash row said it would go back to "My documents" instead of the
/// library's own name. The row reads the live parent when there is one, else the library.
#[gpui::test]
fn a_root_notes_trash_row_names_the_library(cx: &mut TestAppContext) {
    let files = [
        ("Umbrella".to_owned(), "# Umbrella\n\nOne.\n".to_owned()),
        ("Two".to_owned(), "# Two\n\nTwo.\n".to_owned()),
    ];
    let (ws, cx) = open_files(cx, &files);
    let (id, library) = ws.read_with(cx, |w, _| {
        (
            w.current.clone().expect("a note is open"),
            w.front_top_name(),
        )
    });
    assert!(
        !library.is_empty() && library != "My documents",
        "the library has a name of its own: {library:?}"
    );
    ws.update_in(cx, |w, window, cx| {
        w.delete_rows(&[w.store.key(&id)], window, cx)
    });
    // The row goes at once; the Trash list is read back after the store's file task has moved the
    // file and synced the move. Wait for the list itself, not a count of parked passes or a wall
    // clock: a loaded disk takes as long as it takes, and this list is not a timeout. The bound
    // only keeps a broken delete from hanging the suite, and its failure says which gate held it.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        cx.run_until_parked();
        if ws.read_with(cx, |w, _| w.trash.iter().any(|t| t.id == id)) {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the note is in the Trash within 30 s: listed={}, trash={}, file task busy={}, \
             history busy={}, tree writes={}",
            ws.read_with(cx, |w, _| w.entries.iter().any(|e| e.id == id)),
            ws.read_with(cx, |w, _| w.trash.len()),
            ws.read_with(cx, |w, _| w.store.file_task_busy()),
            ws.read_with(cx, |w, _| w.file_history.busy),
            ws.read_with(cx, |w, _| w.tree_writes_pending()),
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let (row, at) = ws.read_with(cx, |w, _| {
        let t = w
            .trash
            .iter()
            .find(|t| t.id == id)
            .expect("the note is in the Trash");
        (w.trash_location(t), t.parent.clone())
    });
    assert_eq!(at, None, "a root note's parent is the library itself");
    assert_eq!(row, library, "the row names the library, not My documents");
}

/// QA 47 item 6: the contradiction card on *In defence of boring software* named its source
/// *Why I quit tracking habits* without its date. Both live in `Essays/`; the library lookup
/// filtered `meta.folder.is_none()`, so every note in a folder was skipped and the card fell back
/// to the mirror's copy, which had no `created`. The source's date comes from its library file.
#[gpui::test]
fn a_sources_date_comes_from_its_library_file_inside_a_folder(cx: &mut TestAppContext) {
    let files = [
        (
            "Essays/In defence of boring software".to_owned(),
            "# In defence of boring software\n\nPick the dull tool and keep it.\n".to_owned(),
        ),
        (
            "Essays/Why I quit tracking habits".to_owned(),
            "---\ndelu-id: 01SRCDATE\ncreated: 2026-09-19\n---\n# Why I quit tracking habits\n\nI kept the tool for six weeks.\n".to_owned(),
        ),
    ];
    let (ws, cx) = open_files(cx, &files);
    let got = ws.read_with(cx, |w, _| w.library_title_of("01SRCDATE"));
    assert_eq!(
        got,
        Some((
            "Why I quit tracking habits".to_owned(),
            Some("19 Sep".to_owned())
        )),
        "a note in Essays/ is looked up like one at the root"
    );
}

/// The folder crumb is drawn when the owner's one rule gives it room (QA 45 item 1:
/// it was dropped at 1440 with room to spare). It is the last step: at 1100 with the
/// sidebar closed the search field's full width and the words come first, so the
/// folder waits for a wider bar; beside the sidebar there is no field and it shows.
#[gpui::test]
fn the_folder_crumb_stays_at_1440_and_1100(cx: &mut TestAppContext) {
    // the demo's fixture title (QA 47: "for everyone" was never in its display title)
    let (ws, cx, _dir) = open_in_subfolder_titled(cx, "Stop making cities build parking");
    for (w, sidebar) in [(1440., true), (1440., false), (1100., true)] {
        ws.update(cx, |v, cx| {
            v.sidebar_open = sidebar;
            v.sidebar_auto_hidden = false;
            cx.notify();
        });
        for _ in 0..3 {
            draw(cx, &ws, (w, 900.));
        }
        let at = format!("{w}, sidebar {sidebar}");
        assert!(cx.debug_bounds("top-bar-crumb").is_some(), "crumb at {at}");
        let title = cx.debug_bounds("top-bar-title").expect("title drawn");
        assert!(f32::from(title.size.width) >= 50., "title at {at}");
    }
}

/// QA 45 item 2: a drawer row has a "..." that is always drawn (no hover on touch), and it opens
/// the row menu; a second press closes it.
#[gpui::test]
fn a_drawer_row_has_an_always_drawn_more_button(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (390., 844.));
    let b = cx
        .debug_bounds("sidebar-toggle")
        .expect("the sidebar control");
    crate::design::motion::freeze(Some(std::time::Duration::ZERO));
    cx.simulate_click(b.center(), gpui::Modifiers::none());
    draw(cx, &ws, (390., 844.));
    // the drawer's 160 ms presence, frozen past its end instead of slept (A16-05)
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(400)));
    draw(cx, &ws, (390., 844.));
    let id = ws.read_with(cx, |w, _| w.current.clone().expect("a note is open"));
    let slot = ws.read_with(cx, |w, _| {
        format!("touch-more-{}/{id}", w.store.key(&id).folder())
    });
    let more = ws
        .read_with(cx, |w, _| w.more_bounds.borrow().get(&slot).copied())
        .expect("the row's more button is drawn without hover");
    assert!(f32::from(more.size.width) >= 32., "a touch target");
    cx.simulate_click(more.center(), gpui::Modifiers::none());
    draw(cx, &ws, (390., 844.));
    ws.read_with(cx, |w, _| {
        assert_eq!(
            w.row_menu.as_ref().map(|m| m.id.as_str()),
            Some(id.as_str())
        );
    });
    cx.simulate_click(more.center(), gpui::Modifiers::none());
    ws.read_with(cx, |w, _| {
        assert!(w.row_menu.is_none(), "a second press closes it")
    });
}

/// QA 47 item 4: a click on a sidebar row gives the tree the arrow keys and the row its ring, on
/// a touch tap (the web's route) as with a mouse: the key handlers need the window's own focus.
#[gpui::test]
fn a_touch_tap_on_a_folder_row_puts_arrows_on_the_tree(cx: &mut TestAppContext) {
    let (ws, cx, _dir) = open_in_subfolder(cx);
    ws.update(cx, |v, cx| {
        v.sidebar_open = true;
        v.sidebar_auto_hidden = false;
        cx.notify();
    });
    for _ in 0..3 {
        draw(cx, &ws, (1440., 900.));
    }
    let (essays, row) = ws.read_with(cx, |w, _| {
        let id = w
            .entries
            .iter()
            .find(|e| e.meta.folder.as_deref() == Some("Essays"))
            .map(|e| e.id.clone())
            .expect("the Essays folder");
        let b = w
            .more_bounds
            .borrow()
            .get(&format!("doc-{id}"))
            .copied()
            .expect("the row is drawn");
        (id, b)
    });
    let at = gpui::point(row.left() - px(60.), row.center().y);
    // the tap the browser sends: a touch start and end, which the recognizer turns into a click
    for phase in [gpui::TouchPhase::Started, gpui::TouchPhase::Ended] {
        cx.simulate_event(gpui::TouchEvent {
            id: gpui::TouchId(7),
            phase,
            position: at,
            predicted_position: None,
            force: None,
        });
    }
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    let focused = cx.update(|window, cx| ws.read_with(cx, |w, _| w.tree_has_keys(window)));
    assert!(focused, "the tap gave the tree the keys");
    cx.simulate_keystrokes("down");
    draw(cx, &ws, (1440., 900.));
    let (lit, cursor) = ws.read_with(cx, |w, _| (w.tree_lit.clone(), w.tree_cursor.clone()));
    assert!(lit.is_some(), "the cursor row is ringed: {cursor:?}");
    assert_eq!(lit, cursor);
    assert!(cursor.is_some(), "why {essays}");
}

/// QA 47 item 3: in the 390 drawer a long press and a right-click both open the row's menu. The
/// route is the real one: a touch start (the gesture recognizer's 500 ms timer) and a right mouse
/// down, not a call into the row.
#[gpui::test]
fn a_drawer_rows_menu_opens_by_long_press_and_right_click(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (390., 844.));
    let b = cx
        .debug_bounds("sidebar-toggle")
        .expect("the sidebar control");
    crate::design::motion::freeze(Some(std::time::Duration::ZERO));
    cx.simulate_click(b.center(), gpui::Modifiers::none());
    draw(cx, &ws, (390., 844.));
    // the drawer's 160 ms presence, frozen past its end instead of slept (A16-05)
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(400)));
    draw(cx, &ws, (390., 844.));
    let id = ws.read_with(cx, |w, _| w.current.clone().expect("a note is open"));
    let slot = ws.read_with(cx, |w, _| {
        format!("touch-more-{}/{id}", w.store.key(&id).folder())
    });
    let more = ws
        .read_with(cx, |w, _| w.more_bounds.borrow().get(&slot).copied())
        .expect("the row is drawn");
    let at = gpui::point(more.left() - px(40.), more.center().y);
    // a long press, from the touch the browser sends to the timer the recognizer sets
    cx.simulate_event(gpui::TouchEvent {
        id: gpui::TouchId(1),
        phase: gpui::TouchPhase::Started,
        position: at,
        predicted_position: None,
        force: None,
    });
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(600));
    cx.run_until_parked();
    draw(cx, &ws, (390., 844.));
    ws.read_with(cx, |w, _| {
        assert_eq!(
            w.row_menu.as_ref().map(|m| m.id.as_str()),
            Some(id.as_str()),
            "a long press opens the row menu"
        );
    });
    // the menu's own commands are elsewhere; close it and try the right button on the row
    ws.update(cx, |w, cx| {
        w.row_menu = None;
        cx.notify();
    });
    draw(cx, &ws, (390., 844.));
    cx.simulate_mouse_down(at, gpui::MouseButton::Right, gpui::Modifiers::none());
    cx.run_until_parked();
    draw(cx, &ws, (390., 844.));
    ws.read_with(cx, |w, _| {
        assert_eq!(
            w.row_menu.as_ref().map(|m| m.id.as_str()),
            Some(id.as_str()),
            "a right-click opens the row menu"
        );
    });
}

/// QA 46: the browser's longPress probe opens a drawer row's menu without taking the keys. A focus
/// from a script is no tap: the mobile browser zooms the page in on one (the app redrew at a third
/// of its width at DPR 3), so the probe's opener leaves the focus where it was.
#[gpui::test]
fn the_long_press_probe_opens_the_menu_without_taking_the_keys(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (390., 844.));
    let b = cx
        .debug_bounds("sidebar-toggle")
        .expect("the sidebar control");
    crate::design::motion::freeze(Some(std::time::Duration::ZERO));
    cx.simulate_click(b.center(), gpui::Modifiers::none());
    draw(cx, &ws, (390., 844.));
    // the drawer's 160 ms presence, frozen past its end instead of slept (A16-05)
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(400)));
    draw(cx, &ws, (390., 844.));
    let id = ws.read_with(cx, |w, _| w.current.clone().expect("a note is open"));
    let slot = ws.read_with(cx, |w, _| {
        format!("touch-more-{}/{id}", w.store.key(&id).folder())
    });
    let more = ws
        .read_with(cx, |w, _| w.more_bounds.borrow().get(&slot).copied())
        .expect("the row is drawn");
    let at = gpui::point(more.left() - px(40.), more.center().y);
    // opening the drawer took the keys (the owner's rule): the probe must leave that as it is
    assert!(
        !editor_focused(&ws, cx),
        "the drawer is open and has the keys"
    );
    ws.update_in(cx, |w, window, cx| {
        let row = w.store.key(&id);
        w.open_touch_row_menu_at(&row, at, gpui::Anchor::TopLeft, false, window, cx);
    });
    draw(cx, &ws, (390., 844.));
    ws.read_with(cx, |w, _| {
        assert_eq!(
            w.row_menu.as_ref().map(|m| m.id.as_str()),
            Some(id.as_str()),
            "the probe's long press opens the row's menu"
        );
    });
    assert!(!editor_focused(&ws, cx), "the probe takes no keys either");
}

/// QA 45 item 3: the arrow keys walk the sidebar's rows, and the row the keys are on is lit (its
/// ring and its buttons).
#[gpui::test]
fn arrows_light_a_sidebar_row(cx: &mut TestAppContext) {
    let (ws, cx, _dir) = open_in_subfolder(cx);
    ws.update(cx, |v, cx| {
        v.sidebar_open = true;
        v.sidebar_auto_hidden = false;
        cx.notify();
    });
    for _ in 0..3 {
        draw(cx, &ws, (1440., 900.));
    }
    ws.update_in(cx, |w, window, cx| {
        let n = w.sidebar_model.rows.len();
        assert!(
            w.enter_tree(window, cx),
            "the keys go to the tree: {n} rows, open {}",
            w.sidebar_open
        );
    });
    draw(cx, &ws, (1440., 900.));
    let first = ws.read_with(cx, |w, _| w.tree_lit.clone());
    assert!(first.is_some(), "the cursor row is lit after F6");
    cx.simulate_keystrokes("down");
    draw(cx, &ws, (1440., 900.));
    let (lit, cursor) = ws.read_with(cx, |w, _| (w.tree_lit.clone(), w.tree_cursor.clone()));
    assert!(lit.is_some() && lit == cursor, "{lit:?} {cursor:?}");
}

/// QA 45 item 3: a click puts the keyboard's cursor on the row, and ↓ then moves it without F6.
#[gpui::test]
fn clicking_a_folder_row_puts_arrows_on_the_tree(cx: &mut TestAppContext) {
    let (ws, cx, _dir) = open_in_subfolder(cx);
    ws.update(cx, |w, cx| {
        w.sidebar_open = true;
        w.sidebar_auto_hidden = false;
        cx.notify();
    });
    for _ in 0..3 {
        draw(cx, &ws, (1440., 900.));
    }
    let essays = ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .find(|e| e.meta.folder.as_deref() == Some("Essays"))
            .map(|e| e.id.clone())
            .expect("the Essays folder")
    });
    let slot = format!("doc-{essays}");
    let more = ws
        .read_with(cx, |w, _| w.more_bounds.borrow().get(&slot).copied())
        .expect("the Essays row is drawn");
    let at = gpui::point(more.left() - px(60.), more.center().y);
    cx.simulate_click(at, gpui::Modifiers::none());
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    // the name opens the folder's page and unfolds it (navigation spec §14 Q1), so ↓ has a row
    ws.read_with(cx, |w, _| {
        assert_eq!(w.view, crate::app::View::Folder);
        assert_eq!(w.folder_current.as_deref(), Some(essays.as_str()));
        assert!(
            w.expanded.contains(&w.store.key(&essays)),
            "the folder unfolded"
        );
    });
    let before = ws.read_with(cx, |w, _| w.tree_cursor.clone());
    assert_eq!(before.as_deref(), Some(essays.as_str()));
    cx.simulate_keystrokes("down");
    draw(cx, &ws, (1440., 900.));
    let (lit, after) = ws.read_with(cx, |w, _| (w.tree_lit.clone(), w.tree_cursor.clone()));
    assert!(
        after.is_some() && after != before,
        "↓ moved: {before:?} {after:?}"
    );
    assert_eq!(lit, after, "the row the keys are on is ringed");
}

/// ↩ on the open note's own row, where Tab lands, gives the note the keys.
#[gpui::test]
fn return_on_the_open_notes_row_gives_the_note_the_keys(cx: &mut TestAppContext) {
    let (ws, cx, _dir) = open_in_subfolder(cx);
    ws.update(cx, |w, cx| {
        w.sidebar_open = true;
        w.sidebar_auto_hidden = false;
        cx.notify();
    });
    for _ in 0..3 {
        draw(cx, &ws, (1440., 900.));
    }
    assert!(ws.update_in(cx, |w, window, cx| w.enter_tree(window, cx)));
    draw(cx, &ws, (1440., 900.));
    cx.simulate_keystrokes("enter");
    draw(cx, &ws, (1440., 900.));
    assert!(editor_focused(&ws, cx));
}

/// New note's Tab ring is drawn inside the row, which clips anything outside it.
#[gpui::test]
fn the_new_note_rows_ring_is_inside_the_row(cx: &mut TestAppContext) {
    let (ws, cx, _dir) = open_in_subfolder(cx);
    with_tree(cx, &ws);
    for _ in 0..40 {
        press(cx, &ws, "tab");
        let new_note = cx.update(|window, _| {
            window
                .context_stack()
                .iter()
                .any(|c| c.contains("NewNoteRow"))
        });
        if new_note {
            let ring = cx.debug_bounds("focus-ring").expect("a ring");
            let row = cx.debug_bounds("sb-new-note").expect("the row");
            assert!(
                ring.top() >= row.top() && ring.bottom() <= row.bottom(),
                "{ring:?} outside {row:?}"
            );
            return;
        }
    }
    panic!("Tab never reached New note");
}

/// The drawer lies over the page behind a scrim: Tab stays in it and reaches its tree.
#[gpui::test]
fn tab_stays_in_the_open_drawer(cx: &mut TestAppContext) {
    let (ws, cx, _dir) = open_in_subfolder(cx);
    draw(cx, &ws, (768., 900.));
    let toggle = cx
        .debug_bounds("sidebar-toggle")
        .expect("the sidebar control");
    cx.simulate_click(toggle.center(), gpui::Modifiers::none());
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(600));
    cx.run_until_parked();
    draw(cx, &ws, (768., 900.));
    assert!(
        ws.read_with(cx, |w, _| w.mobile.drawer),
        "the drawer is open"
    );
    let mut tree = false;
    for _ in 0..12 {
        cx.simulate_keystrokes("tab");
        draw(cx, &ws, (768., 900.));
        cx.update(|window, cx| {
            let w = ws.read(cx);
            let drawer = w.mobile.drawer_focus.as_ref().expect("the drawer's focus");
            let at = window.focused(cx).expect("something has the keys");
            assert!(drawer.contains(&at, window), "Tab left the drawer");
            tree |= at == w.tree_focus;
        });
    }
    assert!(tree, "Tab reaches the drawer's tree");
}

/// The switcher, New note and the fixed rows are each a Tab stop with its ring (DESIGN.md: every
/// control is reachable by keyboard).
#[gpui::test]
fn tab_reaches_every_row_above_the_tree(cx: &mut TestAppContext) {
    let (ws, cx, _dir) = open_in_subfolder(cx);
    with_tree(cx, &ws);
    for row in [
        "dl-vault",
        "dl-search",
        "sb-new-note",
        "dl-quick-Today",
        "dl-quick-Inbox",
        "dl-quick-Pinned",
        "dl-graph-row",
    ] {
        super::graph::tab_to(cx, &ws, row);
    }
}

/// A paragraph the mock reader has something to say about.
const CLAIM: &str =
    "# Parking\n\nEveryone always loves this parking quota and nobody disagrees with it at all.\n";

/// Tab from the window's own focus until the ring is round `id`: forwards, then backwards, as
/// the note keeps a Tab that reaches it.
fn reaches(cx: &mut VisualTestContext, ws: &Entity<Workspace>, id: &'static str, size: (f32, f32)) {
    for key in ["tab", "shift-tab"] {
        ws.update_in(cx, |w, window, cx| window.focus(&w.focus.clone(), cx));
        for _ in 0..40 {
            cx.simulate_keystrokes(key);
            draw(cx, ws, size);
            let control = cx.debug_bounds(id).expect("drawn");
            if cx
                .debug_bounds("focus-ring")
                .is_some_and(|ring| ring.center() == control.center())
            {
                return;
            }
        }
    }
    panic!("Tab never reached {id}");
}

/// The top bar's buttons Tab passed by (it went from Connections to More): the crumb's folder,
/// the status words and Check me.
#[gpui::test]
fn tab_reaches_the_top_bars_buttons(cx: &mut TestAppContext) {
    let (ws, cx, _dir) = open_in_subfolder(cx);
    draw(cx, &ws, (1440., 900.));
    for button in ["top-bar-crumb", "reader-status", "reader-check"] {
        reaches(cx, &ws, button, (1440., 900.));
    }
}

/// One press, not two: a second would stop the run before it says anything.
#[gpui::test]
fn return_on_check_me_runs_the_check(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, CLAIM);
    ws.update(cx, |w, _| w.reader.window_active = true);
    draw(cx, &ws, (1440., 900.));
    super::mock_bridge(&ws, cx);
    reaches(cx, &ws, "reader-check", (1440., 900.));
    super::graph::activate(cx, &ws, "enter");
    for _ in 0..50 {
        cx.run_until_parked();
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(100));
    }
    assert!(
        ws.read_with(cx, |w, _| !w.reader.cards.is_empty()),
        "the check ran"
    );
}

const PHONE: (f32, f32) = (390., 844.);

/// A phone with two notes, the second opened from the first (so Back is drawn), with a comment.
fn phone_with_a_comment(cx: &mut TestAppContext) -> (Entity<Workspace>, &mut VisualTestContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_files(
        cx,
        &[
            ("Parking".to_owned(), CLAIM.to_owned()),
            ("Newsletter".to_owned(), CLAIM.to_owned()),
        ],
    );
    draw(cx, &ws, PHONE);
    ws.update_in(cx, |w, window, cx| {
        let other = w
            .entries
            .iter()
            .find(|e| Some(&e.id) != w.current.as_ref())
            .map(|e| e.id.clone())
            .expect("a second note");
        w.open(&other, window, cx);
        w.reader.window_active = true;
    });
    cx.run_until_parked();
    draw(cx, &ws, PHONE);
    super::mock_bridge(&ws, cx);
    super::a_card(&ws, cx);
    draw(cx, &ws, PHONE);
    (ws, cx)
}

#[gpui::test]
fn tab_reaches_the_phones_bar_buttons(cx: &mut TestAppContext) {
    let (ws, cx) = phone_with_a_comment(cx);
    // the dock's comments pill had its stop already, with a ring of its own
    for button in ["phone-back", "phone-conn", "bb-search", "bb-check"] {
        reaches(cx, &ws, button, PHONE);
    }
    crate::delu_mobile::set_keyboard(320.);
    draw(cx, &ws, PHONE);
    reaches(cx, &ws, "phone-count", PHONE);
    crate::delu_mobile::set_keyboard(0.);
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// Owner, 25 Dec 2026: the phone's comments have one button at a time. It is in the bottom bar;
/// the top bar has it only while that bar is away, and then the title alone gives it room.
#[gpui::test]
fn the_phones_comments_button_is_in_one_bar_at_a_time(cx: &mut TestAppContext) {
    let (ws, cx) = phone_with_a_comment(cx);
    let show = |cx: &mut VisualTestContext, keyboard: f32, size: (f32, f32)| {
        crate::delu_mobile::set_keyboard(keyboard);
        draw(cx, &ws, size);
        draw(cx, &ws, size);
    };
    let places = |cx: &mut VisualTestContext| {
        ["sidebar-toggle", "phone-back", "phone-conn", "doc-more"]
            .map(|name| cx.debug_bounds(name).unwrap_or_else(|| panic!("no {name}")))
    };
    let title = |cx: &mut VisualTestContext| cx.debug_bounds("phone-title").expect("the title");
    // `button` with its number is there, `other` is not, and a press opens the comments
    let only = |cx: &mut VisualTestContext, button, number, other| {
        assert!(cx.debug_bounds(number).is_some(), "{button} says how many");
        assert!(cx.debug_bounds(other).is_none(), "{other} beside {button}");
        let at = cx.debug_bounds(button).expect("drawn").center();
        cx.simulate_click(at, gpui::Modifiers::none());
        cx.run_until_parked();
        ws.update_in(cx, |w, window, cx| {
            assert!(w.reader.selected.is_some(), "{button} opens the comments");
            w.reader_select(None, window, cx);
        });
    };

    show(cx, 0., PHONE);
    let (still, wide) = (places(cx), title(cx));
    only(cx, "bb-notes", "bb-notes-label", "phone-count");

    show(cx, 320., PHONE);
    assert_eq!(places(cx), still, "typing moves no button of the top bar");
    let narrow = title(cx);
    assert_eq!(narrow.left(), wide.left(), "the title starts where it did");
    assert!(narrow.right() < wide.right(), "the title gives the room");
    only(cx, "phone-count", "phone-count-label", "bb-notes");

    show(cx, 0., PHONE);
    assert_eq!(places(cx), still, "nor does the end of typing");
    assert_eq!(title(cx), wide, "the title has its room back");
    assert!(cx.debug_bounds("phone-count").is_none());

    // a window too short for the bottom bar has the button at the top without a keyboard
    show(cx, 0., (390., 400.));
    only(cx, "phone-count", "phone-count-label", "bb-notes");
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

#[gpui::test]
fn tab_reaches_the_comment_sheets_buttons(cx: &mut TestAppContext) {
    let (ws, cx) = phone_with_a_comment(cx);
    ws.update_in(cx, |w, window, cx| {
        let id = w.reader.cards.first().map(|c| c.id.clone());
        w.reader_select(id, window, cx);
    });
    for _ in 0..10 {
        draw(cx, &ws, PHONE);
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(50));
    }
    for button in [
        "act-fair",
        "act-dismiss",
        "card-pin",
        "reply-pill",
        "sheet-close",
    ] {
        reaches(cx, &ws, button, PHONE);
    }
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

#[gpui::test]
fn tab_reaches_the_phone_librarys_buttons(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, PHONE);
    ws.update(cx, |w, cx| w.show_view(View::Default, cx));
    draw(cx, &ws, PHONE);
    for button in ["lib-settings", "lib-folder", "lib-new"] {
        reaches(cx, &ws, button, PHONE);
    }
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// ↩ on a note in the drawer closes it: the keys do not land on a page behind the scrim.
#[gpui::test]
fn return_in_the_drawer_closes_it_over_the_note(cx: &mut TestAppContext) {
    let (ws, cx, _dir) = open_in_subfolder(cx);
    draw(cx, &ws, (768., 900.));
    let toggle = cx
        .debug_bounds("sidebar-toggle")
        .expect("the sidebar control");
    cx.simulate_click(toggle.center(), gpui::Modifiers::none());
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(600));
    cx.run_until_parked();
    draw(cx, &ws, (768., 900.));
    assert!(ws.update_in(cx, |w, window, cx| w.enter_tree(window, cx)));
    draw(cx, &ws, (768., 900.));
    cx.simulate_keystrokes("enter");
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(600));
    cx.run_until_parked();
    draw(cx, &ws, (768., 900.));
    assert!(
        !ws.read_with(cx, |w, _| w.mobile.drawer),
        "the drawer closed"
    );
    assert!(editor_focused(&ws, cx));
}

/// "Show n more" is a row the arrows reach: ↩ on it brings the folder's hidden notes in.
#[gpui::test]
fn return_on_show_all_shows_the_hidden_notes(cx: &mut TestAppContext) {
    let (ws, cx) = open_files(
        cx,
        &[
            ("Essays/A".to_owned(), "# A\n\nOne.\n".to_owned()),
            ("Essays/B".to_owned(), "# B\n\nTwo.\n".to_owned()),
            (
                ".delu/folder-order".to_owned(),
                "Essays\nEssays/*\nEssays/A.md\n".to_owned(),
            ),
        ],
    );
    let essays = ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .find(|e| e.meta.folder.is_some() && e.title.eq_ignore_ascii_case("Essays"))
            .map(|e| e.id.clone())
            .expect("the folder")
    });
    ws.update(cx, |w, cx| {
        w.sidebar_open = true;
        w.expanded.insert(w.store.key(&essays));
        cx.notify();
    });
    for _ in 0..3 {
        draw(cx, &ws, (1440., 900.));
    }
    assert!(ws.update_in(cx, |w, window, cx| w.enter_tree(window, cx)));
    ws.update(cx, |w, cx| {
        w.tree_cursor = Some(format!("more:{essays}"));
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    cx.simulate_keystrokes("enter");
    draw(cx, &ws, (1440., 900.));
    ws.read_with(cx, |w, _| {
        assert!(w.show_all_folders.contains(&w.store.key(&essays)));
        assert!(w.sidebar_model.rows.iter().all(|r| r.hidden.is_none()));
    });
}

/// QA 45 item 5: the ⋯ has the mockup's gap from the title, not its last glyph.
#[gpui::test]
fn a_sidebar_rows_more_button_keeps_its_gap(cx: &mut TestAppContext) {
    let (ws, cx, _dir) = open_in_subfolder(cx);
    ws.update(cx, |w, cx| {
        w.sidebar_open = true;
        w.sidebar_auto_hidden = false;
        cx.notify();
    });
    for _ in 0..3 {
        draw(cx, &ws, (1440., 900.));
    }
    let id = ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .find(|e| e.meta.folder.as_deref() == Some("Essays"))
            .map(|e| e.id.clone())
            .expect("the Essays folder")
    });
    let slot = format!("doc-{id}");
    ws.update_in(cx, |w, window, cx| {
        w.tree_cursor = Some(id.clone());
        crate::design::focus::show(window);
        window.focus(&w.focus.clone(), cx);
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    let label = cx
        .debug_bounds("sidebar-label-focused")
        .expect("the focused row's title is measured");
    let more = ws
        .read_with(cx, |w, _| w.more_bounds.borrow().get(&slot).copied())
        .expect("the more button is drawn");
    assert!(
        f32::from(more.left()) - f32::from(label.right()) >= 6.,
        "a gap, not {:.1} px: {label:?} {more:?}",
        f32::from(more.left()) - f32::from(label.right())
    );
}

/// QA 45 aside: a folder hidden from the sidebar by `.delu/folder-order` is hidden from its page too.
#[gpui::test]
fn the_root_folder_page_uses_the_sidebars_folder_rule(cx: &mut TestAppContext) {
    let files = [
        ("Archive/Old".to_owned(), "# Old\n\nOld.\n".to_owned()),
        (
            "Essays/Parking".to_owned(),
            "# Parking\n\nCars.\n".to_owned(),
        ),
        (
            ".delu/folder-order".to_owned(),
            "Essays\n- Archive\n".to_owned(),
        ),
    ];
    let (ws, cx) = open_files(cx, &files);
    ws.update(cx, |w, cx| {
        w.sidebar_open = true;
        w.sidebar_auto_hidden = false;
        cx.notify();
    });
    for _ in 0..3 {
        draw(cx, &ws, (1360., 900.));
    }
    let (sidebar, page): (Vec<String>, Vec<String>) = ws.read_with(cx, |w, _| {
        let root = w
            .entries
            .iter()
            .find(|e| crate::shared_store::top_of_row(&e.id).is_some())
            .map(|e| e.id.clone())
            .expect("the library's root row");
        (
            w.sidebar_model
                .rows
                .iter()
                .filter(|r| r.folder)
                .map(|r| r.title.to_string())
                .collect(),
            w.level_entries(Some(&root))
                .iter()
                .filter(|e| e.meta.folder.is_some() && e.note.is_none())
                .map(|e| e.title.clone())
                .collect(),
        )
    });
    assert_eq!(sidebar, ["Essays"], "the sidebar {sidebar:?}");
    assert_eq!(page, sidebar, "the root folder page {page:?}");
}

/// Esc with the library menu open in the phone drawer shuts the menu first, then the drawer (QA 41).
#[gpui::test]
fn escape_shuts_the_library_menu_before_the_drawer(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (390., 844.));
    let b = cx
        .debug_bounds("sidebar-toggle")
        .expect("the sidebar control");
    crate::design::motion::freeze(Some(std::time::Duration::ZERO));
    cx.simulate_click(b.center(), gpui::Modifiers::none());
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(400)));
    draw(cx, &ws, (390., 844.));
    ws.update(cx, |w, cx| {
        w.shell.lib_open = true;
        cx.notify();
    });
    draw(cx, &ws, (390., 844.));
    cx.simulate_keystrokes("escape");
    draw(cx, &ws, (390., 844.));
    ws.read_with(cx, |w, _| {
        assert!(!w.shell.lib_open, "the menu is the top layer");
        assert!(w.mobile.drawer, "the drawer stays");
    });
    cx.simulate_keystrokes("escape");
    draw(cx, &ws, (390., 844.));
    assert!(
        !ws.read_with(cx, |w, _| w.mobile.drawer),
        "a second Esc shuts the drawer"
    );
}

/// A press outside the library menu in the phone drawer shuts the menu and goes no further (QA 41).
#[gpui::test]
fn a_press_outside_a_menu_in_the_drawer_does_not_reach_the_row_under_it(cx: &mut TestAppContext) {
    let files: Vec<(String, String)> = (0..8)
        .map(|i| (format!("Note {i}"), format!("# Note {i}\n\nWords {i}.\n")))
        .collect();
    let (ws, cx) = open_files(cx, &files);
    draw(cx, &ws, (390., 844.));
    let b = cx
        .debug_bounds("sidebar-toggle")
        .expect("the sidebar control");
    crate::design::motion::freeze(Some(std::time::Duration::ZERO));
    cx.simulate_click(b.center(), gpui::Modifiers::none());
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(400)));
    draw(cx, &ws, (390., 844.));
    ws.update(cx, |w, cx| {
        w.shell.lib_open = true;
        cx.notify();
    });
    draw(cx, &ws, (390., 844.));
    let (here, other) = ws.read_with(cx, |w, _| {
        let here = w.current.clone().expect("a note is open");
        let other = w
            .entries
            .iter()
            .map(|e| e.id.clone())
            .find(|id| *id != here);
        (here, other.expect("another note"))
    });
    let row = cx
        .debug_bounds(Box::leak(format!("tr-doc-{other}").into_boxed_str()))
        .expect("the row is drawn in the drawer");
    cx.simulate_click(row.center(), gpui::Modifiers::none());
    draw(cx, &ws, (390., 844.));
    ws.read_with(cx, |w, _| {
        assert!(!w.shell.lib_open, "the press shuts the menu");
        assert_eq!(
            w.current.as_deref(),
            Some(here.as_str()),
            "and opens nothing"
        );
        assert!(w.mobile.drawer, "the drawer stays");
    });
}

/// QA 47 item 5: the title is measured in the bar's own font (never a per-character
/// estimate the web's shaping can disagree with), and it is never cut under its
/// minimum while the bar can hold it. The owner's one rule (2026-12-16) gives
/// every earlier step its room first, so the title is whole again at 1440, not at
/// every width from 900 up.
#[gpui::test]
fn the_top_bars_title_keeps_its_minimum_at_900_to_1440(cx: &mut TestAppContext) {
    const TITLE: &str = "Stop making cities build parking";
    let (ws, cx, _dir) = open_in_subfolder_titled(cx, TITLE);
    for (w, sidebar) in [
        (820., true),
        (900., true),
        (1000., true),
        (1000., false),
        (1100., true),
        (1100., false),
        (1440., true),
        (1440., false),
    ] {
        ws.update(cx, |v, cx| {
            v.sidebar_open = sidebar;
            v.sidebar_auto_hidden = false;
            cx.notify();
        });
        for _ in 0..3 {
            draw(cx, &ws, (w, 900.));
        }
        let size = if crate::delu_mobile::touch_targets() {
            14.5
        } else {
            13.
        };
        let want = cx.update(|window, _| {
            crate::delu_shell::bar_text_w(window, TITLE, size, gpui::FontWeight(600.))
        });
        let title = cx
            .debug_bounds("top-bar-title")
            .expect("the title is drawn");
        let got = f32::from(title.size.width);
        assert!(
            got >= 200. - 1.,
            "{w}, sidebar {sidebar}: the title is {got}"
        );
        if w == 1440. {
            assert!(
                got >= want - 1.,
                "{w}, sidebar {sidebar}: the title is cut to {got} of {want}"
            );
        }
        let crumb = cx.debug_bounds("top-bar-crumb").is_some();
        if w == 1440. {
            assert!(crumb, "{w}, sidebar {sidebar}: the crumb fits");
        }
    }
}

/// QA 48 C10: the first F6 rang a row the arrow keys had walked earlier, not the open note, and the
/// second kept the tree's ring. The ring is asserted on the drawn row, then its absence.
#[gpui::test]
fn f6_lands_on_the_open_notes_row_then_leaves_the_tree(cx: &mut TestAppContext) {
    let files = [
        (
            "Essays/Parking".to_owned(),
            "# Parking\n\nCities copy the same parking quota.\n".to_owned(),
        ),
        (
            "Essays/Zzz other".to_owned(),
            "# Zzz other\n\nAnother page in the folder.\n".to_owned(),
        ),
    ];
    let (ws, cx) = open_files(cx, &files);
    ws.update(cx, |v, cx| {
        v.sidebar_open = true;
        v.sidebar_auto_hidden = false;
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    let (parking, essays_row) = ws.read_with(cx, |w, _| {
        let parking = w
            .entries
            .iter()
            .find(|e| e.title == "Parking")
            .map(|e| e.id.clone())
            .expect("the open note");
        let essays = w
            .entries
            .iter()
            .find(|e| e.meta.folder.as_deref() == Some("Essays"))
            .map(|e| e.id.clone())
            .expect("the Essays folder");
        let row = w
            .more_bounds
            .borrow()
            .get(&format!("doc-{essays}"))
            .copied()
            .expect("the folder row is drawn");
        (parking, row)
    });
    ws.update_in(cx, |w, window, cx| w.open(&parking, window, cx));
    draw(cx, &ws, (1440., 900.));

    // the arrow keys walk to another row first, as in the QA run. The folder's name opens its
    // page now (QA 55 item 1), so Back returns to the note before F6.
    cx.simulate_click(
        gpui::point(essays_row.left() - px(60.), essays_row.center().y),
        gpui::Modifiers::none(),
    );
    cx.simulate_keystrokes("down");
    draw(cx, &ws, (1440., 900.));
    let walked = ws.read_with(cx, |w, _| w.tree_cursor.clone());
    assert_ne!(
        walked.as_deref(),
        Some(parking.as_str()),
        "the cursor was moved off the open note"
    );
    ws.update_in(cx, |w, window, cx| {
        w.go(crate::nav_history::Dir::Back, window, cx)
    });
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));

    // back into the note, then F6
    cx.simulate_click(gpui::point(px(700.), px(420.)), gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    cx.simulate_keystrokes("f6");
    draw(cx, &ws, (1440., 900.));
    let lit = cx
        .debug_bounds("sidebar-label-focused")
        .expect("the cursor row is ringed");
    let open_row = ws.read_with(cx, |w, _| {
        w.more_bounds
            .borrow()
            .get(&format!("doc-{parking}"))
            .copied()
    });
    let open_row = open_row.expect("the open note's row is drawn");
    assert!(
        (f32::from(lit.center().y) - f32::from(open_row.center().y)).abs() < 4.,
        "F6 rings the open note's row, not the walked one: {} vs {}",
        f32::from(lit.center().y),
        f32::from(open_row.center().y)
    );

    // the second F6 leaves the tree: no ring, the header has the keys
    cx.simulate_keystrokes("f6");
    draw(cx, &ws, (1440., 900.));
    assert!(
        cx.debug_bounds("sidebar-label-focused").is_none(),
        "the tree's ring is gone"
    );
    let header = cx.update(|window, cx| {
        ws.read_with(cx, |w, _| {
            (
                w.parts.header.contains_focused(window, cx),
                w.tree_lit.clone(),
            )
        })
    });
    assert!(header.0, "the header part has the keys");
    assert_eq!(header.1, None, "and the tree shows no lit row");
}

/// B2-23: a `Folder/*` line still hides the notes it does not name, but the folder now ends with
/// "Show n more"; the click reveals them, and a reload hides them again. The count still says 3.
#[gpui::test]
fn a_folder_says_how_many_notes_it_hides(cx: &mut TestAppContext) {
    let (ws, cx) = open_files(
        cx,
        &[
            ("Essays/A".to_owned(), "# A\n\nOne.\n".to_owned()),
            ("Essays/B".to_owned(), "# B\n\nTwo.\n".to_owned()),
            ("Essays/C".to_owned(), "# C\n\nThree.\n".to_owned()),
            (
                ".delu/folder-order".to_owned(),
                "Essays\nEssays/*\nEssays/A.md\n".to_owned(),
            ),
        ],
    );
    let essays = ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .find(|e| e.meta.folder.is_some() && e.title.eq_ignore_ascii_case("Essays"))
            .map(|e| e.id.clone())
            .expect("the folder")
    });
    ws.update(cx, |w, cx| {
        w.sidebar_open = true;
        w.expanded.insert(w.store.key(&essays));
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    ws.read_with(cx, |w, _| {
        assert_eq!(
            w.sidebar_model.counts.get(&w.store.key(&essays)),
            Some(&3),
            "the count"
        );
        let rows = &w.sidebar_model.rows;
        let more = rows
            .iter()
            .find(|r| r.hidden.is_some())
            .expect("a Show more row");
        assert_eq!(more.title.as_ref(), "Show 2 more");
        let a = rows
            .iter()
            .position(|r| r.title == "A")
            .expect("A is listed");
        let at = rows
            .iter()
            .position(|r| r.hidden.is_some())
            .expect("the row");
        assert!(at > a, "the row sits at the folder's foot");
        assert!(!rows.iter().any(|r| r.title == "B" || r.title == "C"));
    });
    let b = cx.debug_bounds("dl-show-more").expect("the Show more row");
    cx.simulate_click(b.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    ws.read_with(cx, |w, _| {
        let rows = &w.sidebar_model.rows;
        assert!(rows.iter().all(|r| r.hidden.is_none()), "the row is gone");
        let names: Vec<&str> = rows.iter().map(|r| r.title.as_ref()).collect();
        assert!(names.contains(&"B") && names.contains(&"C"), "{names:?}");
        // A keeps its first place among the children
        let kids: Vec<&str> = rows
            .iter()
            .filter(|r| r.depth == 1)
            .map(|r| r.title.as_ref())
            .collect();
        assert_eq!(kids.first(), Some(&"A"), "{kids:?}");
    });
    // a reload: the window's reveal is gone (nothing is saved), the hiding returns, the count holds
    ws.update(cx, |w, cx| {
        w.show_all_folders.clear();
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    ws.read_with(cx, |w, _| {
        assert!(
            w.sidebar_model.rows.iter().any(|r| r.hidden == Some(2)),
            "hidden again"
        );
        assert_eq!(w.sidebar_model.counts.get(&w.store.key(&essays)), Some(&3));
    });
}

/// The quick pages keep their routes (navigation spec §8.2): `#/today`, `#/inbox`
/// and `#/pinned` open their pages, and an old session mirror's `td`/`ti`/`tp`
/// entries decode to the same pages.
#[gpui::test]
fn the_quick_routes_open_their_pages(cx: &mut TestAppContext) {
    use crate::delu_shell::Quick;
    use crate::nav_history::{NavHistory, Place, Route, hash_for, route_from_hash};
    let _ = open(cx);
    for (kind, hash, code) in [
        (Quick::Today, "#/today", "td"),
        (Quick::Inbox, "#/inbox", "ti"),
        (Quick::Pinned, "#/pinned", "tp"),
    ] {
        assert_eq!(hash_for(&Place::Quick(kind), "general"), hash);
        assert_eq!(
            route_from_hash(hash, |_| true),
            Route::Open(Place::Quick(kind)),
            "{hash}"
        );
        let text = format!(r#"{{"v":1,"next":2,"back":[],"at":[1,["{code}"],null],"fwd":[]}}"#);
        let h = NavHistory::from_mirror(&text, 1).expect("the old mirror loads");
        assert_eq!(h.here(), Some(&Place::Quick(kind)), "{code}");
    }
    // `unfiled` is a voice surface, not a place: it still lands on the library.
    assert_eq!(
        route_from_hash("#/unfiled", |_| true),
        Route::Open(Place::Default)
    );
}

/// Ux-simplify slice 9 (folder pages unchanged): the sidebar folder row's name opens the
/// folder page; its chevron folds and unfolds without leaving the note.
#[gpui::test]
fn a_sidebar_folder_row_opens_its_page_and_its_chevron_folds(cx: &mut TestAppContext) {
    let (ws, cx, _dir) = open_in_subfolder(cx);
    ws.update(cx, |w, cx| {
        w.sidebar_open = true;
        w.sidebar_auto_hidden = false;
        cx.notify();
    });
    let (note, folder) = ws.read_with(cx, |w, _| {
        let note = w.current.clone().expect("the note is open");
        let folder = w
            .entries
            .iter()
            .find(|e| e.meta.folder.is_some() && e.note.is_none())
            .map(|e| e.id.clone())
            .expect("the folder");
        (note, folder)
    });
    draw(cx, &ws, (1440., 900.));
    // the chevron folds or unfolds: the note stays open either way
    let was_open = ws.read_with(cx, |w, _| w.expanded.contains(&w.store.key(&folder)));
    let fold = cx
        .debug_bounds("folder-fold")
        .expect("the chevron is drawn");
    cx.simulate_click(fold.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    ws.read_with(cx, |w, _| {
        assert_eq!(w.view, View::Doc, "folding stays on the note");
        assert_eq!(w.current.as_deref(), Some(note.as_str()));
        assert_eq!(
            w.expanded.contains(&w.store.key(&folder)),
            !was_open,
            "the chevron toggled the fold"
        );
    });
    // the name opens the folder page (and unfolds it, §14 Q1)
    let row = cx.debug_bounds("folder-row").expect("the folder row");
    cx.simulate_click(row.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    ws.read_with(cx, |w, _| {
        assert_eq!(w.view, View::Folder);
        assert_eq!(w.folder_current.as_deref(), Some(folder.as_str()));
        assert!(
            w.expanded.contains(&w.store.key(&folder)),
            "opening unfolds it"
        );
    });
}

/// Trash at 390: its header ends inside the window, and its sidebar control opens the same drawer.
#[gpui::test]
fn the_trash_header_fits_a_phone_and_opens_the_drawer(cx: &mut TestAppContext) {
    use gpui::{Modifiers, point};
    let (ws, cx) = open(cx);
    draw(cx, &ws, (390., 844.));
    ws.update(cx, |w, cx| w.show_view(View::Trash, cx));
    draw(cx, &ws, (390., 844.));
    let head = cx.debug_bounds("page-header").expect("the header is drawn");
    assert!(
        head.origin.x + head.size.width <= px(390.) + px(0.5),
        "header {head:?}"
    );
    for id in ["trash-days-box", "trash-tools", "trash-search-box"] {
        if let Some(b) = cx.debug_bounds(id) {
            assert!(
                b.origin.x + b.size.width <= px(390.) + px(0.5),
                "{id} {b:?} runs off the right edge"
            );
        }
    }
    let b = cx
        .debug_bounds("sidebar-toggle")
        .expect("the sidebar control");
    cx.simulate_click(
        point(
            b.origin.x + b.size.width / 2.,
            b.origin.y + b.size.height / 2.,
        ),
        Modifiers::none(),
    );
    draw(cx, &ws, (390., 844.));
    assert!(ws.read_with(cx, |w, _| w.mobile.drawer && w.view == View::Trash));
}

/// UX slice 7 (A): choosing a preset is the only transition that clears the others;
/// the legacy reading ∧ focus combination displays as Read until Focus is picked, and
/// no preset click ever touches the global Typewriter / paragraph-fog preferences.
#[gpui::test]
fn view_presets_transition_and_leave_the_global_prefs_alone(cx: &mut TestAppContext) {
    use crate::docmenu::ViewPreset;
    let (ws, cx) = open_with_text(cx, "# Parking\n\nWords here.\n");
    draw(cx, &ws, (1440., 900.));
    let snap = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| {
        ws.read_with(cx, |w, _| {
            (
                w.reading(),
                w.focus_mode.on(),
                w.view_preset(),
                crate::settings::typewriter(),
                crate::settings::paragraph_focus(),
            )
        })
    };
    let (r0, f0, p0, tw0, fog0) = snap(&ws, cx);
    assert!(
        !r0 && !f0 && p0 == ViewPreset::Write,
        "a fresh note is Write"
    );
    let pick = |ws: &Entity<Workspace>, cx: &mut VisualTestContext, preset: ViewPreset| {
        ws.update_in(cx, |w, window, cx| w.set_view_preset(preset, window, cx));
        // The Focus preset enters through the menu switch's slide (a background
        // timer): advance past it so focus is actually on.
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(500));
        cx.run_until_parked();
        draw(cx, ws, (1440., 900.));
    };
    // Read: reading on, focus off.
    pick(&ws, cx, ViewPreset::Read);
    let (r, f, p, tw, fog) = snap(&ws, cx);
    assert!(r && !f && p == ViewPreset::Read, "Read: reading on");
    assert_eq!((tw, fog), (tw0, fog0), "Read leaves the global prefs alone");
    // Focus: reading cleared, focus on (the switch's slide parks first).
    pick(&ws, cx, ViewPreset::Focus);
    let (r, f, p, tw, fog) = snap(&ws, cx);
    assert!(!r && f && p == ViewPreset::Focus, "Focus clears reading");
    assert_eq!(
        (tw, fog),
        (tw0, fog0),
        "Focus leaves the global prefs alone"
    );
    // Write: both cleared.
    pick(&ws, cx, ViewPreset::Write);
    let (r, f, p, _, _) = snap(&ws, cx);
    assert!(!r && !f && p == ViewPreset::Write, "Write clears both");
    // Legacy: the keyboard's set_mode(true) inside focus mode is reading ∧ focus,
    // which displays as Read; picking Focus then clears reading by design.
    pick(&ws, cx, ViewPreset::Focus);
    ws.update_in(cx, |w, window, cx| w.set_mode(true, window, cx));
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    let (r, f, p, _, _) = snap(&ws, cx);
    assert!(
        r && f && p == ViewPreset::Read,
        "reading ∧ focus displays as Read"
    );
    pick(&ws, cx, ViewPreset::Focus);
    let (r, f, p, tw, fog) = snap(&ws, cx);
    assert!(
        !r && f && p == ViewPreset::Focus,
        "picking Focus clears reading"
    );
    assert_eq!((tw, fog), (tw0, fog0), "the prefs never moved");
    pick(&ws, cx, ViewPreset::Write);
}

/// UX slice 7 (A): a locked (non-UTF-8) editor has no editing to switch on, so
/// `set_mode(false)` no-ops there and the derivation stays Read under Write/Focus.
#[gpui::test]
fn a_locked_editor_keeps_its_reading_flag_under_the_presets(cx: &mut TestAppContext) {
    use crate::docmenu::ViewPreset;
    let (ws, cx) = open_with_text(cx, "# Parking\n\nWords here.\n");
    draw(cx, &ws, (1440., 900.));
    ws.update_in(cx, |w, window, cx| w.set_mode(true, window, cx));
    cx.run_until_parked();
    assert!(ws.read_with(cx, |w, _| w.reading()));
    ws.update(cx, |w, cx| {
        if let Some(ed) = &w.editor {
            ed.update(cx, |e, cx| {
                e.locked = true;
                cx.notify();
            });
        }
    });
    for preset in [ViewPreset::Write, ViewPreset::Focus] {
        ws.update_in(cx, |w, window, cx| w.set_view_preset(preset, window, cx));
        cx.run_until_parked();
        draw(cx, &ws, (1440., 900.));
        let (reading, shown) = ws.read_with(cx, |w, _| (w.reading(), w.view_preset()));
        assert!(
            reading,
            "{preset:?} cannot clear reading on a locked editor"
        );
        assert_eq!(shown, ViewPreset::Read, "{preset:?} still displays as Read");
    }
}

/// UX slice 7 (A): the ⋯ menu's top block is one View ▸ row; its submenu shows the
/// checked preset and the secondary rows, and picking Write/Read/Focus there works
/// at phone and desktop widths alike. The old switch rows are gone from the menu.
#[gpui::test]
fn the_view_submenu_shows_the_checked_preset_at_both_widths(cx: &mut TestAppContext) {
    use crate::docmenu::{DocSub, ViewPreset};
    let (ws, cx) = open_with_text(cx, "# Parking\n\n## Head\n\nWords here.\n");
    let click = |cx: &mut VisualTestContext, id: &'static str| {
        let b = cx
            .debug_bounds(id)
            .unwrap_or_else(|| panic!("{id} is drawn"));
        cx.simulate_click(b.center(), gpui::Modifiers::none());
    };
    for (w, h) in [(1440., 900.), (390., 844.)] {
        draw(cx, &ws, (w, h));
        draw(cx, &ws, (w, h));
        ws.update(cx, |w, cx| {
            w.doc_menu = true;
            cx.notify();
        });
        draw(cx, &ws, (w, h));
        assert!(
            cx.debug_bounds("dm-view").is_some(),
            "{w}: the View row heads the menu"
        );
        for gone in [
            "dm-width",
            "dm-read",
            "dm-typewriter",
            "dm-focus",
            "dm-refs",
            "dm-on-top",
        ] {
            assert!(
                cx.debug_bounds(gone).is_none(),
                "{w}: {gone} left the top block"
            );
        }
        ws.update(cx, |w, cx| {
            w.doc_sub = Some(DocSub::View);
            cx.notify();
        });
        draw(cx, &ws, (w, h));
        draw(cx, &ws, (w, h));
        for row in [
            "dm-view-write",
            "dm-view-read",
            "dm-view-focus",
            "dm-view-width",
        ] {
            assert!(cx.debug_bounds(row).is_some(), "{w}: {row} in View ▸");
        }
        assert!(
            cx.debug_bounds("dm-view-refs").is_none(),
            "{w}: the references row left View ▸ with slice 12"
        );
        if crate::on_top::SUPPORTED {
            assert!(
                cx.debug_bounds("dm-view-on-top").is_some(),
                "{w}: Keep window on top inside View ▸"
            );
        }
        // Pick Read: reading on, menu shut.
        click(cx, "dm-view-read");
        cx.run_until_parked();
        draw(cx, &ws, (w, h));
        let (reading, shown, menu) =
            ws.read_with(cx, |x, _| (x.reading(), x.view_preset(), x.doc_menu));
        assert!(reading && shown == ViewPreset::Read, "{w}: Read picked");
        assert!(!menu, "{w}: picking Read shuts the menu");
        // Pick Focus: reading cleared, focus entered, menu shut by the entry.
        ws.update(cx, |x, cx| {
            x.doc_menu = true;
            x.doc_sub = Some(DocSub::View);
            cx.notify();
        });
        draw(cx, &ws, (w, h));
        draw(cx, &ws, (w, h));
        click(cx, "dm-view-focus");
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(500));
        cx.run_until_parked();
        draw(cx, &ws, (w, h));
        let (reading, focus, shown) =
            ws.read_with(cx, |x, _| (x.reading(), x.focus_mode.on(), x.view_preset()));
        assert!(
            !reading && focus && shown == ViewPreset::Focus,
            "{w}: Focus picked"
        );
        // Back to Write for the next width (and to leave focus mode cleanly).
        ws.update_in(cx, |x, window, cx| {
            x.set_view_preset(ViewPreset::Write, window, cx)
        });
        cx.run_until_parked();
        draw(cx, &ws, (w, h));
        let (reading, focus) = ws.read_with(cx, |x, _| (x.reading(), x.focus_mode.on()));
        assert!(!reading && !focus, "{w}: Write picked");
    }
}

/// UX slice 8 (B1) + P10: the ⋯ menu is eight rows — View ▸, Find, Connections, Note…,
/// Move to…, Share link…, Download, Delete — plus Outline on a phone when the note has
/// headings. Move returned so a phone (no sidebar row menu) can move a note; pin,
/// duplicate, child, new window, copy as Markdown, print and shortcuts stay out;
/// Copy as Markdown and Print live inside Download ▸ now (PDF/Print only where
/// printing runs).
#[gpui::test]
fn the_doc_menu_is_eight_rows_with_move_and_share_at_both_widths(cx: &mut TestAppContext) {
    use crate::docmenu::DocSub;
    let (ws, cx) = open_with_text(cx, "# Parking\n\n## Head\n\nWords here.\n");
    for (w, h) in [(1440., 900.), (390., 844.)] {
        draw(cx, &ws, (w, h));
        draw(cx, &ws, (w, h));
        ws.update(cx, |w, cx| {
            w.doc_menu = true;
            w.doc_sub = None;
            cx.notify();
        });
        draw(cx, &ws, (w, h));
        for row in [
            "dm-view",
            "dm-find",
            "dm-connections",
            "dm-note",
            "dm-move",
            "dm-share",
            "dm-download",
            "dm-delete",
        ] {
            assert!(cx.debug_bounds(row).is_some(), "{w}: {row} in the eight");
        }
        if w < 500. {
            assert!(
                cx.debug_bounds("dm-outline").is_some(),
                "{w}: Outline on the phone"
            );
        }
        for gone in [
            "dm-pin",
            "dm-child",
            "dm-window",
            "dm-copy",
            "dm-copy-md",
            "dm-print",
            "dm-shortcuts",
        ] {
            assert!(cx.debug_bounds(gone).is_none(), "{w}: {gone} left the menu");
        }
        // Download ▸ holds Markdown and Copy as Markdown, plus PDF and Print where
        // printing runs.
        ws.update(cx, |w, cx| {
            w.doc_sub = Some(DocSub::Download);
            cx.notify();
        });
        draw(cx, &ws, (w, h));
        draw(cx, &ws, (w, h));
        assert!(
            cx.debug_bounds("dm-md").is_some(),
            "{w}: Markdown in Download ▸"
        );
        assert!(
            cx.debug_bounds("dm-copy-md").is_some(),
            "{w}: Copy as Markdown in Download ▸"
        );
        if crate::printing::SUPPORTED {
            assert!(
                cx.debug_bounds("dm-pdf").is_some(),
                "{w}: PDF in Download ▸"
            );
            assert!(
                cx.debug_bounds("dm-print").is_some(),
                "{w}: Print in Download ▸"
            );
        } else {
            assert!(
                cx.debug_bounds("dm-pdf").is_none(),
                "{w}: no PDF without printing"
            );
            assert!(
                cx.debug_bounds("dm-print").is_none(),
                "{w}: no Print without printing"
            );
        }
        ws.update(cx, |w, cx| {
            w.doc_sub = None;
            w.doc_menu = false;
            cx.notify();
        });
    }
}

/// UX slice 12 (E2): references merge into the Connections panel's Links.
/// A note with backlinks draws no references foot at either width, the ⋯ menu
/// has no references row, and the panel still lists the linking note.
#[gpui::test]
fn a_linked_note_draws_no_references_foot_at_either_width(cx: &mut TestAppContext) {
    let files = [
        (
            "Parking".to_owned(),
            "# Parking\n\nQuotas everywhere.\n".to_owned(),
        ),
        (
            "Newsletter".to_owned(),
            "# Newsletter\n\nFirst para.\n\nSecond para links [[Parking]] here.\n".to_owned(),
        ),
    ];
    let (ws, cx) = open_files(cx, &files);
    // The startup listing is unparsed until loading ends; end it and re-list parsed, so
    // the listing's wiki scan names Newsletter as linking to Parking (the production path).
    ws.update(cx, |w, cx| {
        #[cfg(not(target_family = "wasm"))]
        w.store.end_loading(Vec::new());
        let listed = w.store.list();
        w.entries.set(listed);
        w.sort();
        cx.notify();
    });
    let parking = ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .find(|e| e.title == "Parking")
            .map(|e| e.id.clone())
            .expect("the linked-to note")
    });
    ws.update_in(cx, |w, window, cx| w.open(&parking, window, cx));
    for (w, h) in [(1440., 900.), (390., 844.)] {
        draw(cx, &ws, (w, h));
        draw(cx, &ws, (w, h));
        assert!(
            cx.debug_bounds("refs").is_none(),
            "{w}: no references foot under a note with backlinks"
        );
        assert!(
            cx.debug_bounds("refs-tab-back").is_none(),
            "{w}: no backlinks tab either"
        );
        assert!(
            cx.debug_bounds("dm-view-refs").is_none(),
            "{w}: no references row"
        );
    }
    // The panel's Links group carries the linking note (slice 11's home).
    draw(cx, &ws, (1440., 900.));
    ws.update(cx, |w, cx| {
        w.gx.note_connections = true;
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    assert!(
        cx.debug_bounds("gx-link-entry-0").is_some(),
        "the linking note has its card"
    );
}

/// Follow-up on slice 7: on a phone the ⋯ submenus drill into the same
/// panel (‹ back row on top) instead of opening beside it and overlapping the parent
/// menu — View, then Page width inside it, and Download alike. Esc steps back one
/// level at a time, and a touch-only phone shows no shortcut keycaps in the menu.
#[gpui::test]
fn compact_submenus_drill_in_without_overlapping_the_parent(cx: &mut TestAppContext) {
    use crate::docmenu::DocSub;
    let (ws, cx) = open_with_text(cx, "# Parking\n\n## Head\n\nWords here.\n");
    draw(cx, &ws, (390., 844.));
    touch_device(cx, false);
    draw(cx, &ws, (390., 844.));
    let click = |cx: &mut VisualTestContext, id: &'static str| {
        let b = cx
            .debug_bounds(id)
            .unwrap_or_else(|| panic!("{id} is drawn"));
        cx.simulate_click(b.center(), gpui::Modifiers::none());
    };
    let no_caps = |cx: &mut VisualTestContext| {
        for cap in [
            "menu-shortcut-\u{2318} + F",
            "menu-shortcut-Ctrl + F",
            "menu-shortcut-\u{2303} + \u{2325} + E",
            "menu-shortcut-Ctrl + Alt + E",
            "menu-shortcut-\u{2303} + \u{2325} + V",
        ] {
            assert!(cx.debug_bounds(cap).is_none(), "{cap}: no keycaps on touch");
        }
    };
    // The parent menu first.
    ws.update(cx, |w, cx| {
        w.doc_menu = true;
        cx.notify();
    });
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    assert!(
        cx.debug_bounds("dm-view").is_some(),
        "the parent menu's View row (doc_menu={}, more={:?})",
        ws.read_with(cx, |w, _| w.doc_menu),
        ws.read_with(cx, |w, _| w.more_btn_bounds.get())
    );
    assert!(cx.debug_bounds("dm-note").is_some(), "the parent menu");
    no_caps(cx);
    // Drill into View: the parent rows are swapped out, never overlapped.
    ws.update(cx, |w, cx| {
        w.doc_sub = Some(DocSub::View);
        cx.notify();
    });
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    assert!(
        cx.debug_bounds("dm-note").is_none(),
        "the parent panel is replaced, not overlapped"
    );
    assert!(
        cx.debug_bounds("dm-back").is_some(),
        "the back row heads it"
    );
    let write = cx
        .debug_bounds("dm-view-write")
        .expect("Write in the panel");
    assert!(
        write.origin.x >= px(0.) && write.right() <= px(390.) + px(0.5),
        "the drilled panel stays in the window: {write:?}"
    );
    no_caps(cx);
    // Esc steps back to the parent menu (which stays open).
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    draw(cx, &ws, (390., 844.));
    let (menu, sub) = ws.read_with(cx, |w, _| (w.doc_menu, w.doc_sub));
    assert!(
        menu && sub.is_none(),
        "Esc stepped back with the menu open: menu={menu} sub={sub:?}"
    );
    assert!(
        cx.debug_bounds("dm-note").is_some(),
        "Esc returned to the parent menu"
    );
    assert!(
        cx.debug_bounds("dm-view-write").is_none(),
        "and the View contents are gone"
    );
    // Drill through View into Page width, then back with the back row.
    ws.update(cx, |w, cx| {
        w.doc_sub = Some(DocSub::View);
        cx.notify();
    });
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    click(cx, "dm-view-width");
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    assert_eq!(
        ws.read_with(cx, |w, _| w.doc_sub),
        Some(DocSub::ViewWidth),
        "the width row drilled in"
    );
    let card = cx.debug_bounds("dm-width-panel").expect("the width cards");
    assert!(
        card.origin.x >= px(0.) && card.right() <= px(390.) + px(0.5),
        "the width cards stay in the window: {card:?}"
    );
    assert!(
        cx.debug_bounds("dm-view-write").is_none(),
        "Page width replaced the View contents"
    );
    assert!(
        cx.debug_bounds("dm-back").is_some(),
        "its back row heads it"
    );
    click(cx, "dm-back");
    draw(cx, &ws, (390., 844.));
    assert!(
        cx.debug_bounds("dm-view-write").is_some(),
        "the back row returned to the View contents"
    );
    assert!(cx.debug_bounds("dm-width-panel").is_none());
    // Download drills the same way.
    ws.update(cx, |w, cx| {
        w.doc_sub = Some(DocSub::Download);
        cx.notify();
    });
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    assert!(cx.debug_bounds("dm-md").is_some(), "Markdown in the panel");
    assert!(
        cx.debug_bounds("dm-view-write").is_none(),
        "Download replaced the View contents"
    );
    assert!(
        cx.debug_bounds("dm-download").is_none(),
        "and the parent rows are swapped out"
    );
    click(cx, "dm-back");
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    let (menu_open, sub_now) = ws.read_with(cx, |w, _| (w.doc_menu, w.doc_sub));
    assert!(
        cx.debug_bounds("dm-note").is_some(),
        "its back row returned to the parent menu (menu={menu_open} sub={sub_now:?})"
    );
}

/// The sidebar with its tree drawn, the keys on the window's root.
fn with_tree(cx: &mut VisualTestContext, ws: &Entity<Workspace>) {
    ws.update(cx, |w, cx| {
        w.sidebar_open = true;
        w.sidebar_auto_hidden = false;
        cx.notify();
    });
    for _ in 0..3 {
        draw(cx, ws, (1440., 900.));
    }
    ws.update_in(cx, |w, window, cx| window.focus(&w.focus.clone(), cx));
}

fn on_tree(cx: &mut VisualTestContext, ws: &Entity<Workspace>) -> bool {
    cx.update(|window, cx| ws.read(cx).tree_focus.is_focused(window))
}

fn press(cx: &mut VisualTestContext, ws: &Entity<Workspace>, key: &str) {
    cx.simulate_keystrokes(key);
    cx.run_until_parked();
    draw(cx, ws, (1440., 900.));
}

fn tab_to_tree(cx: &mut VisualTestContext, ws: &Entity<Workspace>) {
    for _ in 0..40 {
        press(cx, ws, "tab");
        if on_tree(cx, ws) {
            return;
        }
    }
    panic!("Tab never reached the tree");
}

fn row_titled(cx: &mut VisualTestContext, ws: &Entity<Workspace>, title: &str) -> String {
    ws.read_with(cx, |w, _| {
        w.sidebar_model
            .rows
            .iter()
            .find(|r| &*r.title == title)
            .map(|r| r.id.clone())
            .unwrap_or_else(|| panic!("no row {title}"))
    })
}

/// The tree is one Tab stop: unfolding a folder adds rows and their buttons, and no stop.
#[gpui::test]
fn the_sidebar_tree_is_one_tab_stop(cx: &mut TestAppContext) {
    let (ws, cx, _dir) = open_in_subfolder(cx);
    with_tree(cx, &ws);
    let count = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            let (part, tree) = {
                let w = ws.read(cx);
                (w.parts.sidebar.clone(), w.tree_focus.clone())
            };
            let stops = crate::design::focus::stops(Some(&part), window);
            assert_eq!(stops.iter().filter(|s| **s == tree).count(), 1, "the tree");
            stops.len()
        })
    };
    ws.update(cx, |w, cx| {
        w.expanded.clear();
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    let (shut, rows_shut) = (
        count(cx),
        ws.read_with(cx, |w, _| w.sidebar_model.rows.len()),
    );
    ws.update(cx, |w, cx| {
        let folders: Vec<_> = w
            .entries
            .iter()
            .filter(|e| e.meta.folder.is_some())
            .map(crate::store::Entry::key)
            .collect();
        w.expanded.extend(folders);
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    assert!(
        ws.read_with(cx, |w, _| w.sidebar_model.rows.len()) > rows_shut,
        "there are more rows"
    );
    assert_eq!(count(cx), shut, "a row or its buttons added a Tab stop");
}

/// Tab comes to the tree on the open note's row, also after the arrows had walked elsewhere.
#[gpui::test]
fn tab_lands_on_the_open_notes_row(cx: &mut TestAppContext) {
    let (ws, cx, _dir) = open_in_subfolder(cx);
    with_tree(cx, &ws);
    let open = ws.read_with(cx, |w, _| w.current.clone().expect("a note is open"));
    tab_to_tree(cx, &ws);
    assert_eq!(
        ws.read_with(cx, |w, _| w.tree_lit.clone()),
        Some(open.clone())
    );
    assert!(cx.debug_bounds("sidebar-label-focused").is_some(), "ringed");
    press(cx, &ws, "up");
    assert_ne!(
        ws.read_with(cx, |w, _| w.tree_lit.clone()),
        Some(open.clone())
    );
    press(cx, &ws, "tab");
    assert!(!on_tree(cx, &ws), "one Tab leaves the tree");
    assert_eq!(ws.read_with(cx, |w, _| w.tree_lit.clone()), None);
    press(cx, &ws, "shift-tab");
    assert!(on_tree(cx, &ws), "and ⇧Tab comes back");
    assert_eq!(ws.read_with(cx, |w, _| w.tree_lit.clone()), Some(open));
}

/// APG's type-ahead: a letter goes to the next row starting with it, round the end. The window's
/// root leaves letters alone.
#[gpui::test]
fn a_letter_jumps_along_the_tree(cx: &mut TestAppContext) {
    let files: Vec<(String, String)> = ["Apple", "Banana", "Berry"]
        .map(|n| (n.to_owned(), format!("# {n}\n\nWords.\n")))
        .to_vec();
    let (ws, cx) = open_files(cx, &files);
    with_tree(cx, &ws);
    let [banana, berry] = ["Banana", "Berry"].map(|t| row_titled(cx, &ws, t));
    press(cx, &ws, "b");
    assert_eq!(ws.read_with(cx, |w, _| w.tree_cursor.clone()), None);
    tab_to_tree(cx, &ws);
    ws.update(cx, |w, _| w.tree_cursor = Some(banana.clone()));
    press(cx, &ws, "b");
    assert_eq!(
        ws.read_with(cx, |w, _| w.tree_lit.clone()),
        Some(berry.clone())
    );
    press(cx, &ws, "shift-b");
    assert_eq!(ws.read_with(cx, |w, _| w.tree_lit.clone()), Some(banana));
}

/// The row's + and … from the keyboard: ⇧F10 opens the row's menu, and Esc gives the keys back.
#[gpui::test]
fn shift_f10_opens_the_tree_rows_menu_and_returns(cx: &mut TestAppContext) {
    let (ws, cx, _dir) = open_in_subfolder(cx);
    with_tree(cx, &ws);
    tab_to_tree(cx, &ws);
    let at = ws.read_with(cx, |w, _| w.tree_lit.clone().expect("a row is lit"));
    press(cx, &ws, "shift-f10");
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        ws.read_with(cx, |w, _| w.row_menu.as_ref().map(|m| m.id.clone())),
        Some(at.clone())
    );
    press(cx, &ws, "escape");
    draw(cx, &ws, (1440., 900.));
    assert!(ws.read_with(cx, |w, _| w.row_menu.is_none()));
    assert!(on_tree(cx, &ws), "the tree has the keys again");
    assert_eq!(ws.read_with(cx, |w, _| w.tree_lit.clone()), Some(at));
}

/// ↩ on a folder opens its page and the keys stay on the tree, so Tab goes on from it.
#[gpui::test]
fn return_on_a_folder_keeps_the_keys_on_the_tree(cx: &mut TestAppContext) {
    let (ws, cx, _dir) = open_in_subfolder(cx);
    with_tree(cx, &ws);
    tab_to_tree(cx, &ws);
    let essays = row_titled(cx, &ws, "Essays");
    ws.update(cx, |w, cx| {
        w.tree_cursor = Some(essays.clone());
        cx.notify();
    });
    press(cx, &ws, "enter");
    assert_eq!(
        ws.read_with(cx, |w, _| w.folder_current.clone()),
        Some(essays)
    );
    assert!(on_tree(cx, &ws));
}

/// The note on screen always has its row in the tree, also a new one in a folder that says "Show n
/// more"; the number counts the others.
#[gpui::test]
fn the_open_note_is_never_under_show_more(cx: &mut TestAppContext) {
    let (ws, cx) = open_files(
        cx,
        &[
            ("Essays/A".to_owned(), "# A\n\nOne.\n".to_owned()),
            ("Essays/B".to_owned(), "# B\n\nTwo.\n".to_owned()),
            (
                ".delu/folder-order".to_owned(),
                "Essays\nEssays/*\nEssays/A.md\n".to_owned(),
            ),
        ],
    );
    let essays = ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .find(|e| e.meta.folder.is_some() && e.title == "Essays")
            .map(|e| e.key())
            .expect("the folder")
    });
    cx.update(|window, app| {
        ws.update(app, |w, cx| {
            w.sidebar_open = true;
            let place = crate::fresh_note::FreshPlace::In(Some(essays));
            w.open_fresh(place, window, cx);
        })
    });
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    cx.simulate_input("H");
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    ws.read_with(cx, |w, _| {
        let rows = &w.sidebar_model.rows;
        let open = w.current.as_deref().expect("the note is made");
        assert!(rows.iter().any(|r| r.id == open), "its row is there");
        let more = rows.iter().find(|r| r.hidden.is_some());
        assert_eq!(more.map(|r| r.title.as_ref()), Some("Show 1 more"));
    });
}

/// The way out of Settings says "note" only when it leads to one.
#[gpui::test]
fn settings_says_back_to_note_only_from_a_note(cx: &mut TestAppContext) {
    let (ws, cx) = open_files(cx, &[("Essays/A".to_owned(), "# A\n\nOne.\n".to_owned())]);
    draw(cx, &ws, (1280., 800.));
    let label = |cx: &mut VisualTestContext| {
        ws.update(cx, |w, cx| {
            w.open_settings(crate::settings::Page::General, cx)
        });
        cx.run_until_parked();
        draw(cx, &ws, (1280., 800.));
        ws.read_with(cx, |w, _| w.settings_back_label())
    };
    assert_eq!(label(cx), "Back to note");
    cx.update(|window, app| {
        ws.update(app, |w, cx| {
            w.close_surface(window, cx);
        })
    });
    // the step back is taken after the event that asked for it
    cx.run_until_parked();
    cx.update(|window, app| {
        ws.update(app, |w, cx| {
            let folder = w.entries.iter().find(|e| e.title == "Essays");
            let folder = folder.map(|e| e.key()).expect("the folder");
            w.open_folder(&folder, window, cx);
        })
    });
    cx.run_until_parked();
    draw(cx, &ws, (1280., 800.));
    assert_eq!(label(cx), "Back");
}
