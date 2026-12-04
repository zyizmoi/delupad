//! Draws the main views of a real `Workspace` on GPUI's test platform, in a debug build, so the
//! debug_asserts GPUI only checks there (`.hover()` twice on one element, a second tooltip, ...)
//! fail `cargo test` instead of the owner's native debug build. The web build is release-like and
//! never trips them. The library is in memory (`TopFolders::transient`): nothing is read from or
//! written to a real library.
//!
//! `cargo test -p delu-pad --bin delu-pad app::render_tests`

use super::{View, Workspace};
use crate::delu_graph::ui::Mode;
use crate::settings::Page;
use crate::shared_store::SharedStore;
use gpui::{Entity, TestAppContext, VisualTestContext, px, size};

/// A phone, a tablet and a desktop window.
const SIZES: [(f32, f32); 3] = [(390., 844.), (820., 1100.), (1360., 900.)];

fn open(cx: &mut TestAppContext) -> (Entity<Workspace>, &mut VisualTestContext) {
    cx.update(|cx| {
        crate::input::bind_keys(cx);
        crate::editor::keymap::bind_keys(cx);
        super::bind_keys(cx);
        crate::themes::load(&crate::settings::prefs().theme_id(), false, Vec::new);
        cx.set_global(SharedStore::with_top_folders(
            delu_doc::top_folders::TopFolders::transient(),
        ));
    });
    cx.add_window_view(Workspace::new)
}

fn draw(cx: &mut VisualTestContext, ws: &Entity<Workspace>, (w, h): (f32, f32)) {
    cx.simulate_resize(size(px(w), px(h)));
    // The window draws its own root (deferred draws such as the palette need the real frame).
    ws.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
}

#[gpui::test]
fn main_views_draw(cx: &mut TestAppContext) {
    let (ws, cx) = open(cx);
    for s in SIZES {
        draw(cx, &ws, s);
        for v in [View::Default, View::Folder, View::Trash] {
            ws.update(cx, |w, cx| w.show_view(v, cx));
            draw(cx, &ws, s);
        }
    }
}

/// 回收站 opened from a page goes back to it (not into 设置) when closed.
#[gpui::test]
fn trash_closes_back_to_where_it_was_opened(cx: &mut TestAppContext) {
    let (ws, cx) = open(cx);
    ws.update_in(cx, |w, window, cx| {
        w.show_view(View::Default, cx);
        w.show_view(View::Trash, cx);
        assert_eq!(w.view, View::Trash);
        // close is Back: a step deferred to after the event
        w.close_settings(window, cx);
    });
    cx.run_until_parked();
    assert_eq!(ws.read_with(cx, |w, _| w.view), View::Default);
}

#[gpui::test]
fn settings_pages_draw(cx: &mut TestAppContext) {
    let (ws, cx) = open(cx);
    let pages = [
        Page::General,
        Page::Editor,
        Page::Appearance,
        Page::Reader,
        Page::Graph,
        Page::Shortcuts,
        Page::Library,
        Page::About,
    ];
    for s in SIZES {
        for p in pages {
            ws.update(cx, |w, cx| w.open_settings(p, cx));
            draw(cx, &ws, s);
        }
    }
}

#[gpui::test]
fn graph_views_draw(cx: &mut TestAppContext) {
    let (ws, cx) = open(cx);
    for s in SIZES {
        for m in [Mode::Graph, Mode::Tensions, Mode::Proposed, Mode::Table] {
            ws.update(cx, |w, cx| w.gx_open(m, cx));
            draw(cx, &ws, s);
        }
    }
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

/// A window with one real note open (a temporary library, never a user's), the caret in it.
fn open_with_note(cx: &mut TestAppContext) -> (Entity<Workspace>, &mut VisualTestContext) {
    open_library(cx, &["Parking"])
}

/// The same with two notes.
fn open_with_two_notes(cx: &mut TestAppContext) -> (Entity<Workspace>, &mut VisualTestContext) {
    open_library(cx, &["Parking", "Newsletter"])
}

fn open_library<'a>(
    cx: &'a mut TestAppContext,
    names: &[&str],
) -> (Entity<Workspace>, &'a mut VisualTestContext) {
    let dir =
        std::env::temp_dir().join(format!("delu-voice-test-{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(&dir).expect("temp library");
    for name in names {
        std::fs::write(
            dir.join(format!("{name}.md")),
            format!("# {name}\n\nCities copy the same parking quota.\n"),
        )
        .expect("note");
    }
    cx.update(|cx| {
        crate::input::bind_keys(cx);
        crate::editor::keymap::bind_keys(cx);
        super::bind_keys(cx);
        crate::themes::load(&crate::settings::prefs().theme_id(), false, Vec::new);
        cx.set_global(SharedStore::with_top_folders(
            delu_doc::top_folders::TopFolders::transient(),
        ));
        cx.global::<SharedStore>().add_folder(&dir).expect("added");
    });
    let (ws, cx) = cx.add_window_view(Workspace::new);
    cx.run_until_parked();
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| {
            let id = w
                .entries
                .iter()
                .next()
                .map(|e| e.id.clone())
                .expect("the note is listed");
            w.open(&id, window, cx);
        })
    });
    cx.run_until_parked();
    (ws, cx)
}

/// Filing a voice note into the open note reloads it from inside a click or a key handler, with this
/// window on GPUI's stack: it must not read that window again ("already on the stack", then RefCell
/// panics, and the app froze).
#[gpui::test]
fn refreshing_the_open_note_inside_an_update_does_not_re_enter(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    cx.update(|_window, cx| {
        ws.update(cx, |w, cx| {
            w.unsaved = false;
            assert!(w.current.is_some());
            assert!(w.refresh_external(None, cx));
        })
    });
}

const WORDS: &str =
    "Cities keep copying the same parking quota from each other and nobody checks the numbers.";

/// Esc, 1 to 3 and Enter reach the voice card while the caret is in the note.
#[gpui::test]
fn voice_card_keys_beat_the_editor(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1360., 900.));
    ws.update(cx, |w, cx| w.voice_test_card(WORDS, cx));
    draw(cx, &ws, (1360., 900.));
    ws.read_with(cx, |w, _| {
        assert_eq!(w.voice.surface, crate::voice::Surface::Card)
    });
    // put the caret back in the note, as a click there does
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| {
            if let Some(ed) = w.editor.clone() {
                window.focus(&ed.read(cx).focus.clone(), cx);
            }
        })
    });
    cx.update(|window, cx| {
        ws.read_with(cx, |w, cx| {
            let ed = w.editor.as_ref().expect("the note is open");
            assert!(
                ed.read(cx).focus.is_focused(window),
                "the caret is in the note"
            );
        })
    });
    cx.simulate_keystrokes("2");
    ws.read_with(cx, |w, cx| {
        assert!(w.voice.surface == crate::voice::Surface::Card);
        // the digit picked a row; it was not typed into the note
        let text = w
            .editor
            .as_ref()
            .expect("editor")
            .read(cx)
            .core
            .doc
            .plain_text();
        assert!(!text.contains('2'), "{text}");
    });
    cx.simulate_keystrokes("escape");
    draw(cx, &ws, (1360., 900.));
    ws.read_with(cx, |w, _| {
        assert_eq!(w.voice.surface, crate::voice::Surface::Closed)
    });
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

/// Esc stops a running Check me while the caret is in the note, before the editor spends it.
#[gpui::test]
fn escape_stops_a_running_check_me_with_the_caret_in_the_note(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1360., 900.));
    let (tx, mut rx) = futures::channel::oneshot::channel::<()>();
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| {
            w.reader.cancel = Some(tx);
            if let Some(ed) = w.editor.clone() {
                window.focus(&ed.read(cx).focus.clone(), cx);
            }
        })
    });
    cx.simulate_keystrokes("escape");
    assert!(
        matches!(rx.try_recv(), Ok(Some(()))),
        "the run was told to stop"
    );
    ws.read_with(cx, |w, _| assert!(w.reader.cancel.is_none()));
}

/// Back from a note opened off the Graph returns to it as it was left: the note in focus, the camera.
#[gpui::test]
fn graph_comes_back_with_its_focus_and_camera(cx: &mut TestAppContext) {
    use crate::delu_graph::ui::scene::Camera;
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1360., 900.));
    let (id, rel) = ws.read_with(cx, |w, _| {
        let e = w.entries.iter().next().expect("a note");
        (e.id.clone(), e.meta.rel.clone())
    });
    ws.update(cx, |w, cx| w.gx_open(Mode::Graph, cx));
    draw(cx, &ws, (1360., 900.));
    ws.update(cx, |w, cx| {
        w.gx.selected = Some(rel.clone());
        w.gx.touched.set(true);
        w.gx.cam.set(Some(Camera {
            x: 10.,
            y: 20.,
            zoom: 0.65,
        }));
        cx.notify();
    });
    ws.update_in(cx, |w, window, cx| w.open(&id, window, cx));
    draw(cx, &ws, (1360., 900.));
    ws.update_in(cx, |w, window, cx| {
        w.go(crate::nav_history::Dir::Back, window, cx)
    });
    draw(cx, &ws, (1360., 900.));
    ws.read_with(cx, |w, _| {
        assert_eq!(w.view, View::Graph);
        assert_eq!(w.gx.selected.as_deref(), Some(rel.as_str()), "the focus");
        let c = w.gx.cam.get().expect("a camera");
        assert!((c.zoom - 0.65).abs() < 1e-3, "zoom {}", c.zoom);
    });
}

/// Enter in the Graph opens the note in focus, not the sidebar's cursor row.
#[gpui::test]
fn enter_in_the_graph_opens_the_focused_note(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_two_notes(cx);
    draw(cx, &ws, (1360., 900.));
    let (first, second) = ws.read_with(cx, |w, _| {
        let mut it = w.entries.iter().map(|e| (e.id.clone(), e.meta.rel.clone()));
        (it.next().expect("one"), it.next().expect("two"))
    });
    ws.update_in(cx, |w, window, cx| w.open(&first.0, window, cx));
    ws.update(cx, |w, cx| w.gx_open(Mode::Graph, cx));
    draw(cx, &ws, (1360., 900.));
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| {
            w.gx.selected = Some(second.1.clone());
            window.focus(&w.focus.clone(), cx);
        })
    });
    cx.simulate_keystrokes("enter");
    ws.read_with(cx, |w, _| {
        assert_eq!(w.current.as_deref(), Some(second.0.as_str()))
    });
}

/// Esc shuts the open cadence menu before the editor sees it.
#[gpui::test]
fn escape_closes_the_cadence_menu_with_the_caret_in_the_note(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1360., 900.));
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| {
            w.shell.cadence_open = true;
            if let Some(ed) = w.editor.clone() {
                window.focus(&ed.read(cx).focus.clone(), cx);
            }
        })
    });
    cx.simulate_keystrokes("escape");
    ws.read_with(cx, |w, _| assert!(!w.shell.cadence_open));
}

/// "Put it here" on the open note, from inside a handler (the path that froze the app).
#[gpui::test]
fn putting_a_voice_note_into_the_open_note_does_not_freeze(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1360., 900.));
    ws.update(cx, |w, cx| w.voice_test_card(WORDS, cx));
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
            assert_eq!(w.voice.surface, crate::voice::Surface::Closed);
        })
    });
    draw(cx, &ws, (1360., 900.));
}

/// Files into the open note, undoes, and the file holds the original bytes again; the open editor
/// shows them too and a later save does not put the filing back.
#[gpui::test]
fn undoing_a_filing_into_the_open_note_restores_the_bytes(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1360., 900.));
    ws.update(cx, |w, cx| w.voice_test_card(WORDS, cx));
    let (path, before) = ws.read_with(cx, |w, _| {
        let id = w.current.clone().expect("open");
        let p = w.store.file_path(&id).expect("path");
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

/// A library with one note in a subfolder, open (voice filing tests).
fn open_in_subfolder(
    cx: &mut TestAppContext,
) -> (
    Entity<Workspace>,
    &mut VisualTestContext,
    std::path::PathBuf,
) {
    let dir =
        std::env::temp_dir().join(format!("delu-voice-test-{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(dir.join("Essays")).expect("temp library");
    std::fs::write(
        dir.join("Essays/Parking.md"),
        "# Parking\n\nCities copy the same parking quota.\n",
    )
    .expect("note");
    cx.update(|cx| {
        crate::input::bind_keys(cx);
        crate::editor::keymap::bind_keys(cx);
        super::bind_keys(cx);
        crate::themes::load(&crate::settings::prefs().theme_id(), false, Vec::new);
        cx.set_global(SharedStore::with_top_folders(
            delu_doc::top_folders::TopFolders::transient(),
        ));
        cx.global::<SharedStore>().add_folder(&dir).expect("added");
    });
    let (ws, cx) = cx.add_window_view(Workspace::new);
    cx.run_until_parked();
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| {
            let id = w
                .entries
                .iter()
                .find(|e| e.meta.rel.ends_with("Parking.md"))
                .map(|e| e.id.clone())
                .expect("the note is listed");
            w.open(&id, window, cx);
        })
    });
    cx.run_until_parked();
    (ws, cx, dir)
}

/// Filing to Inbox from a note in a subfolder writes the library's Inbox.md (spec 7.6), not a
/// note beside the open one.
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
#[gpui::test]
fn undo_after_editing_the_filed_paragraph_leaves_it_and_says_so(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1360., 900.));
    ws.update(cx, |w, cx| w.voice_test_card(WORDS, cx));
    let path = ws.read_with(cx, |w, _| {
        let id = w.current.clone().expect("open");
        w.store.file_path(&id).expect("path")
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
