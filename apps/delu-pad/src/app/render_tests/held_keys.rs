//! A held key: every bound action repeats or acts once, as `held_keys::TABLE` says, and Undo
//! and Redo go all the way wherever they are held.

use super::*;
use crate::held_keys::{Held, TABLE, held};
use crate::input::TextField;

const SIZE: (f32, f32) = (1440., 900.);

/// Enough lines that moving, deleting and line commands have room on both sides.
const TEXT: &str = "# Parking\n\nalpha beta gamma delta\n\nsecond beta paragraph here\n\nthird beta paragraph here\n\nfourth beta paragraph here\n\nfifth beta paragraph here\n\nsixth beta paragraph here\n\nseventh beta paragraph here\n";

fn key(source: &'static str) -> gpui::Keystroke {
    gpui::Keystroke::parse(source).expect("a keystroke")
}

fn down(cx: &mut VisualTestContext, keystroke: &gpui::Keystroke, is_held: bool) {
    let event = gpui::PlatformInput::KeyDown(gpui::KeyDownEvent {
        keystroke: keystroke.clone(),
        is_held,
        prefer_character_input: false,
    });
    cx.update(|window, cx| {
        window.dispatch_event(event, cx);
    });
    cx.run_until_parked();
}

fn up(cx: &mut VisualTestContext, keystroke: &gpui::Keystroke) {
    let event = gpui::PlatformInput::KeyUp(gpui::KeyUpEvent {
        keystroke: keystroke.clone(),
    });
    cx.update(|window, cx| {
        window.dispatch_event(event, cx);
    });
    cx.run_until_parked();
}

/// One press of `source`, held for `repeats` repeats, then released.
fn hold(ws: &Entity<Workspace>, cx: &mut VisualTestContext, source: &'static str, repeats: usize) {
    held_key_press(ws, cx, SIZE, key(source), repeats, true);
}

/// The middle paragraph, its caret at `offset`, the note holding the keys.
fn caret_mid(ws: &Entity<Workspace>, cx: &mut VisualTestContext, offset: usize) {
    let blocks = text_blocks(ws, cx);
    let block = blocks[blocks.len() / 2].0;
    ws.update_in(cx, |w, window, cx| {
        let ed = w.editor.clone().expect("the note is open");
        window.focus(&ed.read(cx).focus.clone(), cx);
        ed.update(cx, |e, cx| {
            e.core.clear_extras();
            e.core.block_sel = None;
            e.core.sel =
                crate::editor::core::Selection::caret(crate::editor::core::Pos::new(block, offset));
            cx.notify();
        });
    });
    cx.run_until_parked();
    draw(cx, ws, SIZE);
}

/// The note as it would be written, and its file after the save.
fn saved_bytes(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<u8> {
    cx.dispatch_action(crate::editor::keymap::Save);
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(5));
    cx.run_until_parked();
    note_snapshot(ws, cx).2
}

/// Four separate edit steps in the open note.
fn four_edits(ws: &Entity<Workspace>, cx: &mut VisualTestContext) {
    for word in ["one ", "two ", "three ", "four "] {
        ws.update_in(cx, |w, window, cx| {
            let ed = w.editor.clone().expect("the note is open");
            ed.update(cx, |e, cx| {
                e.core.checkpoint(delu_doc::editor::core::EditKind::Other);
                e.core.insert_text(word);
                e.changed(window, cx);
            });
        });
        cx.run_until_parked();
    }
    draw(cx, ws, SIZE);
}

#[gpui::test]
fn held_cmd_z_undoes_all_four_edits_and_redo_brings_them_back(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, TEXT);
    draw(cx, &ws, SIZE);
    caret_mid(&ws, cx, 0);
    let before = saved_bytes(&ws, cx);
    four_edits(&ws, cx);
    let edited = saved_bytes(&ws, cx);
    assert_ne!(edited, before, "setup: the edits reached the file");

    hold(&ws, cx, "cmd-z", 3);
    assert_eq!(
        saved_bytes(&ws, cx),
        before,
        "one held ⌘Z undid all four: the file is the one before the edits, byte for byte"
    );
    for redo in ["cmd-shift-z", "cmd-y"] {
        hold(&ws, cx, redo, 3);
        assert_eq!(saved_bytes(&ws, cx), edited, "held {redo} redid all four");
        hold(&ws, cx, "cmd-z", 3);
        assert_eq!(saved_bytes(&ws, cx), before, "and held ⌘Z undid them again");
    }
}

#[gpui::test]
fn held_cmd_z_in_the_title_goes_all_the_way(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, TEXT);
    draw(cx, &ws, SIZE);
    let title = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| {
        ws.read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .core
                .doc
                .title
                .text
                .clone()
        })
    };
    ws.update_in(cx, |w, window, cx| {
        let ed = w.editor.clone().expect("the note is open");
        window.focus(&ed.read(cx).focus.clone(), cx);
        ed.update(cx, |e, _| {
            e.core.sel = crate::editor::core::Selection::caret(crate::editor::core::Pos::new(
                delu_doc::editor::core::TITLE,
                0,
            ));
        });
    });
    draw(cx, &ws, SIZE);
    let before = title(&ws, cx);
    four_edits(&ws, cx);
    let edited = title(&ws, cx);
    assert_ne!(edited, before, "setup: the title changed");
    hold(&ws, cx, "cmd-z", 3);
    assert_eq!(title(&ws, cx), before, "held ⌘Z in the title");
    hold(&ws, cx, "cmd-shift-z", 3);
    assert_eq!(title(&ws, cx), edited, "held ⌘⇧Z in the title");
}

/// Four separate steps in `field`, then held ⌘Z, ⌘⇧Z and ⌘Z again.
fn field_goes_all_the_way(
    place: &str,
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    field: &Entity<TextField>,
) {
    use gpui::EntityInputHandler as _;
    assert!(
        cx.update(|window, cx| field.read(cx).is_focused(window)),
        "{place}: setup: the field holds the keys"
    );
    let text = |cx: &mut VisualTestContext| field.read_with(cx, |f, _| f.text.clone());
    let before = text(cx);
    for letter in ["d", "c", "b", "a"] {
        // at the start each time, so no letter joins the step before it
        cx.update(|window, cx| {
            field.update(cx, |f, cx| {
                f.replace_text_in_range(Some(0..0), letter, window, cx)
            });
        });
        cx.run_until_parked();
    }
    draw(cx, ws, SIZE);
    let edited = text(cx);
    assert_eq!(edited, format!("abcd{before}"), "{place}: setup");
    hold(ws, cx, "cmd-z", 3);
    assert_eq!(text(cx), before, "{place}: held ⌘Z");
    hold(ws, cx, "cmd-shift-z", 3);
    assert_eq!(text(cx), edited, "{place}: held ⌘⇧Z");
    hold(ws, cx, "cmd-z", 3);
    assert_eq!(text(cx), before, "{place}: held ⌘Z again");
}

#[gpui::test]
fn held_cmd_z_in_the_search_and_find_fields(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, TEXT);
    draw(cx, &ws, SIZE);
    caret_mid(&ws, cx, 0);
    let note = note_snapshot(&ws, cx);

    cx.simulate_keystrokes("cmd-k");
    draw(cx, &ws, SIZE);
    let search = ws.read_with(cx, |w, _| w.search.clone());
    field_goes_all_the_way("search", &ws, cx, &search);
    cx.simulate_keystrokes("escape");
    draw(cx, &ws, SIZE);

    caret_mid(&ws, cx, 0);
    cx.simulate_keystrokes("cmd-f");
    draw(cx, &ws, SIZE);
    let find = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .find_field
            .clone()
    });
    field_goes_all_the_way("find", &ws, cx, &find);
    assert_eq!(note_snapshot(&ws, cx), note, "the note never moved");
}

#[gpui::test]
fn held_cmd_z_in_the_comment_fields(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(
        cx,
        include_str!(
            "../../../../../platforms/web/delu-library/Essays/Stop making cities build parking.md"
        ),
    );
    draw(cx, &ws, SIZE);
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    for _ in 0..80 {
        cx.run_until_parked();
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(100));
        if ws.read_with(cx, |w, _| !w.reader.cards.is_empty() && !w.reader.reading()) {
            break;
        }
    }
    cx.run_until_parked();
    draw(cx, &ws, SIZE);
    let card = ws.read_with(cx, |w, _| {
        w.reader
            .cards
            .iter()
            .find(|c| !c.is_own())
            .map(|c| c.id.clone())
            .expect("a Delu card to reply to")
    });
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| w.reader_begin_reply(&card, window, cx));
    });
    draw(cx, &ws, SIZE);
    let reply = ws.read_with(cx, |w, _| w.reader.reply_field.clone());
    field_goes_all_the_way("reply", &ws, cx, &reply);
    cx.simulate_keystrokes("escape");
    draw(cx, &ws, SIZE);

    select_first_word(&ws, cx);
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| w.reader_margin_note(window, cx));
    });
    draw(cx, &ws, SIZE);
    let comment = ws.read_with(cx, |w, _| w.reader.note_field.clone());
    field_goes_all_the_way("comment", &ws, cx, &comment);
}

/// Selects the first word of the first paragraph.
fn select_first_word(ws: &Entity<Workspace>, cx: &mut VisualTestContext) {
    let (block, _) = text_block(ws, cx);
    ws.update_in(cx, |w, window, cx| {
        let ed = w.editor.clone().expect("the note is open");
        window.focus(&ed.read(cx).focus.clone(), cx);
        ed.update(cx, |e, cx| {
            let at = |o| crate::editor::core::Pos::new(block, o);
            e.core.sel = crate::editor::core::Selection {
                anchor: at(0),
                head: at(4),
            };
            cx.notify();
        });
    });
    draw(cx, ws, SIZE);
}

#[gpui::test]
fn held_cmd_z_in_a_settings_field(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, TEXT);
    draw(cx, &ws, SIZE);
    ws.update(cx, |w, cx| {
        w.open_settings(crate::settings::Page::Appearance, cx)
    });
    draw(cx, &ws, SIZE);
    // the font picker's own search field stands for the fields in Settings
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| {
            w.toggle_font_menu(crate::settings::FontTarget::Doc, window, cx)
        });
    });
    draw(cx, &ws, SIZE);
    let field = ws.read_with(cx, |w, _| {
        w.font_menu
            .as_ref()
            .expect("the font list is open")
            .field
            .clone()
    });
    field_goes_all_the_way("settings", &ws, cx, &field);
}

#[gpui::test]
fn held_cmd_z_over_the_margin_keeps_undoing(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, TEXT);
    draw(cx, &ws, SIZE);
    caret_mid(&ws, cx, 0);
    let before = saved_bytes(&ws, cx);
    four_edits(&ws, cx);
    cx.update(|window, cx| {
        let focus = ws.read(cx).reader.focus.clone();
        window.focus(&focus, cx);
    });
    draw(cx, &ws, SIZE);
    hold(&ws, cx, "cmd-z", 3);
    assert_eq!(saved_bytes(&ws, cx), before, "the margin held the keys");
}

#[gpui::test]
fn held_cmd_z_in_the_sidebar_undoes_every_file_step(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, TEXT);
    draw(cx, &ws, SIZE);
    let folders = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| {
        ws.update(cx, |w, _| {
            w.store
                .list()
                .iter()
                .filter(|e| e.title.starts_with("Untitled folder"))
                .count()
        })
    };
    let start = folders(&ws, cx);
    for _ in 0..3 {
        cx.update(|window, cx| {
            ws.update(cx, |w, cx| w.new_folder(None, window, cx));
        });
        draw(cx, &ws, SIZE);
        cx.simulate_keystrokes("escape");
        draw(cx, &ws, SIZE);
    }
    assert_eq!(folders(&ws, cx), start + 3, "setup: three file steps");
    // back on a note the steps leave alone, so the keys stay in the sidebar through the undos
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| {
            let note = w.store.list().into_iter().find(|e| e.title == "Parking");
            let id = note.expect("the note").id;
            w.open(&id, window, cx);
        });
    });
    draw(cx, &ws, SIZE);
    cx.update(|window, cx| {
        let focus = ws.read(cx).focus.clone();
        window.focus(&focus, cx);
    });
    draw(cx, &ws, SIZE);
    hold(&ws, cx, "cmd-z", 2);
    for _ in 0..10 {
        cx.run_until_parked();
        draw(cx, &ws, SIZE);
    }
    assert_eq!(folders(&ws, cx), start, "held ⌘Z took back all three");
}

/// What a binding is: its action's name, its strokes, and the context it asks for.
struct Bound {
    action: String,
    strokes: Vec<gpui::Keystroke>,
    context: Option<String>,
}

fn bound(cx: &mut VisualTestContext) -> Vec<Bound> {
    cx.update(|_, cx| {
        let keymap = cx.key_bindings();
        let keymap = keymap.borrow();
        keymap
            .bindings()
            .map(|b| Bound {
                action: b.action().name().to_owned(),
                strokes: b.keystrokes().iter().map(|k| k.inner().clone()).collect(),
                context: b.predicate().map(|p| p.to_string()),
            })
            .collect()
    })
}

/// Actions bound only in some builds or on some systems.
fn absent_here(action: &str) -> bool {
    (action == "workspace::TogglePerfHud" && !cfg!(feature = "perf-hud"))
        || (action == "voice::Speak" && !cfg!(feature = "voice"))
        || (matches!(action, "workspace::HideApp" | "workspace::Minimize")
            && !cfg!(target_os = "macos"))
}

#[gpui::test]
fn every_bound_action_has_a_held_decision(cx: &mut TestAppContext) {
    let (_, cx) = open_with_text(cx, TEXT);
    cx.update(|_, cx| crate::editor::image::bind_keys(cx));
    let bindings = bound(cx);
    let mut undecided: Vec<&str> = bindings
        .iter()
        .map(|b| b.action.as_str())
        .filter(|a| held(a).is_none())
        .collect();
    undecided.sort_unstable();
    undecided.dedup();
    assert!(
        undecided.is_empty(),
        "bound to a key with no decision in held_keys::TABLE: {undecided:?}"
    );
    let stale: Vec<&str> = TABLE
        .iter()
        .map(|(a, _)| *a)
        .filter(|a| !absent_here(a) && !bindings.iter().any(|b| b.action == *a))
        .collect();
    assert!(
        stale.is_empty(),
        "in the table, bound to nothing: {stale:?}"
    );
}

/// Every action that acts once is stopped on repeat even where its press began, which is where
/// the guard is most lenient.
#[gpui::test]
fn held_once_keys_are_stopped_even_where_they_began(cx: &mut TestAppContext) {
    let (_, cx) = open_with_text(cx, TEXT);
    cx.update(|_, cx| crate::editor::image::bind_keys(cx));
    let bindings = bound(cx);
    let mut wrong = vec![];
    for (action, decision) in TABLE {
        // ⌘/ is bound to both 转换为 and the shortcuts drawer, and the drawer's wins
        if *decision != Held::Once || absent_here(action) || *action == "editor::TurnInto" {
            continue;
        }
        let stopped = bindings
            .iter()
            .filter(|b| b.action == *action && b.strokes.len() == 1)
            .any(|b| {
                let mut context =
                    vec![gpui::KeyContext::parse("Workspace DocView").expect("context")];
                if let Some(c) = &b.context {
                    context.push(gpui::KeyContext::parse(c).expect("a plain context"));
                }
                let keystroke = &b.strokes[0];
                cx.update(|window, cx| {
                    let runs = cx
                        .key_bindings()
                        .borrow()
                        .bindings_for_input(std::slice::from_ref(keystroke), &context)
                        .0
                        .first()
                        .map(|r| r.action().name());
                    // a key another action takes in this context proves nothing here
                    if runs != Some(*action) {
                        return false;
                    }
                    crate::app::press_fresh(cx, window, keystroke, &context, true, false);
                    crate::app::press_repeat_blocked(cx, window, keystroke, true)
                })
            });
        if !stopped {
            wrong.push(*action);
        }
    }
    assert!(
        wrong.is_empty(),
        "act once, but a held key repeats: {wrong:?}"
    );
}

/// Where a repeating action is tried.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Note,
    Code,
    Vim,
    Field,
    Lightbox,
}

fn mode_of(action: &str, context: Option<&str>) -> Option<Mode> {
    Some(match (action.split("::").next()?, context) {
        ("field", _) => Mode::Field,
        ("image_viewer", _) => Mode::Lightbox,
        ("editor", Some("EditorCode")) => Mode::Code,
        ("editor", Some("EditorVim")) if action.contains("Vim") => Mode::Vim,
        ("editor", Some("Editor")) => Mode::Note,
        ("editor", _) => return None,
        _ => Mode::Note,
    })
}

/// Every action that repeats, pressed for real where it applies: the place that applies it has
/// claimed the press (or its field keeps the keys), so the repeats go through.
#[gpui::test]
fn held_repeating_keys_go_on(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, TEXT);
    cx.update(|_, cx| crate::editor::image::bind_keys(cx));
    draw(cx, &ws, SIZE);
    let bindings = bound(cx);
    let note = ws.read_with(cx, |w, _| w.current.clone().expect("a note is open"));
    let mut stopped = vec![];
    let mut tried = 0;
    for mode in [
        Mode::Note,
        Mode::Field,
        Mode::Lightbox,
        Mode::Code,
        Mode::Vim,
    ] {
        if matches!(mode, Mode::Code | Mode::Vim) {
            let mut p = crate::settings::prefs();
            (p.code_keys, p.vim) = (mode == Mode::Code, mode == Mode::Vim);
            crate::settings::set_prefs_for_test(p);
            ws.update(cx, |w, cx| {
                let ed = w.editor.clone().expect("the note");
                ed.update(cx, |_, cx| cx.notify());
            });
        }
        draw(cx, &ws, SIZE);
        for (action, decision) in TABLE {
            // Enter, Tab and Shift+Enter repeat when it is the note that takes them
            let in_note = *decision == Held::ByPlace && action.starts_with("editor::");
            if *decision != Held::Repeats && !in_note {
                continue;
            }
            let Some(binding) = bindings.iter().find(|b| {
                b.action == *action && mode_of(action, b.context.as_deref()) == Some(mode)
            }) else {
                continue;
            };
            // Back may have left the note for the page before it
            cx.update(|window, cx| {
                ws.update(cx, |w, cx| {
                    if w.view != View::Doc {
                        w.open(&note, window, cx);
                    }
                });
            });
            draw(cx, &ws, SIZE);
            caret_mid(&ws, cx, 3);
            match mode {
                Mode::Field => {
                    cx.simulate_keystrokes("cmd-k");
                    draw(cx, &ws, SIZE);
                }
                Mode::Lightbox => {
                    cx.update(|window, cx| {
                        let ed = ws.read(cx).editor.clone().expect("the note");
                        let block = ed.read(cx).core.sel.head.block;
                        ed.update(cx, |e, cx| e.open_lightbox(block, window, cx));
                    });
                    draw(cx, &ws, SIZE);
                }
                _ => {}
            }
            if action.ends_with("MoveSelectionUp") || action.ends_with("MoveSelectionDown") {
                ws.update(cx, |w, cx| {
                    let ed = w.editor.clone().expect("the note");
                    ed.update(cx, |e, _| e.core.sel.anchor.offset = 0);
                });
            }
            let (last, first) = binding.strokes.split_last().expect("a stroke");
            for keystroke in first {
                down(cx, keystroke, false);
                up(cx, keystroke);
            }
            down(cx, last, false);
            let blocked = cx.update(|window, cx| {
                let in_title = false;
                crate::app::press_repeat_blocked(cx, window, last, in_title)
            });
            down(cx, last, true);
            up(cx, last);
            tried += 1;
            if blocked {
                stopped.push((*action, mode));
            }
            // shut whatever the press opened
            match mode {
                Mode::Field | Mode::Lightbox => {
                    cx.simulate_keystrokes("escape");
                    ws.update(cx, |w, cx| {
                        w.search_open = false;
                        cx.notify();
                    });
                }
                _ => {}
            }
            draw(cx, &ws, SIZE);
        }
    }
    assert!(
        stopped.is_empty(),
        "held, these stop after once: {stopped:?}"
    );
    // every repeating action was tried somewhere
    let repeating = TABLE
        .iter()
        .filter(|(a, d)| *d == Held::Repeats || (*d == Held::ByPlace && a.starts_with("editor::")))
        .count();
    assert_eq!(tried, repeating, "each repeating action was pressed once");
}

#[gpui::test]
fn held_new_note_from_the_title_makes_one_note(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, TEXT);
    draw(cx, &ws, SIZE);
    let notes = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| {
        ws.update(cx, |w, _| w.store.list().len())
    };
    let start = notes(&ws, cx);
    // a new note opens with the caret in its title, where the press would be at its origin
    ws.update_in(cx, |w, window, cx| {
        let ed = w.editor.clone().expect("the note is open");
        window.focus(&ed.read(cx).focus.clone(), cx);
        ed.update(cx, |e, _| {
            e.core.sel = crate::editor::core::Selection::caret(crate::editor::core::Pos::new(
                delu_doc::editor::core::TITLE,
                0,
            ));
        });
    });
    draw(cx, &ws, SIZE);
    hold(&ws, cx, "cmd-n", 3);
    assert_eq!(notes(&ws, cx), start + 1, "one press, one note");
}

#[gpui::test]
fn held_toggle_in_a_field_toggles_once(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, TEXT);
    draw(cx, &ws, SIZE);
    caret_mid(&ws, cx, 0);
    cx.simulate_keystrokes("cmd-f");
    draw(cx, &ws, SIZE);
    let open = ws.read_with(cx, |w, _| w.sidebar_open);
    // two repeats: three toggles would end the same as one, two would not
    hold(&ws, cx, "cmd-\\", 1);
    assert_eq!(ws.read_with(cx, |w, _| w.sidebar_open), !open);
}

#[gpui::test]
fn held_arrows_and_tab_keep_stepping_outside_the_note(cx: &mut TestAppContext) {
    let files: Vec<(String, String)> = ["a", "b", "c", "d", "e", "f"]
        .map(|n| (n.to_owned(), format!("# {n}\n\ntext\n")))
        .to_vec();
    let (ws, cx) = open_files(cx, &files);
    draw(cx, &ws, SIZE);
    cx.update(|window, cx| {
        let focus = ws.read(cx).focus.clone();
        window.focus(&focus, cx);
    });
    draw(cx, &ws, SIZE);
    // the sidebar's cursor
    let cursor = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| {
        ws.read_with(cx, |w, _| w.tree_cursor.clone())
    };
    hold(&ws, cx, "home", 0);
    let top = cursor(&ws, cx);
    hold(&ws, cx, "down", 0);
    let one = cursor(&ws, cx);
    hold(&ws, cx, "home", 0);
    hold(&ws, cx, "down", 3);
    let held_down = cursor(&ws, cx);
    assert!(
        one != top && held_down != one && held_down != top,
        "{top:?} {one:?} {held_down:?}"
    );
    // Tab walks on through the window's controls
    let focused = |cx: &mut VisualTestContext| cx.update(|window, cx| window.focused(cx));
    hold(&ws, cx, "tab", 0);
    let first = focused(cx);
    cx.update(|window, cx| {
        let focus = ws.read(cx).focus.clone();
        window.focus(&focus, cx);
    });
    draw(cx, &ws, SIZE);
    hold(&ws, cx, "tab", 2);
    assert!(focused(cx) != first, "held Tab went further than one");
}

#[gpui::test]
fn held_card_letter_acts_once(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(
        cx,
        include_str!(
            "../../../../../platforms/web/delu-library/Essays/Stop making cities build parking.md"
        ),
    );
    draw(cx, &ws, SIZE);
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    for _ in 0..80 {
        cx.run_until_parked();
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(100));
        if ws.read_with(cx, |w, _| !w.reader.cards.is_empty() && !w.reader.reading()) {
            break;
        }
    }
    cx.run_until_parked();
    draw(cx, &ws, SIZE);
    let card = ws.read_with(cx, |w, _| {
        w.reader
            .cards
            .iter()
            .find(|c| !c.is_own())
            .map(|c| c.id.clone())
            .expect("a Delu card")
    });
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| w.reader_select(Some(card.clone()), window, cx));
        let focus = ws.read(cx).reader.focus.clone();
        window.focus(&focus, cx);
    });
    draw(cx, &ws, SIZE);
    let pinned = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| {
        ws.read_with(cx, |w, _| {
            w.reader
                .cards
                .iter()
                .find(|c| c.id == card)
                .map(|c| c.state == delu_annot::State::Pinned)
        })
    };
    assert_eq!(pinned(&ws, cx), Some(false), "setup");
    hold(&ws, cx, "p", 1);
    assert_eq!(
        pinned(&ws, cx),
        Some(true),
        "held P pins once, it does not pin and unpin"
    );
}

#[gpui::test]
fn held_return_walks_one_getting_started_screen(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, TEXT);
    draw(cx, &ws, SIZE);
    ws.update(cx, |w, cx| w.gs_open_at(0, false, cx));
    draw(cx, &ws, SIZE);
    let step = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| {
        ws.read_with(cx, |w, _| w.getting_started.step)
    };
    let first = step(&ws, cx);
    hold(&ws, cx, "enter", 3);
    assert_eq!(step(&ws, cx), first + 1, "Return acts once");
}
