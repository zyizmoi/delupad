//! Palette, command routing, doc menus and second presses.
//!
//! Tests moved verbatim from `app::render_tests`; library data is temporary.

use super::{
    SIZES, draw, full_return_press, note_markdown, note_snapshot, open, open_files, open_page,
    open_with_note, open_with_text, open_with_two_notes, second_press_closes,
    second_press_closes_by,
};
use crate::app::{View, Workspace};
use crate::delu_graph::ui::Mode;
use crate::settings::Page;
use gpui::{Entity, TestAppContext, VisualTestContext, point, px};

/// Return in the command panel picks the row and closes it; that press's
/// tail and held repeat must not edit the note it lands on.
#[gpui::test]
fn return_in_the_command_panel_never_reaches_the_note(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(
        cx,
        "# Parking\n\nCities copy the same parking quota from each other.\n",
    );
    draw(cx, &ws, (1440., 900.));
    ws.update_in(cx, |w, window, cx| w.open_search(window, cx));
    draw(cx, &ws, (1440., 900.));
    draw(cx, &ws, (1440., 900.));
    cx.simulate_input("Parking");
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    assert!(
        ws.read_with(cx, |w, _| w.search_open),
        "setup: the panel is open"
    );
    let (plain0, gen0, bytes0) = note_snapshot(&ws, cx);
    full_return_press(&ws, cx, (1440., 900.));
    assert!(
        ws.read_with(cx, |w, _| !w.search_open),
        "the panel closed on Return"
    );
    let (plain1, gen1, bytes1) = note_snapshot(&ws, cx);
    assert_eq!(
        plain1, plain0,
        "the panel's Return left the note text alone"
    );
    assert_eq!(gen1, gen0, "the panel's Return made no edit step");
    assert_eq!(bytes1, bytes0, "the file is byte for byte the same");
}

#[gpui::test]
fn palette_draws(cx: &mut TestAppContext) {
    let (ws, cx) = open(cx);
    for s in SIZES {
        ws.update(cx, |w, cx| {
            w.search_open = true;
            cx.notify();
        });
        draw(cx, &ws, s);
        ws.update(cx, |w, cx| {
            w.search_open = false;
            cx.notify();
        });
    }
}

/// UX slice 3 (H): the palette opens with an empty query (F05 regression), notes first,
/// then the frequent-eight commands; ">" lists every command, a typed word still finds
/// commands outside the eight. The prefixes stand once: chips on the phone, the foot on desktop.
#[gpui::test]
fn the_palette_defaults_to_notes_with_the_frequent_eight_tail(cx: &mut TestAppContext) {
    use crate::delu_palette::{COMMANDS, Row};
    let (ws, cx) = open_with_note(cx);
    for size in [(390., 844.), (1440., 900.)] {
        draw(cx, &ws, size);
        ws.update_in(cx, |w, window, cx| w.open_search(window, cx));
        draw(cx, &ws, size);
        let rows = ws.read_with(cx, |w, cx| {
            assert_eq!(w.search.read(cx).text, "", "the query starts empty");
            w.palette_rows(cx).to_vec()
        });
        assert!(
            matches!(rows.first(), Some(Row::Note(_))),
            "a note is first at {size:?}: {rows:?}"
        );
        let cmds: Vec<&str> = rows
            .iter()
            .filter_map(|r| match r {
                Row::Command(c) => Some(COMMANDS[*c].title),
                _ => None,
            })
            .collect();
        assert_eq!(
            cmds,
            [
                "Check me",
                "New note",
                "Find in note",
                "Focus mode",
                "Connections of this note",
                "Open graph",
                "Open settings",
                "Link to a note",
            ],
            "the frequent-eight tail at {size:?}"
        );
        let last_note = rows
            .iter()
            .rposition(|r| matches!(r, Row::Note(_) | Row::Folder(_)))
            .expect("a note row");
        let first_cmd = rows
            .iter()
            .position(|r| matches!(r, Row::Command(_)))
            .expect("a command row");
        assert!(last_note < first_cmd, "notes before commands at {size:?}");
        let phone = size.0 < 500.;
        assert_eq!(
            cx.debug_bounds("pal-chips").is_some(),
            phone,
            "the chips row at {size:?}"
        );
        assert_eq!(
            cx.debug_bounds("chip-hide").is_some(),
            phone,
            "a keyboard to hide at {size:?}"
        );
        ws.update_in(cx, |w, window, cx| w.close_search(window, cx));
    }
    // ">" lists them all; a typed word still finds commands outside the eight
    ws.update_in(cx, |w, window, cx| {
        w.open_search(window, cx);
        w.search.update(cx, |f, cx| f.set_text(">", cx));
    });
    let rows = ws.read_with(cx, |w, cx| w.palette_rows(cx).to_vec());
    // New child note is for a note in the old format; the open one is Markdown
    assert!(
        !rows.iter().any(
            |r| matches!(r, Row::Command(c) if COMMANDS[*c].act == crate::delu_palette::Act::Child)
        ),
        "no child note under a Markdown note"
    );
    assert_eq!(
        rows.len(),
        COMMANDS.len()
            - 1
            - usize::from(!crate::on_top::SUPPORTED)
            - usize::from(!crate::printing::SUPPORTED)
            - usize::from(!crate::quick_note::NEW_WINDOWS),
        "'>' lists every command this platform offers"
    );
    assert!(rows.iter().all(|r| matches!(r, Row::Command(_))));
    ws.update(cx, |w, cx| {
        w.search.update(cx, |f, cx| f.set_text("Trash", cx))
    });
    let rows = ws.read_with(cx, |w, cx| w.palette_rows(cx).to_vec());
    assert!(
        rows.iter()
            .any(|r| matches!(r, Row::Command(c) if COMMANDS[*c].title == "Trash")),
        "typed Trash still finds its command"
    );
}

/// Item 46: typing an exact page name ("Today", "Inbox") puts that page's
/// command first, ahead of loosely matching notes Enter would otherwise open.
#[gpui::test]
fn an_exact_page_name_comes_first_in_the_palette(cx: &mut TestAppContext) {
    use crate::delu_palette::{COMMANDS, Row};
    let files = [
        (
            "October".to_owned(),
            "# October\n\ntoday we walked the harbour\n".to_owned(),
        ),
        (
            "Inbox thoughts".to_owned(),
            "# Inbox thoughts\n\nsomewhere to start\n".to_owned(),
        ),
    ];
    let (ws, cx) = open_files(cx, &files);
    draw(cx, &ws, (1440., 900.));
    for (q, title) in [("Today", "Go to Today"), ("Inbox", "Go to Inbox")] {
        ws.update_in(cx, |w, window, cx| {
            w.open_search(window, cx);
            w.search.update(cx, |f, cx| f.set_text(q, cx));
        });
        let rows = ws.read_with(cx, |w, cx| w.palette_rows(cx).to_vec());
        assert!(
            matches!(&rows[0], Row::Command(c) if COMMANDS[*c].title == title),
            "{q}: first row is {title}: {:?}",
            rows.iter()
                .map(|r| match r {
                    Row::Command(c) => COMMANDS[*c].title,
                    Row::Note(_) => "note",
                    Row::Folder(_) => "folder",
                    Row::Tag(_) => "tag",
                })
                .collect::<Vec<_>>()
        );
        ws.update_in(cx, |w, window, cx| w.close_search(window, cx));
    }
}

/// UX slice 3 (H): "Find in note" runs the note's own find (the Cmd the ⋯ menu and ⌘F use).
#[gpui::test]
fn find_in_note_runs_from_the_palette(cx: &mut TestAppContext) {
    use crate::delu_palette::{COMMANDS, Row};
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1440., 900.));
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| {
            w.open_search(window, cx);
            w.search.update(cx, |f, cx| f.set_text("Find in note", cx));
            let ix = w
                .palette_rows(cx)
                .iter()
                .position(|r| matches!(r, Row::Command(c) if COMMANDS[*c].title == "Find in note"))
                .expect("Find in note is listed");
            w.run_palette_row(ix, window, cx);
        })
    });
    cx.run_until_parked();
    ws.read_with(cx, |w, cx| {
        assert!(!w.search_open, "the palette closed");
        assert!(
            w.editor
                .as_ref()
                .is_some_and(|ed| ed.read(cx).find.is_some()),
            "the note's find bar opened"
        );
    });
}

/// UX slice 8 (B1): rows the ⋯ menu lost run from the palette — Pin or unpin this note pins
/// the open note, Keyboard shortcuts opens the shortcuts page.
#[gpui::test]
fn pin_and_shortcuts_run_from_the_palette(cx: &mut TestAppContext) {
    use crate::delu_palette::{COMMANDS, Row};
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1440., 900.));
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| {
            w.open_search(window, cx);
            w.search.update(cx, |f, cx| f.set_text("Pin or unpin this note", cx));
            let ix = w
                .palette_rows(cx)
                .iter()
                .position(|r| matches!(r, Row::Command(c) if COMMANDS[*c].title == "Pin or unpin this note"))
                .expect("Pin or unpin this note is listed");
            w.run_palette_row(ix, window, cx);
        })
    });
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    let pinned = ws.read_with(cx, |w, _| {
        w.current
            .as_ref()
            .and_then(|id| w.entries.iter().find(|e| &e.id == id))
            .is_some_and(|e| e.meta.pinned)
    });
    assert!(pinned, "Pin or unpin this note pinned the open note");
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| {
            w.open_search(window, cx);
            w.search
                .update(cx, |f, cx| f.set_text("Keyboard shortcuts", cx));
            let ix = w
                .palette_rows(cx)
                .iter()
                .position(
                    |r| matches!(r, Row::Command(c) if COMMANDS[*c].title == "Keyboard shortcuts"),
                )
                .expect("Keyboard shortcuts is listed");
            w.run_palette_row(ix, window, cx);
        })
    });
    cx.run_until_parked();
    ws.read_with(cx, |w, _| {
        assert!(w.shortcuts, "Keyboard shortcuts opened the shortcuts page");
    });
}

/// UX slice 7 (A): the View preset commands run from the palette (Write clears
/// reading + focus, Read sets reading), and their key caps hide on a touch-only
/// phone's full-screen palette while staying on the desktop dialog.
#[gpui::test]
fn the_view_preset_commands_run_from_the_palette_without_phone_keycaps(cx: &mut TestAppContext) {
    use crate::delu_palette::{COMMANDS, Row};
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1440., 900.));
    // Desktop: caps drawn for a preset row.
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| {
            w.open_search(window, cx);
            w.search.update(cx, |f, cx| f.set_text("Focus mode", cx));
        })
    });
    draw(cx, &ws, (1440., 900.));
    let cap: &'static str = if cx.debug_bounds("pal-cap-\u{2318}").is_some() {
        "pal-cap-\u{2318}"
    } else {
        "pal-cap-Ctrl"
    };
    assert!(
        cx.debug_bounds(cap).is_some(),
        "desktop draws the Focus mode caps ({cap})"
    );
    ws.update_in(cx, |w, window, cx| w.close_search(window, cx));
    // Phone: the same row draws no caps.
    draw(cx, &ws, (390., 844.));
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| {
            w.open_search(window, cx);
            w.search.update(cx, |f, cx| f.set_text("Focus mode", cx));
        })
    });
    draw(cx, &ws, (390., 844.));
    assert!(
        cx.debug_bounds(cap).is_none(),
        "a touch-only phone hides the key caps ({cap})"
    );
    ws.update_in(cx, |w, window, cx| w.close_search(window, cx));
    // Run Read, then Write, from ">" rows at desktop width.
    draw(cx, &ws, (1440., 900.));
    for (query, reading) in [("Read", true), (">Write", false)] {
        cx.update(|window, cx| {
            ws.update(cx, |w, cx| {
                w.open_search(window, cx);
                w.search.update(cx, |f, cx| f.set_text(query, cx));
                let ix = w
                    .palette_rows(cx)
                    .iter()
                    .position(|r| {
                        matches!(r, Row::Command(c) if COMMANDS[*c].title == query.trim_start_matches('>'))
                    })
                    .unwrap_or_else(|| panic!("{query} is listed"));
                w.run_palette_row(ix, window, cx);
            })
        });
        cx.run_until_parked();
        draw(cx, &ws, (1440., 900.));
        assert_eq!(
            ws.read_with(cx, |w, _| w.reading()),
            reading,
            "{query} from the palette"
        );
    }
}

/// ⌘K then typing at once: every letter lands in the palette's field, not in the note behind it
/// (audit 17: "parkng" arrived as "rkng").
#[gpui::test]
fn the_palette_takes_the_keys_from_the_first_frame(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1360., 900.));
    let before = ws.read_with(cx, note_markdown);
    // the keyboard: ⌘K, then six letters with no frame between them
    cx.simulate_keystrokes("cmd-k");
    cx.simulate_keystrokes("p a r k n g");
    ws.read_with(cx, |w, cx| {
        assert!(w.search_open, "the palette is open");
        assert_eq!(w.search.read(cx).text, "parkng", "no keystroke is dropped");
    });
    // the sidebar row's search too (it dispatches the same action, from the row's own handler)
    ws.update_in(cx, |w, window, cx| w.close_search(window, cx));
    ws.update_in(cx, |w, window, cx| w.open_search(window, cx));
    cx.simulate_keystrokes("p a r k n g");
    ws.read_with(cx, |w, cx| {
        assert_eq!(w.search.read(cx).text, "parkng", "from the row")
    });
    // nothing of it reached the note
    ws.update_in(cx, |w, window, cx| w.close_search(window, cx));
    cx.run_until_parked();
    let after = ws.read_with(cx, note_markdown);
    assert_eq!(before, after, "the note is untouched");
}

/// The sidebar's search row is a control: the palette opens on the press, not on a completed click.
#[gpui::test]
fn the_sidebar_search_row_opens_the_palette_on_press(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1440., 900.));
    let row = cx
        .debug_bounds("dl-search")
        .expect("the sidebar's search row")
        .center();
    cx.simulate_mouse_down(row, gpui::MouseButton::Left, gpui::Modifiers::none());
    ws.read_with(cx, |w, _| {
        assert!(w.search_open, "the press opened the palette")
    });
    cx.simulate_mouse_up(row, gpui::MouseButton::Left, gpui::Modifiers::none());
}

/// The sidebar's search box keeps its key hint inside at any sidebar width with the longer
/// Linux and Windows label: the words are what shorten.
#[gpui::test]
fn the_sidebar_search_hint_stays_inside_its_box(cx: &mut TestAppContext) {
    use crate::shortcuts::{KeyHints, set_key_hints_for_test};
    set_key_hints_for_test(Some(KeyHints::Pc));
    assert_eq!(crate::shortcuts::keys("\u{2318}K"), "Ctrl+K");
    let (ws, cx) = open_with_note(cx);
    let mut hint_width = None;
    for width in [crate::theme::SIDEBAR_MIN, crate::theme::SIDEBAR_WIDTH, 400.] {
        ws.update(cx, |w, cx| {
            w.sidebar_width = width;
            cx.notify();
        });
        draw(cx, &ws, (1440., 900.));
        let row = cx.debug_bounds("dl-search").expect("the search box");
        let words = cx.debug_bounds("dl-search-words").expect("its words");
        let hint = cx.debug_bounds("dl-search-keys").expect("its key hint");
        assert!(
            words.right() <= hint.left(),
            "{width}: the words {words:?} run into the hint {hint:?}"
        );
        // the box's own padding and border
        assert!(
            hint.right() <= row.right() - px(6.),
            "{width}: the hint {hint:?} leaves the box {row:?}"
        );
        assert_eq!(
            *hint_width.get_or_insert(hint.size.width),
            hint.size.width,
            "{width}: the hint is never squeezed"
        );
    }
    set_key_hints_for_test(None);
}

/// A press that moves a few pixels still gets the palette: the keys typed in the same tick go to
/// its field, never to the note under the sidebar.
#[gpui::test]
fn a_press_that_moves_still_opens_the_palette_from_the_sidebar(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1440., 900.));
    let before = ws.read_with(cx, note_markdown);
    let row = cx
        .debug_bounds("dl-search")
        .expect("the sidebar's search row")
        .center();
    cx.simulate_mouse_down(row, gpui::MouseButton::Left, gpui::Modifiers::none());
    let moved = row + gpui::point(px(3.), px(0.));
    cx.simulate_mouse_move(
        moved,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    cx.simulate_mouse_up(moved, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_keystrokes("w a l k");
    ws.read_with(cx, |w, cx| {
        assert!(w.search_open, "the moved press still opened the palette");
        assert_eq!(
            w.search.read(cx).text,
            "walk",
            "the keys went into the palette"
        );
    });
    cx.run_until_parked();
    assert_eq!(
        ws.read_with(cx, note_markdown),
        before,
        "the note is untouched"
    );
}

/// QA 52 F1: the palette is a modal layer, so Tab and ⇧Tab stay among its own controls (before,
/// they walked into the top bar and the sidebar), and Esc closes it from wherever they are.
#[gpui::test]
fn the_palette_traps_tab_and_esc_closes_it(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1360., 900.));
    cx.simulate_keystrokes("cmd-k");
    draw(cx, &ws, (1360., 900.));
    ws.read_with(cx, |w, _| assert!(w.search_open, "the palette is open"));
    for step in 0..6 {
        cx.simulate_keystrokes("tab");
        let inside = cx.update(|window, cx| {
            ws.read_with(cx, |w, _| {
                w.palette_scope.handle.contains_focused(window, cx)
            })
        });
        assert!(inside, "Tab step {step} left the palette");
    }
    cx.simulate_keystrokes("shift-tab");
    let back_inside = cx.update(|window, cx| {
        ws.read_with(cx, |w, _| {
            w.palette_scope.handle.contains_focused(window, cx)
        })
    });
    assert!(back_inside, "⇧Tab stayed in the palette too");
    // Esc, with the focus on a control the field's own Cancel never sees
    cx.simulate_keystrokes("escape");
    draw(cx, &ws, (1360., 900.));
    ws.read_with(cx, |w, _| assert!(!w.search_open, "Esc closes the palette"));
}

/// ⌘K opens the palette whatever has (or lacks) the focus: a stale focus (the toast's Undo button, gone
/// once clicked) or none at all (a fresh load) leaves the window root as the dispatch path, and the
/// workspace's own listeners are not on it.
#[gpui::test]
fn palette_key_works_with_no_focus_or_a_stale_one(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1360., 900.));
    // 1. nothing focused
    cx.update(|window, cx| window.blur(cx));
    cx.simulate_keystrokes("cmd-k");
    ws.read_with(cx, |w, _| assert!(w.search_open, "no focus"));
    ws.update_in(cx, |w, window, cx| w.close_search(window, cx));
    // 2. a focus handle nothing draws
    let stale = cx.update(|window, cx| {
        let h = cx.focus_handle();
        window.focus(&h, cx);
        h
    });
    cx.simulate_keystrokes("cmd-k");
    ws.read_with(cx, |w, _| assert!(w.search_open, "stale focus"));
    drop(stale);
}

/// The palette's "New note" makes a note from any page, the Trash included (QA 42).
#[gpui::test]
fn the_palettes_new_note_works_on_the_trash_page(cx: &mut TestAppContext) {
    use crate::delu_palette::Row;
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1360., 900.));
    open_page(&ws, cx, "trash", true);
    draw(cx, &ws, (1360., 900.));
    let before = ws.read_with(cx, |w, _| w.entries.len());
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| {
            w.open_search(window, cx);
            w.search.update(cx, |f, cx| f.set_text("New note", cx));
            let ix = w
                .palette_rows(cx)
                .iter()
                .position(|r| matches!(r, Row::Command(c) if crate::delu_palette::COMMANDS[*c].title == "New note"))
                .expect("the command is listed");
            w.run_palette_row(ix, window, cx);
        })
    });
    cx.run_until_parked();
    draw(cx, &ws, (1360., 900.));
    cx.simulate_input("a");
    cx.run_until_parked();
    ws.read_with(cx, |w, _| {
        assert_eq!(w.entries.len(), before + 1, "a note was made");
        assert!(w.current.is_some(), "and it is open");
    });
}

/// Every palette command runs from the Trash, the Graph and Settings: closing the palette gives the
/// focus to the workspace root (not the hidden editor), so dispatched actions find their handlers.
#[gpui::test]
fn every_palette_command_runs_from_trash_graph_and_settings(cx: &mut TestAppContext) {
    use crate::delu_palette::{COMMANDS, CmdCtx, Row};
    let note = (
        "Essays/Parking".to_owned(),
        "# Parking\n\nWords.\n".to_owned(),
    );
    let (ws, cx) = open_files(cx, &[note]);
    draw(cx, &ws, (1360., 900.));
    // what acts on a note or a folder is listed on both, and so is not lost to the pages below
    let (note, folder) = ws.read_with(cx, |w, _| {
        let id = |title: &str| {
            let e = w.entries.iter().find(|e| e.title == title);
            e.map(|e| e.id.clone()).expect("it is listed")
        };
        (id("Parking"), id("Essays"))
    });
    for (what, id) in [("folder", &folder), ("note", &note)] {
        ws.update_in(cx, |w, window, cx| w.open(id, window, cx));
        draw(cx, &ws, (1360., 900.));
        for (c, cmd) in COMMANDS.iter().enumerate() {
            if cmd.ctx() != CmdCtx::Folder {
                continue;
            }
            let listed = ws.update_in(cx, |w, window, cx| {
                w.open_search(window, cx);
                w.search.update(cx, |f, cx| f.set_text(cmd.title, cx));
                let listed = w.palette_rows(cx).contains(&Row::Command(c));
                w.close_search(window, cx);
                listed
            });
            assert!(listed, "{} on a {what}", cmd.title);
        }
    }
    for page in ["trash", "graph", "settings"] {
        for (c, cmd) in COMMANDS.iter().enumerate() {
            open_page(&ws, cx, page, true);
            draw(cx, &ws, (1360., 900.));
            let sidebar = ws.read_with(cx, |w, _| w.sidebar_open);
            let listed = cx.update(|window, cx| {
                ws.update(cx, |w, cx| {
                    w.open_search(window, cx);
                    w.search.update(cx, |f, cx| f.set_text(cmd.title, cx));
                    let rows = w.palette_rows(cx);
                    let at = rows
                        .iter()
                        .position(|r| matches!(r, Row::Command(i) if *i == c));
                    if cmd.ctx() != crate::delu_palette::CmdCtx::Always {
                        assert!(
                            at.is_none(),
                            "{} needs a note or a folder, from {page}",
                            cmd.title
                        );
                        w.close_search(window, cx);
                        return false;
                    }
                    w.run_palette_row(at.expect("the command is listed"), window, cx);
                    true
                })
            });
            if !listed {
                continue;
            }
            cx.run_until_parked();
            let at = format!("{} from {page}", cmd.title);
            ws.read_with(cx, |w, _| match cmd.title {
                "Toggle sidebar" => assert_ne!(w.sidebar_open, sidebar, "{at}"),
                "Open settings" | "Settings" => assert_eq!(w.view, View::Settings, "{at}"),
                _ => {}
            });
            // the palette is closed and the focus is not left in the hidden editor
            ws.read_with(cx, |w, _| assert!(!w.search_open, "{at}"));
        }
    }
}

/// QA 55: the palette has "Go back" and "Go forward", each named by the place it goes to, and
/// running it is a history step (DESIGN.md 10b).
#[gpui::test]
fn the_palette_goes_back_and_forward_by_name(cx: &mut TestAppContext) {
    use crate::delu_palette::{Act, COMMANDS, Row};
    let (ws, cx) = open_with_two_notes(cx);
    draw(cx, &ws, (1440., 900.));
    // the library opens its first note by name ("Newsletter" sorts before "Parking"); open the
    // other, so Back has somewhere to go
    let parking = ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .find(|e| e.title == "Parking")
            .map(|e| e.id.clone())
            .expect("the other note")
    });
    ws.update_in(cx, |w, window, cx| w.open(&parking, window, cx));
    draw(cx, &ws, (1440., 900.));
    ws.read_with(cx, |w, cx| {
        assert_eq!(w.palette_dest(Act::Back).as_deref(), Some("Newsletter"));
        assert_eq!(w.palette_dest(Act::Forward), None);
        assert!(w.palette_dest(Act::Graph).is_none());
        let _ = cx;
    });
    // typing the command's name lists it, with the place under it
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| {
            w.open_search(window, cx);
            w.search.update(cx, |f, cx| f.set_text("go back", cx));
            let rows = w.palette_rows(cx);
            let ix = rows
                .iter()
                .position(|r| matches!(r, Row::Command(c) if COMMANDS[*c].title == "Go back"))
                .expect("Go back is a command row");
            w.run_palette_row(ix, window, cx);
        });
    });
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    ws.read_with(cx, |w, cx| {
        let open = w
            .current
            .as_deref()
            .and_then(|id| w.entries.iter().find(|e| e.id == id))
            .map(|e| e.title.as_str());
        assert_eq!(
            open,
            Some("Newsletter"),
            "Go back returned to the first note"
        );
        let _ = cx;
    });
    // and Forward now names the note it left
    ws.read_with(cx, |w, cx| {
        assert_eq!(w.palette_dest(Act::Forward).as_deref(), Some("Parking"));
        let _ = cx;
    });
}

/// The note's ⋯ menu, opened with the caret in the note, takes the keys: ↑ ↓ move its highlight, as
/// the sidebar's right-click menu does (QA 29).
#[gpui::test]
fn the_doc_menu_takes_the_arrow_keys_from_the_note(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1360., 900.));
    ws.update(cx, |w, cx| {
        w.doc_menu = true;
        cx.notify();
    });
    draw(cx, &ws, (1360., 900.));
    cx.run_until_parked();
    assert!(
        cx.update(|window, _| crate::design::menu::menu_has_focus(window)),
        "the menu has the focus"
    );
}

/// Esc on the ⋯ menu gives the caret back to the note: a typed key inserts (QA 32).
#[gpui::test]
fn escape_on_the_doc_menu_returns_the_caret_to_the_note(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1360., 900.));
    ws.update(cx, |w, cx| {
        w.doc_menu = true;
        cx.notify();
    });
    draw(cx, &ws, (1360., 900.));
    cx.run_until_parked();
    assert!(cx.update(|window, _| crate::design::menu::menu_has_focus(window)));
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    draw(cx, &ws, (1360., 900.));
    cx.run_until_parked();
    assert!(!ws.read_with(cx, |w, _| w.doc_menu), "Esc shuts the menu");
    let in_note = cx.update(|window, cx| {
        ws.read(cx)
            .editor
            .as_ref()
            .is_some_and(|e| e.read(cx).focus.is_focused(window))
    });
    assert!(in_note, "the caret is back in the note");
}

/// With the Graph open, a key typed into the sidebar's rename field is the field's, not a Graph
/// shortcut (T, P, A, D, 1 to 8): "Talent" stays "Talent" (QA 32).
#[gpui::test]
fn the_graph_shortcuts_leave_a_rename_field_alone(cx: &mut TestAppContext) {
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
    ws.update(cx, |w, cx| {
        w.gx_open(crate::delu_graph::ui::Mode::Graph, cx)
    });
    draw(cx, &ws, (1360., 900.));
    cx.update(|window, cx| ws.update(cx, |w, cx| w.start_rename(&id, window, cx)));
    draw(cx, &ws, (1360., 900.));
    let mask = ws.read_with(cx, |w, _| w.gx.mask);
    cx.simulate_keystrokes("t a l e n t 1");
    cx.run_until_parked();
    ws.read_with(cx, |w, _| {
        assert_eq!(w.gx.mask, mask, "T and 1 did not toggle the Graph's chips");
    });
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    let t = ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .find(|e| e.id == id)
            .map(|e| e.title.clone())
    });
    assert_eq!(t.as_deref(), Some("talent1"));
}

/// "/" in the Graph puts the caret in "Find a note", and its keys are its own; Esc empties it and
/// gives the keys back (QA 31).
#[gpui::test]
fn the_graph_find_field_takes_the_caret_and_its_keys(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_two_notes(cx);
    draw(cx, &ws, (1360., 900.));
    ws.update(cx, |w, cx| {
        w.gx_open(crate::delu_graph::ui::Mode::Graph, cx)
    });
    draw(cx, &ws, (1360., 900.));
    let mask = ws.read_with(cx, |w, _| w.gx.mask);
    cx.simulate_keystrokes("/");
    draw(cx, &ws, (1360., 900.));
    let on = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            ws.read(cx)
                .gx
                .find_field
                .as_ref()
                .is_some_and(|f| f.read(cx).is_focused(window))
        })
    };
    assert!(on(&ws, cx), "/ puts the caret in the field");
    cx.simulate_keystrokes("t");
    let text = ws.read_with(cx, |w, cx| {
        w.gx.find_field.as_ref().map(|f| f.read(cx).text.clone())
    });
    assert_eq!(text.as_deref(), Some("t"));
    assert_eq!(ws.read_with(cx, |w, _| w.gx.mask), mask, "T is text here");
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    draw(cx, &ws, (1360., 900.));
    let text = ws.read_with(cx, |w, cx| {
        w.gx.find_field.as_ref().map(|f| f.read(cx).text.clone())
    });
    assert_eq!(text.as_deref(), Some(""), "Esc empties it");
    assert!(!on(&ws, cx), "Esc gives the keys back");
    assert_eq!(
        ws.read_with(cx, |w, _| w.view),
        View::Graph,
        "and stays on the Graph"
    );
}

#[gpui::test]
fn a_second_press_on_the_doc_menu_trigger_closes_it_on_desktop(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    second_press_closes(
        &ws,
        cx,
        (1360., 900.),
        |w| w.more_btn_bounds.get(),
        |w| w.doc_menu,
    );
}

#[gpui::test]
fn a_second_press_on_the_doc_menu_trigger_closes_it_on_a_phone(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    second_press_closes(
        &ws,
        cx,
        (390., 800.),
        |w| w.more_btn_bounds.get(),
        |w| w.doc_menu,
    );
}

#[gpui::test]
fn a_second_press_on_the_appearance_triggers_closes_them(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    ws.update(cx, |w, cx| w.open_settings(Page::Appearance, cx));
    // Taller than the usual 900: the Appearance column gained rows above the pickers
    // (Dark style, Paper mode), pushing their anchors below a 900px fold.
    second_press_closes(
        &ws,
        cx,
        (1360., 1250.),
        |w| w.theme_anchor.get(),
        |w| w.theme_menu.is_some(),
    );
    second_press_closes(
        &ws,
        cx,
        (1360., 1250.),
        |w| w.font_anchors.borrow().get("ui").copied(),
        |w| w.font_menu_open(),
    );
    second_press_closes(
        &ws,
        cx,
        (1360., 1250.),
        |w| w.font_anchors.borrow().get("doc").copied(),
        |w| w.font_menu_open(),
    );
}

/// N3: the Trash page's header is localized before it reaches the top bar.
#[gpui::test]
fn trash_title_is_localized(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    ws.update(cx, |w, cx| w.show_view(View::Trash, cx));
    draw(cx, &ws, (1440., 900.));
    assert!(
        cx.debug_bounds("trash-title").is_some(),
        "the Trash page draws its localized title"
    );
}

/// Settings › Delu AI: the model field opens its list, a second press closes it.
#[gpui::test]
fn a_second_press_on_the_model_field_closes_its_list(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-ant-test-0000"]);
    let (ws, cx) = open_with_note(cx);
    // A saved key, so the model menu exists in the row's detail (no model
    // control before a key), and the row opened to show it: the person
    // path to the trigger is look at the row, then press its model field.
    cx.update(|_, app| {
        crate::delu_settings::save_test_key(
            app,
            crate::delu_settings::Provider::Anthropic,
            "sk-ant-test-0000",
        );
    });
    ws.update(cx, |w, cx| {
        w.set_pref(
            |p| p.reader.provider = crate::delu_settings::Provider::Anthropic,
            cx,
        );
        w.open_settings(Page::Reader, cx)
    });
    draw(cx, &ws, (1360., 900.));
    // Seed the check answer so opening the menu fetches nothing live (a
    // real fetch completing on the llm thread aborts the test scheduler).
    cx.update(|_, app| {
        crate::delu_settings::seed_test_key_check(
            app,
            crate::delu_settings::Provider::Anthropic,
            crate::delu_settings::KeyCheck::Works("claude-sonnet-5-5".into()),
        );
    });
    draw(cx, &ws, (1360., 900.));
    let tile = cx.debug_bounds("Anthropic").expect("the Anthropic row");
    cx.simulate_click(tile.center(), gpui::Modifiers::none());
    draw(cx, &ws, (1360., 900.));
    second_press_closes_by(
        &ws,
        cx,
        (1360., 900.),
        |_, cx| crate::delu_settings::model_trigger(cx).0,
        |_, cx| crate::delu_settings::model_trigger(cx).1,
    );
}

/// A folder page holding two notes and two folders, and the ids of those four by title.
fn open_card_page(
    cx: &mut TestAppContext,
) -> (Entity<Workspace>, &mut VisualTestContext, [String; 4]) {
    let (ws, cx) = open_files(
        cx,
        &[
            "Project/Alpha",
            "Project/Beta",
            "Project/Sub/Gamma",
            "Project/More/Delta",
        ]
        .map(|n| (n.to_owned(), "# Note\n\nx\n".to_owned())),
    );
    let ids = ws.read_with(cx, |w, _| {
        ["Project", "Alpha", "Beta", "Sub"].map(|t| {
            w.entries
                .iter()
                .find(|e| e.title == t)
                .map(|e| e.id.clone())
                .expect("listed")
        })
    });
    let [project, alpha, beta, sub] = ids;
    cx.update(|window, cx| ws.update(cx, |w, cx| w.open(&project, window, cx)));
    (ws, cx, [project, alpha, beta, sub])
}

/// The "…" of a note card, a folder card and a list row, pressed twice.
#[gpui::test]
fn a_second_press_on_a_card_or_row_more_button_closes_its_menu(cx: &mut TestAppContext) {
    let (ws, cx, [_, alpha, _, sub]) = open_card_page(cx);
    let size = (1360., 900.);
    let press_twice = |ws: &Entity<Workspace>, cx: &mut VisualTestContext, slot: String| {
        second_press_closes(
            ws,
            cx,
            size,
            |w| w.more_bounds.borrow().get(&slot).copied(),
            |w| w.row_menu.is_some(),
        );
    };
    press_twice(&ws, cx, format!("page-gmore-{alpha}"));
    press_twice(&ws, cx, format!("page-fmore-{sub}"));
    ws.update(cx, |w, cx| {
        w.folder_page.grid = false;
        cx.notify();
    });
    press_twice(&ws, cx, format!("page-more-{alpha}"));
    press_twice(&ws, cx, format!("page-more-{sub}"));
}

/// A card's menu shuts on Esc and on a press outside, and another card's "…" moves it there.
#[gpui::test]
fn a_card_menu_shuts_on_esc_or_outside_and_moves_to_another_card(cx: &mut TestAppContext) {
    let (ws, cx, [_, alpha, beta, _]) = open_card_page(cx);
    let size = (1360., 900.);
    let slots = [alpha, beta].map(|id| format!("page-gmore-{id}"));
    draw(cx, &ws, size);
    let press = |cx: &mut VisualTestContext, at: gpui::Point<gpui::Pixels>| {
        let m = gpui::Modifiers::none();
        cx.simulate_mouse_move(at, None, m);
        cx.simulate_mouse_down(at, gpui::MouseButton::Left, m);
        draw(cx, &ws, size);
        cx.simulate_mouse_up(at, gpui::MouseButton::Left, m);
        draw(cx, &ws, size);
    };
    let [a, b] = slots.clone().map(|slot| {
        ws.read_with(cx, |w, _| w.more_bounds.borrow().get(&slot).copied())
            .expect("the card's button was drawn")
            .center()
    });
    let from = |cx: &mut VisualTestContext| {
        ws.read_with(cx, |w, _| w.row_menu.as_ref().and_then(|m| m.from.clone()))
    };
    press(cx, a);
    assert_eq!(from(cx).as_ref(), Some(&slots[0]));
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert_eq!(from(cx), None, "Esc shuts it");
    press(cx, a);
    press(cx, point(px(size.0 - 4.), px(size.1 - 4.)));
    assert_eq!(from(cx), None, "a press outside shuts it");
    press(cx, a);
    press(cx, b);
    assert_eq!(from(cx).as_ref(), Some(&slots[1]), "one press moves it");
}

/// With a finger and the sidebar docked (a tablet), a row's "…" pressed twice shuts its menu.
#[gpui::test]
fn a_second_press_on_a_tablets_sidebar_more_button_closes_its_menu(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_note(cx);
    let size = (1180., 820.);
    draw(cx, &ws, size);
    let slot = ws.read_with(cx, |w, _| {
        assert!(!w.mobile.drawer, "setup: the sidebar is docked");
        format!("touch-more-{}/{}", w.entries[0].top, w.entries[0].id)
    });
    second_press_closes(
        &ws,
        cx,
        size,
        |w| w.more_bounds.borrow().get(&slot).copied(),
        |w| w.row_menu.is_some(),
    );
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// The folder page's header buttons: "+", the view switch and "…".
#[gpui::test]
fn a_second_press_on_the_folder_header_triggers_closes_them(cx: &mut TestAppContext) {
    let (ws, cx) = open_files(
        cx,
        &[
            ("Project/Alpha".to_owned(), "# Alpha\n\nx\n".to_owned()),
            ("Project/Beta".to_owned(), "# Beta\n\nx\n".to_owned()),
        ],
    );
    let folder = ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .find(|e| e.meta.folder.is_some())
            .map(|e| e.id.clone())
            .expect("the folder")
    });
    cx.update(|window, cx| ws.update(cx, |w, cx| w.open(&folder, window, cx)));
    let size = (1360., 900.);
    second_press_closes(
        &ws,
        cx,
        size,
        |w| w.folder_page.anchor("create-folder"),
        |w| w.create_menu.is_some(),
    );
    second_press_closes(
        &ws,
        cx,
        size,
        |w| w.folder_page.anchor("page-view"),
        |w| w.folder_page.view_menu,
    );
    second_press_closes(
        &ws,
        cx,
        size,
        |w| w.trigger_bounds(crate::folder_page::header::TB_MORE),
        |w| w.row_menu.is_some(),
    );
}

#[gpui::test]
fn a_second_press_on_the_trash_days_trigger_closes_it(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    ws.update(cx, |w, cx| w.show_view(View::Trash, cx));
    second_press_closes(
        &ws,
        cx,
        (1360., 900.),
        |w| w.folder_page.anchor("trash-days"),
        |w| w.trash_days_menu,
    );
}

/// The palette's placeholder is the design's phrase, not the legacy field label (B3-48).
#[gpui::test]
fn the_palette_placeholder_is_the_designs_phrase(cx: &mut TestAppContext) {
    let (ws, cx) = open(cx);
    ws.read_with(cx, |w, cx| {
        assert_eq!(
            w.search.read(cx).placeholder().as_ref(),
            "Search or do anything\u{2026}"
        )
    });
}

/// The note's own commands are offered on a note and nowhere else (B3-49), in the full
/// ">" list (the empty palette tails only the frequent eight): the Graph, Tensions,
/// Trash and Settings keep the commands that work there.
#[gpui::test]
fn the_palette_offers_note_commands_only_on_a_note(cx: &mut TestAppContext) {
    use crate::delu_palette::Row;
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1360., 900.));
    let titles = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| -> Vec<&'static str> {
        ws.update(cx, |w, cx| {
            w.search.update(cx, |f, cx| f.set_text(">", cx));
            w.palette_rows(cx)
                .iter()
                .filter_map(|r| match r {
                    Row::Command(c) => Some(crate::delu_palette::COMMANDS[*c].title),
                    _ => None,
                })
                .collect()
        })
    };
    let note = titles(&ws, cx);
    for t in [
        "Check me",
        "Find in note",
        "Turn block into to-do",
        "Link to a website",
        "Link to a note",
    ] {
        assert!(note.contains(&t), "{t} on a note");
    }
    for (page, view) in [
        ("graph", View::Graph),
        ("trash", View::Trash),
        ("settings", View::Settings),
    ] {
        ws.update(cx, |w, cx| w.show_view(view, cx));
        draw(cx, &ws, (1360., 900.));
        let away = titles(&ws, cx);
        for t in [
            "Check me",
            "Find in note",
            "Turn block into to-do",
            "Link to a website",
            "Link to a note",
        ] {
            assert!(!away.contains(&t), "{t} from {page}");
        }
        assert!(
            away.contains(&"Open graph"),
            "the Graph command from {page}"
        );
    }
}

/// A folder in the palette is a folder row with its count, never a note with a doc icon; running
/// it opens the folder's page (B3-50).
#[gpui::test]
fn a_folder_in_the_palette_is_a_folder_row(cx: &mut TestAppContext) {
    use crate::delu_palette::Row;
    let (ws, cx) = open_files(
        cx,
        &[
            (
                "Essays/Parking".to_owned(),
                "# Parking\n\nCities copy the same quota.\n".to_owned(),
            ),
            ("Journal/Day".to_owned(), "# Day\n".to_owned()),
        ],
    );
    draw(cx, &ws, (1360., 900.));
    let essays = ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .find(|e| e.meta.folder.is_some() && e.title.eq_ignore_ascii_case("Essays"))
            .map(|e| e.id.clone())
            .expect("the folder")
    });
    ws.update_in(cx, |w, window, cx| w.open_search(window, cx));
    draw(cx, &ws, (1360., 900.));
    ws.update(cx, |w, cx| {
        w.search.update(cx, |f, cx| f.set_text("Essays", cx));
        let rows = w.palette_rows(cx).to_vec();
        let folder = rows
            .iter()
            .position(|r| matches!(r, Row::Folder(_)))
            .expect("a folder row");
        let i = match rows[folder] {
            Row::Folder(i) => i,
            _ => unreachable!(),
        };
        assert_eq!(w.entries[i].id, essays);
        // never a note as well
        assert!(
            !rows
                .iter()
                .any(|r| matches!(r, Row::Note(n) if w.entries[*n].meta.folder.is_some()))
        );
    });
    // "Parking" is the note only
    let rows = ws.update(cx, |w, cx| {
        w.search.update(cx, |f, cx| f.set_text("Parking", cx));
        w.palette_rows(cx).to_vec()
    });
    assert!(rows.iter().any(|r| matches!(r, Row::Note(_))));
    assert!(!rows.iter().any(|r| matches!(r, Row::Folder(_))));
    // Enter on the folder row opens its page
    ws.update_in(cx, |w, window, cx| {
        w.search.update(cx, |f, cx| f.set_text("Essays", cx));
        let rows = w.palette_rows(cx);
        let ix = rows
            .iter()
            .position(|r| matches!(r, Row::Folder(_)))
            .expect("the folder row");
        w.run_palette_row(ix, window, cx);
    });
    cx.run_until_parked();
    ws.read_with(cx, |w, _| {
        assert_eq!(w.view, View::Folder);
        assert_eq!(w.folder_current.as_deref(), Some(essays.as_str()));
        assert!(!w.search_open);
    });
}

/// The library switcher at the top of the sidebar opens the library menu, on a desktop window and a tablet.
#[gpui::test]
fn a_second_press_on_the_library_switcher_closes_its_menu(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    ws.update(cx, |w, cx| {
        w.sidebar_open = true;
        w.sidebar_auto_hidden = false;
        cx.notify();
    });
    for size in [(1360., 900.), (1100., 800.)] {
        second_press_closes(
            &ws,
            cx,
            size,
            |w| w.library_trigger_bounds(),
            |w| w.shell.lib_open,
        );
    }
}

/// On a phone it sits in the drawer.
#[gpui::test]
fn a_second_press_on_the_library_switcher_closes_its_menu_in_the_phone_drawer(
    cx: &mut TestAppContext,
) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (390., 844.));
    let b = cx
        .debug_bounds("sidebar-toggle")
        .expect("the sidebar control");
    cx.simulate_click(b.center(), gpui::Modifiers::none());
    draw(cx, &ws, (390., 844.));
    assert!(
        ws.read_with(cx, |w, _| w.mobile.drawer),
        "the drawer is open"
    );
    // it slides in on the real clock (`motion::since`)
    crate::clock::advance(std::time::Duration::from_millis(400));
    draw(cx, &ws, (390., 844.));
    second_press_closes(
        &ws,
        cx,
        (390., 844.),
        |w| w.library_trigger_bounds(),
        |w| w.shell.lib_open,
    );
}

/// The Graph's scope button ("All notes") opens its menu, and a second press closes it.
#[gpui::test]
fn a_second_press_on_the_graph_scope_button_closes_its_menu(cx: &mut TestAppContext) {
    let (ws, cx) = open_files(
        cx,
        &[
            ("Essays/Parking".to_owned(), "# Parking\n\nx\n".to_owned()),
            ("Essays/Kerbs".to_owned(), "# Kerbs\n\nx\n".to_owned()),
            ("Journal/Monday".to_owned(), "# Monday\n\nx\n".to_owned()),
        ],
    );
    ws.update(cx, |w, cx| w.gx_open(Mode::Graph, cx));
    second_press_closes(
        &ws,
        cx,
        (1360., 900.),
        |w| w.gx.scope.bounds.get(),
        |w| w.gx.scope.open,
    );
}

/// The folder page's breadcrumb "…" and a Trash row's "…".
#[gpui::test]
fn a_second_press_on_the_breadcrumb_and_trash_row_triggers_closes_them(cx: &mut TestAppContext) {
    let (ws, cx) = open_files(
        cx,
        &[
            (
                "Deep/One/Two/Three/Note".to_owned(),
                "# Note\n\nx\n".to_owned(),
            ),
            ("Deep/Other".to_owned(), "# Other\n\nx\n".to_owned()),
        ],
    );
    let find = |cx: &mut VisualTestContext, title: &str| {
        ws.read_with(cx, |w, _| {
            w.entries
                .iter()
                .find(|e| e.title == title)
                .map(|e| e.id.clone())
                .expect("listed")
        })
    };
    let (three, other) = (find(cx, "Three"), find(cx, "Other"));
    cx.update(|window, cx| ws.update(cx, |w, cx| w.open(&three, window, cx)));
    second_press_closes(
        &ws,
        cx,
        (1360., 900.),
        |w| w.folder_page.anchor("folder-crumb-more"),
        |w| w.crumb_menu.is_some(),
    );
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| {
            w.delete_rows(&[w.store.key(&other)], window, cx)
        })
    });
    cx.run_until_parked();
    ws.update(cx, |w, cx| w.show_view(View::Trash, cx));
    let slot = format!(
        "trash-more-{}",
        ws.read_with(cx, |w, _| w.trash[0].id.clone())
    );
    second_press_closes(
        &ws,
        cx,
        (1360., 900.),
        |w| w.more_bounds.borrow().get(&slot).copied(),
        |w| w.trash_menu.is_some(),
    );
}

/// A menu's exit (design/motion.md, "Slash menu and menus"): on the frame it closes it is still
/// drawn at its size, it is still drawn mid-fade, and it is gone once `--dur-exit` is up. The
/// shared presence carries the fade and its 4 px back (unit-tested in `motion`); the position is
/// not compared here because a menu hangs from its trigger and a parallel test can change the
/// preferences that move the page under it. The tests run at Playful; Off draws it gone at once.
fn assert_menu_exit(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    size: (f32, f32),
    selector: &'static str,
    close: impl FnOnce(&mut Workspace, &mut gpui::Context<Workspace>),
) {
    use std::time::Duration;
    // the caller opened it under `freeze(500)`: its entry is at the menu spring's end
    let open = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is drawn while open"))
        .size;
    crate::design::motion::freeze(Some(Duration::ZERO));
    ws.update(cx, |w, cx| close(w, cx));
    draw(cx, ws, size);
    let first = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is drawn on the close frame"));
    assert_eq!(first.size, open, "{selector} is not relaid out by its exit");
    // 60 ms in: still drawn, fading and back through its 4 px
    crate::design::motion::freeze(Some(Duration::from_millis(60)));
    draw(cx, ws, size);
    let mid = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is drawn mid-exit"));
    assert_eq!(mid.size, open, "{selector} is not relaid out mid-exit");
    // and gone once --dur-exit is up
    crate::design::motion::freeze(Some(Duration::from_millis(120)));
    draw(cx, ws, size);
    assert_eq!(
        cx.debug_bounds(selector),
        None,
        "{selector} is gone once the exit ends"
    );
    crate::design::motion::freeze(None);
}

/// The sidebar's popovers — a row's menu and the library switcher — leave through the shared
/// menu presence: still drawn on the frame they close, gone after `--dur-exit`.
#[gpui::test]
fn sidebar_menu_exits_fade_from_where_they_were(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    let id = ws.read_with(cx, |w, _| w.current.clone().expect("a note is open"));
    ws.update(cx, |w, cx| {
        w.sidebar_open = true;
        w.sidebar_auto_hidden = false;
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(500)));
    ws.update(cx, |w, cx| {
        w.row_menu = Some(crate::app::RowMenu {
            top: w.store.key(&id).folder().to_string(),
            id,
            pos: point(px(320.), px(240.)),
            corner: gpui::Anchor::TopLeft,
            sub: false,
            batch: false,
            from: None,
        });
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    assert_menu_exit(&ws, cx, (1440., 900.), "row-menu", |w, _| w.row_menu = None);
    // the library switcher under the library's name
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(500)));
    ws.update(cx, |w, cx| {
        w.shell.lib_open = true;
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    assert_menu_exit(&ws, cx, (1440., 900.), "library-menu", |w, _| {
        w.shell.lib_open = false
    });
}

/// 回收站's two popovers — a row's menu and the 自动删除 list — share the menu exit.
#[gpui::test]
fn trash_menu_exits_fade_from_where_they_were(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    ws.update(cx, |w, cx| w.show_view(View::Trash, cx));
    draw(cx, &ws, (1440., 900.));
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(500)));
    ws.update(cx, |w, cx| {
        w.trash_menu = Some((
            crate::store::EntryKey::new("", "gone"),
            point(px(900.), px(300.)),
            gpui::Anchor::TopLeft,
        ));
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    assert_menu_exit(&ws, cx, (1440., 900.), "trash-menu", |w, _| {
        w.trash_menu = None
    });
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(500)));
    ws.update(cx, |w, cx| {
        w.trash_days_menu = true;
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    assert_menu_exit(&ws, cx, (1440., 900.), "trash-days-menu", |w, _| {
        w.trash_days_menu = false
    });
}

/// A breadcrumb's folded-crumb menu shares the menu exit.
#[gpui::test]
fn breadcrumb_menu_exits_fade_from_where_they_were(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1440., 900.));
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(500)));
    ws.update(cx, |w, cx| {
        w.crumb_menu = Some((
            vec![("Parking".to_owned(), None)],
            point(px(360.), px(120.)),
            gpui::Anchor::TopLeft,
        ));
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    assert_menu_exit(&ws, cx, (1440., 900.), "crumb-menu", |w, _| {
        w.crumb_menu = None
    });
}

/// 外观's theme dropdown shares the menu exit.
#[gpui::test]
fn theme_menu_exits_fade_from_where_they_were(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    ws.update(cx, |w, cx| w.open_settings(Page::Appearance, cx));
    draw(cx, &ws, (1440., 900.));
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(500)));
    ws.update(cx, |w, cx| {
        w.theme_menu = Some(crate::settings::prefs().theme_id());
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    assert_menu_exit(&ws, cx, (1440., 900.), "theme-menu", |w, _| {
        w.theme_menu = None
    });
}

/// 通用's dropdown pickers share the menu exit. Web search is a picker every platform draws:
/// Open links lists browsers only on macOS, and only the ones installed there.
#[gpui::test]
fn preference_menu_exits_fade_from_where_they_were(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    ws.update(cx, |w, cx| w.open_settings(Page::General, cx));
    draw(cx, &ws, (1440., 900.));
    let at = ws
        .read_with(cx, |w, _| {
            *w.pref_anchors
                .borrow()
                .get("search-engine")
                .expect("the Web search picker is drawn")
        })
        .center();
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(500)));
    cx.simulate_click(at, gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    assert_menu_exit(&ws, cx, (1440., 900.), "pref-menu", |w, _| {
        w.pref_menu = None
    });
}

/// 外观's font list shares the menu exit, through its own kept state rather than a copy.
#[gpui::test]
fn font_menu_exits_fade_from_where_they_were(cx: &mut TestAppContext) {
    use crate::settings::FontTarget;
    let (ws, cx) = open_with_note(cx);
    ws.update(cx, |w, cx| w.open_settings(Page::Appearance, cx));
    draw(cx, &ws, (1440., 900.));
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(500)));
    cx.update(|window, cx| ws.update(cx, |w, cx| w.toggle_font_menu(FontTarget::Ui, window, cx)));
    draw(cx, &ws, (1440., 900.));
    assert_menu_exit(&ws, cx, (1440., 900.), "font-menu", |w, cx| {
        w.close_font_menu(cx)
    });
}

/// B4: the palette opens with its field focused. After the phone drawer took the IME down as it
/// opened (or the system Back hid it), the palette asks for it back inside the opening gesture:
/// before, the field had the focus and no IME, and `input text`/keyevents reached nothing.
#[gpui::test]
fn the_palette_asks_for_the_keyboard_the_drawer_took_away(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (390., 844.));
    // the drawer takes the keyboard as it opens over the note
    ws.update(cx, |w, _| w.mobile.drawer = true);
    draw(cx, &ws, (390., 844.));
    let (hides, asks) = ws.read_with(cx, |w, _| {
        (w.mobile.keyboard_hides, w.mobile.keyboard_requests)
    });
    assert_eq!(hides, 1, "the drawer took the IME down");
    // the drawer's search opens the palette (the path QA's round 2 took)
    ws.update_in(cx, |w, window, cx| w.open_search(window, cx));
    draw(cx, &ws, (390., 844.));
    ws.read_with(cx, |w, _| {
        assert!(w.search_open, "the palette opened");
        assert_eq!(
            w.mobile.keyboard_requests,
            asks + 1,
            "the palette asks for the IME back"
        );
    });
    // and the field takes the keys from the first frame (the desktop test platform's keyboard)
    cx.simulate_keystrokes("a b c");
    ws.read_with(cx, |w, cx| assert_eq!(w.search.read(cx).text, "abc"));
}

/// F4 (android sweep): design-notes 11.8 field settings — autocorrect, suggestions and
/// sentence capitals on for prose, all off for search. Both handlers used the GPUI
/// default (everything off), so the distinction never reached the platform.
#[gpui::test]
fn prose_and_search_declare_their_keyboard_assistance(cx: &mut TestAppContext) {
    use gpui::AppContext as _;
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (390., 844.));
    cx.update(|window, cx| {
        let ed = ws.read_with(cx, |w, _| w.editor.clone()).expect("the note");
        let c = cx.update_entity(&ed, |e, cx| {
            gpui::EntityInputHandler::text_input_configuration(e, window, cx)
        });
        assert!(c.autocorrect, "prose: autocorrect on");
        assert!(c.suggestions, "prose: suggestions on");
        assert_eq!(c.autocapitalize, gpui::Autocapitalize::Sentences);
        let search = ws.read_with(cx, |w, _| w.search.clone());
        let c = cx.update_entity(&search, |f, cx| {
            gpui::EntityInputHandler::text_input_configuration(f, window, cx)
        });
        assert!(!c.autocorrect, "search: autocorrect off");
        assert!(!c.suggestions, "search: suggestions off");
        assert_eq!(c.autocapitalize, gpui::Autocapitalize::None);
    });
}
/// F09 (desktop audit): with no matches the footer must not advertise move/run — there is
/// nothing to move between or run. The hints return with the first result.
#[gpui::test]
fn the_empty_palette_hides_the_move_and_run_hints(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    ws.update_in(cx, |w, window, cx| w.open_search(window, cx));
    draw(cx, &ws, (1440., 900.));
    assert!(
        cx.debug_bounds("pal-foot-move").is_some(),
        "results show the move hint"
    );
    ws.update(cx, |w, cx| {
        w.search.update(cx, |f, cx| f.set_text("zzznomatch", cx));
    });
    draw(cx, &ws, (1440., 900.));
    assert!(
        ws.read_with(cx, |w, cx| w.palette_rows(cx).is_empty()),
        "the query matches nothing"
    );
    assert!(
        cx.debug_bounds("pal-foot-move").is_none(),
        "no move hint with nothing to move between"
    );
    assert!(
        cx.debug_bounds("pal-foot-run").is_none(),
        "no run hint with nothing to run"
    );
    assert!(
        cx.debug_bounds("pal-footer").is_some(),
        "the footer itself (esc close) still draws"
    );
}

/// Title travels slice 2: picking a note row in the palette (the search hits'
/// path, `open_found_note`) seeds the travel from the row's title; the palette
/// closes under the copy.
#[gpui::test]
fn a_palette_pick_carries_the_title(cx: &mut TestAppContext) {
    use super::title_travel::{
        open_alpha_first, playful, row_box, title_glyphs, travelling, unfreeze,
    };
    let (ws, cx) = open_files(
        cx,
        &[
            ("Alpha".into(), "# Alpha\n\nFirst body words.\n".into()),
            (
                "Beta title travels far".into(),
                "# Beta title travels far\n\nSecond body words.\n".into(),
            ),
        ],
    );
    ws.update(cx, |w, _| {
        w.sidebar_open = true;
        w.sidebar_user = true;
    });
    draw(cx, &ws, (1440., 900.));
    open_alpha_first(&ws, cx);
    ws.update_in(cx, |w, window, cx| w.open_search(window, cx));
    draw(cx, &ws, (1440., 900.));
    playful(cx);
    let (beta, box_) = row_box(&ws, cx, "Beta title travels far");
    cx.simulate_click(box_.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        ws.read_with(cx, |w, _| w.current.clone()),
        Some(beta.clone()),
        "the picked note opened"
    );
    assert_eq!(
        travelling(&ws, cx),
        Some(beta),
        "the travel runs from the palette row"
    );
    assert!(
        title_glyphs(&ws, cx).is_empty(),
        "the editor hides the travelling title at t=0"
    );
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(240)));
    assert!(
        title_glyphs(&ws, cx).len() >= 10,
        "at 240 ms the editor paints its own title"
    );
    draw(cx, &ws, (1440., 900.));
    assert_eq!(travelling(&ws, cx), None, "the travel ended at landing");
    unfreeze();
}

/// "Open the tutorial" from the command panel: the tour note is imported into a
/// `Delupad Welcome` folder and opened, and a second run opens that same note instead
/// of importing a copy (owner, 14 Dec 2026).
#[gpui::test]
fn open_the_tutorial_imports_once_and_opens(cx: &mut TestAppContext) {
    use crate::delu_palette::{COMMANDS, Row};
    let (ws, cx) = open_with_note(cx);
    for run in 0..2 {
        ws.update_in(cx, |w, window, cx| {
            w.open_search(window, cx);
            w.search
                .update(cx, |f, cx| f.set_text("Open the tutorial", cx));
            let ix = w
                .palette_rows(cx)
                .iter()
                .position(
                    |r| matches!(r, Row::Command(c) if COMMANDS[*c].title == "Open the tutorial"),
                )
                .unwrap_or_else(|| panic!("run {run}: the command is in the palette"));
            w.run_palette_row(ix, window, cx);
        });
        cx.run_until_parked();
    }
    ws.read_with(cx, |w, _| {
        let tours: Vec<_> = w
            .entries
            .iter()
            .filter(|e| e.meta.folder.is_none() && e.title == "A short tour of the editor")
            .collect();
        assert_eq!(tours.len(), 1, "one tour, not a copy per run");
        assert_eq!(
            w.current.as_deref(),
            Some(tours[0].id.as_str()),
            "the tour is open"
        );
        let folder = w
            .entries
            .iter()
            .find(|e| Some(&e.id) == tours[0].meta.parent.as_ref())
            .expect("the tour is in a folder");
        assert_eq!(folder.title, "Delupad Welcome");
    });
}
