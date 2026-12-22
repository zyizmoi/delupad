//! What a note's listed row gives the open note (its editor's width, Markdown flag, pin and
//! reading mode, its visit stamp, its sibling pages), and the top bar's reader buttons (the Delu mark, Connections, Check me) belong to the open
//! note, whichever way it became open: no note switch is needed to bring them.
//!
//! The reader's path and bridge, which decide those buttons, are bound by `Workspace::bind_open_note`.
//! A note opened before its listing came back (a folder just added opens its first note at
//! once, and the listing is off the main thread) found no row to bind to; the listing landing
//! binds it (`Workspace::loaded`, through `bind_listed_row`), and never rebuilds a reader that
//! is already bound to the note.

use super::{a_card, draw, mock_bridge, open, open_with_note, open_with_text, plain_frame};
use crate::app::Workspace;
use crate::delu_reader::state::{Hold, StatusAction};
use gpui::{Entity, Focusable, Modifiers, TestAppContext, VisualTestContext};

/// The three buttons the bar shows for an open note, drawn on this frame.
fn buttons(cx: &mut VisualTestContext) -> [bool; 3] {
    ["reader-status", "tb-conn", "reader-check"].map(|s| cx.debug_bounds(s).is_some())
}

fn assert_buttons(cx: &mut VisualTestContext, when: &str) {
    assert_eq!(
        buttons(cx),
        [true; 3],
        "the Delu mark, Connections and Check me are drawn {when}"
    );
}

/// What the Delu mark's popover would offer on the open note.
fn popover_action(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> Option<StatusAction> {
    let id = ws.entity_id();
    ws.read_with(cx, |w, app| w.reader.status_popover(app, id).1)
}

/// A library holding only the tour, listed apart from the window: what the app's own listing
/// hands back after the window already opened the tour.
fn tour_and_its_listing(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> (String, Vec<crate::store::Entry>, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!(
        "delu-reader-buttons-{}",
        uuid::Uuid::new_v4().simple()
    ));
    std::fs::create_dir_all(&dir).expect("library folder");
    let id = crate::welcome::seed_tutorial(&dir)
        .expect("seeded")
        .expect("the tour's id");
    // a second page beside the tour, for the sub-pages list
    std::fs::write(
        dir.join("Delupad Welcome").join("Beside the tour.md"),
        "# Beside the tour\n\nA second page.\n",
    )
    .expect("a page beside the tour");
    let entries = ws.update(cx, |w, _| {
        w.store.add_folder(&dir).expect("added");
        w.store.list()
    });
    (id, entries, dir)
}

/// Opens the tour before the listing that holds it, as a first run does, then lets the listing
/// land. `state` sets one of the three AI states once the note is bound.
fn listing_lands_after_the_note_opened(
    cx: &mut TestAppContext,
    state: fn(&Entity<Workspace>, &mut VisualTestContext),
    offers: StatusAction,
) {
    let (ws, cx) = open(cx);
    draw(cx, &ws, (1440., 900.));
    let (id, entries, dir) = tour_and_its_listing(&ws, cx);
    cx.update(|window, app| ws.update(app, |w, cx| w.open(&id, window, cx)));
    cx.run_until_parked();
    plain_frame(cx);
    assert_eq!(
        ws.read_with(cx, |w, _| w.current.clone()),
        Some(id.clone()),
        "the tour is the open note"
    );
    cx.update(|window, app| ws.update(app, |w, cx| w.loaded(entries, window, cx)));
    cx.run_until_parked();
    plain_frame(cx);
    plain_frame(cx);
    assert_eq!(
        ws.read_with(cx, |w, _| w.current.clone()),
        Some(id),
        "no note switch: the same note stays open"
    );
    state(&ws, cx);
    plain_frame(cx);
    assert_buttons(cx, "for the first note once its listing landed");
    assert_eq!(popover_action(&ws, cx), Some(offers));
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui::test]
fn first_note_opened_before_its_listing_has_the_buttons_with_no_ai(cx: &mut TestAppContext) {
    listing_lands_after_the_note_opened(
        cx,
        |ws, cx| ws.update(cx, |w, _| w.reader.held = Hold::NoProvider),
        StatusAction::OpenAiSettings,
    );
}

#[gpui::test]
fn first_note_opened_before_its_listing_has_the_buttons_with_ai_on(cx: &mut TestAppContext) {
    listing_lands_after_the_note_opened(
        cx,
        |ws, cx| {
            mock_bridge(ws, cx);
            ws.update(cx, |w, _| w.reader.held = Hold::None);
        },
        StatusAction::CheckMe,
    );
}

#[gpui::test]
fn first_note_opened_before_its_listing_has_the_buttons_with_ai_off(cx: &mut TestAppContext) {
    listing_lands_after_the_note_opened(
        cx,
        |ws, cx| {
            mock_bridge(ws, cx);
            ws.update(cx, |w, _| {
                w.reader.held = Hold::None;
                w.reader.consent_held = true;
            });
        },
        StatusAction::ReviewConsent,
    );
}

/// A beta first run on a window with no library: Getting started makes one, opens the tour, and
/// every screen after it keeps the buttons, with no note switch.
#[gpui::test]
fn walking_the_getting_started_tour_keeps_the_buttons_on_the_first_note(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    crate::buildinfo::set_ships_demo_for_test(Some(false));
    let (ws, cx) = open(cx);
    let parent = std::env::temp_dir().join(format!(
        "delu-reader-buttons-gs-{}",
        uuid::Uuid::new_v4().simple()
    ));
    std::fs::create_dir_all(&parent).expect("parent");
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.getting_started_seen = false, cx);
        w.gs_open_at(1, true, cx);
        w.getting_started.awaiting_create = true;
        w.getting_started.pending_parent = Some(parent.clone());
        w.gs_refresh_folder_line();
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    let mut tour = None;
    for step in 0..8 {
        let b = cx.debug_bounds("gs-next").expect("the primary is drawn");
        cx.simulate_click(b.center(), Modifiers::none());
        cx.run_until_parked();
        plain_frame(cx);
        let (open_flow, current) =
            ws.read_with(cx, |w, _| (w.getting_started.open, w.current.clone()));
        if let Some(id) = current {
            // the first note stays the one open from the moment it opens
            assert_eq!(
                tour.get_or_insert(id.clone()),
                &id,
                "no note switch at step {step}"
            );
            assert_buttons(cx, &format!("on the tour note at step {step}"));
        }
        if !open_flow {
            break;
        }
    }
    assert!(tour.is_some(), "Getting started opened the tour");
    assert!(
        !ws.read_with(cx, |w, _| w.getting_started.open),
        "the flow ended"
    );
    assert_buttons(cx, "after the tour ended");
    crate::buildinfo::set_ships_demo_for_test(None);
    let _ = std::fs::remove_dir_all(parent);
    crate::design::motion::set_test_level(None);
}

/// App start with a library that already has a note open (no switch since).
#[gpui::test]
fn a_library_that_starts_on_a_note_has_the_buttons(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1440., 900.));
    assert!(ws.read_with(cx, |w, _| w.current.is_some()));
    assert_buttons(cx, "for the note the window started on");
}

/// The tour opened before its listing, with non-default row state: a wide page, reading mode and
/// a pinned outline (set in the store, so the listing carries them), then the listing lands.
/// Everything the row gives an open note is there with no note switch.
fn open_before_listing_with_row_state(
    cx: &mut TestAppContext,
) -> (
    Entity<Workspace>,
    &mut VisualTestContext,
    String,
    std::path::PathBuf,
) {
    let (ws, cx) = open(cx);
    draw(cx, &ws, (1440., 900.));
    let (id, entries, dir) = tour_and_its_listing(&ws, cx);
    ws.update(cx, |w, _| {
        w.store
            .update_meta(&id, |m| {
                m.width = crate::store::PageWidth::Wide;
                m.reading = true;
                m.catalogue_closed = false;
            })
            .expect("row state saved");
    });
    let entries = ws.update(cx, |w, _| {
        let _ = &entries;
        w.store.list()
    });
    cx.update(|window, app| ws.update(app, |w, cx| w.open(&id, window, cx)));
    cx.run_until_parked();
    cx.update(|window, app| ws.update(app, |w, cx| w.loaded(entries, window, cx)));
    cx.run_until_parked();
    plain_frame(cx);
    (ws, cx, id, dir)
}

#[gpui::test]
fn a_note_opened_before_its_listing_gets_its_page_width_pin_and_reading_mode(
    cx: &mut TestAppContext,
) {
    let (ws, cx, id, dir) = open_before_listing_with_row_state(cx);
    let (width, pinned, reading, markdown) = ws.read_with(cx, |w, app| {
        let e = w.editor.as_ref().expect("the editor").read(app);
        (e.page_width, e.cat_pinned, e.read_only, e.markdown)
    });
    assert_eq!(width, crate::store::PageWidth::Wide, "the row's page width");
    assert!(pinned, "the row's pinned outline");
    assert!(reading, "the row's reading mode");
    assert!(
        markdown,
        "the note is a Markdown file, so its editor is a Markdown editor"
    );
    assert_eq!(ws.read_with(cx, |w, _| w.current.clone()), Some(id));
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui::test]
fn a_note_opened_before_its_listing_gets_its_dates_and_visit_stamp(cx: &mut TestAppContext) {
    let (ws, cx, id, dir) = open_before_listing_with_row_state(cx);
    let (modified, created, row_modified, row_created, opened) = ws.read_with(cx, |w, app| {
        let e = w.editor.as_ref().expect("the editor").read(app);
        let row = w.entries.iter().find(|r| r.id == id).expect("the row");
        (
            e.modified,
            e.created,
            row.meta.modified,
            row.meta.created,
            row.meta.opened,
        )
    });
    assert_eq!(
        modified, row_modified,
        "the status line's edited date is the row's"
    );
    assert_eq!(created, row_created, "the created date is the row's");
    assert!(opened > 0, "the row carries the visit the open made");
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui::test]
fn a_note_opened_before_its_listing_gets_its_sibling_pages(cx: &mut TestAppContext) {
    let (ws, cx, id, dir) = open_before_listing_with_row_state(cx);
    let (pages, expected) = ws.read_with(cx, |w, app| {
        let mine = w.entries.iter().find(|r| r.id == id).expect("the row");
        let mut got: Vec<String> = w
            .editor
            .as_ref()
            .expect("the editor")
            .read(app)
            .sub_pages
            .iter()
            .map(|p| p.title.clone())
            .collect();
        got.sort();
        let mut want: Vec<String> = w
            .entries
            .iter()
            .filter(|r| r.id != id && r.meta.parent == mine.meta.parent)
            .map(|r| r.title.clone())
            .collect();
        want.sort();
        (got, want)
    });
    assert!(
        !expected.is_empty(),
        "the library has pages beside the tour"
    );
    assert_eq!(pages, expected, "the page list a sub-pages block shows");
    let _ = std::fs::remove_dir_all(dir);
}

/// What is derived from the listing on every frame (the crumb's folder, the sidebar's row for
/// the open note, the library's active folder) needs no rebinding: it is right as soon as the
/// rows are there, and the store-side state (the active folder and its page view) was set by
/// the open itself, which does not read the listing.
#[gpui::test]
fn the_crumb_sidebar_row_and_active_folder_follow_the_listing(cx: &mut TestAppContext) {
    let (ws, cx) = open(cx);
    draw(cx, &ws, (1440., 900.));
    let (id, entries, dir) = tour_and_its_listing(&ws, cx);
    cx.update(|window, app| ws.update(app, |w, cx| w.open(&id, window, cx)));
    cx.run_until_parked();
    let (active, top) = ws.read_with(cx, |w, _| (w.store.active_top(), w.store.top_of(&id)));
    assert!(
        top.is_some(),
        "the store knows the note's folder with no listing"
    );
    assert_eq!(active, top, "the open set the library's active folder");
    cx.update(|window, app| ws.update(app, |w, cx| w.loaded(entries, window, cx)));
    cx.run_until_parked();
    plain_frame(cx);
    // unfolding the way to the open note reads the listing too (the first-run tour's folder is
    // folded: opening a page leaves the folders as they are, #556)
    ws.update(cx, |w, cx| {
        w.reveal_in_tree(&id);
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    let (row, crumb, tree_row) = ws.read_with(cx, |w, _| {
        let row = w.row_of(&id);
        (
            row.clone(),
            w.ancestors(&id)
                .iter()
                .map(|e| e.title.clone())
                .collect::<Vec<_>>(),
            w.tree_rows().iter().any(|(r, _)| *r == row),
        )
    });
    assert_eq!(
        crumb.last().map(String::as_str),
        Some("Delupad Welcome"),
        "the crumb's folder"
    );
    assert!(tree_row, "the sidebar lists the open note's row ({row})");
    let _ = std::fs::remove_dir_all(dir);
}

/// A reply half-typed on one of Delu's cards: the words, the card and the keys are the writer's
/// own, and no rebind of the panels (an open of the same note, a late listing, focus mode, a new
/// window size) takes them back. The draft belongs to the note's card, not to the field or the
/// panel that is rebuilt around it.
fn with_half_typed_reply(
    cx: &mut TestAppContext,
) -> (Entity<Workspace>, &mut VisualTestContext, String) {
    let (ws, cx) = open_with_text(
        cx,
        "# Parking\n\nEveryone always loves this parking quota and nobody disagrees with it at all.\n\nA second paragraph to type in.\n",
    );
    ws.update(cx, |w, _| w.reader.window_active = true);
    draw(cx, &ws, (1440., 900.));
    let card = a_card(&ws, cx);
    cx.update(|window, app| ws.update(app, |w, cx| w.reader_begin_reply(&card, window, cx)));
    cx.simulate_input("half ");
    plain_frame(cx);
    assert_eq!(
        reply_state(&ws, cx),
        (Some(card.clone()), true, "half ".to_owned()),
        "setup: the reply is open with its words"
    );
    (ws, cx, card)
}

/// The open reply's card, whether its field has the keys, and its words.
fn reply_state(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> (Option<String>, bool, String) {
    cx.update(|window, app| {
        ws.update(app, |w, cx| {
            (
                w.reader.replying.clone(),
                w.reader.reply_field.focus_handle(cx).is_focused(window),
                w.reader.reply_field.read(cx).text.to_string(),
            )
        })
    })
}

/// Runs `rebind`, lets everything it started settle, and checks the reply is as it was.
fn the_reply_survives(
    cx: &mut TestAppContext,
    what: &str,
    rebind: fn(&Entity<Workspace>, &mut VisualTestContext),
) {
    let (ws, cx, card) = with_half_typed_reply(cx);
    rebind(&ws, cx);
    cx.run_until_parked();
    plain_frame(cx);
    plain_frame(cx);
    assert_eq!(
        reply_state(&ws, cx),
        (Some(card), true, "half ".to_owned()),
        "{what}: the reply keeps its card, the keys and its words"
    );
}

#[gpui::test]
fn a_reply_survives_the_note_being_opened_again(cx: &mut TestAppContext) {
    the_reply_survives(cx, "the same note opened again", |ws, cx| {
        cx.update(|window, app| {
            ws.update(app, |w, cx| {
                let id = w.current.clone().expect("a note");
                w.open(&id, window, cx);
            })
        });
    });
}

#[gpui::test]
fn a_reply_survives_the_readers_open(cx: &mut TestAppContext) {
    the_reply_survives(cx, "the reader's open (retry)", |ws, cx| {
        cx.update(|window, app| ws.update(app, |w, cx| w.reader_open(window, cx)));
    });
}

#[gpui::test]
fn a_reply_survives_the_open_notes_bind(cx: &mut TestAppContext) {
    the_reply_survives(cx, "the open note's bind", |ws, cx| {
        cx.update(|window, app| ws.update(app, |w, cx| w.bind_open_note(window, cx)));
    });
}

#[gpui::test]
fn a_reply_survives_a_listing_that_holds_the_notes_row(cx: &mut TestAppContext) {
    the_reply_survives(cx, "a listing with the row", |ws, cx| {
        let listing = ws.update(cx, |w, _| w.store.list());
        cx.update(|window, app| ws.update(app, |w, cx| w.loaded(listing, window, cx)));
    });
}

/// A listing that lands while the open note's row is missing from the window's rows binds the
/// note's row, and nothing else.
#[gpui::test]
fn a_reply_survives_a_listing_landing_while_the_row_is_missing(cx: &mut TestAppContext) {
    the_reply_survives(cx, "a listing landing late", |ws, cx| {
        let listing = ws.update(cx, |w, _| w.store.list());
        ws.update(cx, |w, _| w.entries.set(Vec::new()));
        cx.update(|window, app| ws.update(app, |w, cx| w.loaded(listing, window, cx)));
    });
}

#[gpui::test]
fn a_reply_survives_focus_mode_in_and_out(cx: &mut TestAppContext) {
    the_reply_survives(cx, "focus mode in and out", |ws, cx| {
        cx.update(|window, app| ws.update(app, |w, cx| w.toggle_focus(window, cx)));
        cx.run_until_parked();
        plain_frame(cx);
        cx.update(|window, app| ws.update(app, |w, cx| w.toggle_focus(window, cx)));
    });
}

/// A window too narrow to draw the card has no field to hold the keys, so the reply closes; its
/// words stay the card's draft, and opening the reply again shows them.
#[gpui::test]
fn a_reply_closed_by_a_narrow_window_keeps_its_words(cx: &mut TestAppContext) {
    let (ws, cx, card) = with_half_typed_reply(cx);
    for size in [(390., 800.), (1440., 900.)] {
        cx.simulate_resize(gpui::size(gpui::px(size.0), gpui::px(size.1)));
        draw(cx, &ws, size);
        cx.run_until_parked();
    }
    assert_eq!(
        ws.read_with(cx, |w, _| w.reader.drafts.get(&card).cloned()),
        Some("half ".to_owned()),
        "the card's draft is still its words"
    );
    cx.update(|window, app| ws.update(app, |w, cx| w.reader_begin_reply(&card, window, cx)));
    assert_eq!(
        reply_state(&ws, cx),
        (Some(card), true, "half ".to_owned()),
        "opening the reply again reads them back"
    );
}

/// A window a little narrower still draws the card: the reply stays open with its keys.
#[gpui::test]
fn a_reply_survives_a_window_that_changes_size(cx: &mut TestAppContext) {
    the_reply_survives(cx, "a window a little narrower and back", |ws, cx| {
        for size in [(1240., 900.), (1440., 900.)] {
            cx.simulate_resize(gpui::size(gpui::px(size.0), gpui::px(size.1)));
            draw(cx, ws, size);
        }
    });
}

#[gpui::test]
fn a_reply_survives_the_panel_being_refreshed_and_the_draft_saved(cx: &mut TestAppContext) {
    the_reply_survives(cx, "a refresh and a save of the drafts", |ws, cx| {
        ws.update(cx, |w, cx| {
            w.reader_refresh(cx);
            w.reader_keep_drafts(cx);
            w.reader_refresh(cx);
        });
    });
}

/// The words are the card's draft as they are typed, with no pause and no save between: the
/// field only shows them, so whatever is rebuilt around it has them to read back.
#[gpui::test]
fn typed_words_are_the_cards_draft_at_once(cx: &mut TestAppContext) {
    let (ws, cx, card) = with_half_typed_reply(cx);
    assert_eq!(
        ws.read_with(cx, |w, _| w.reader.drafts.get(&card).cloned()),
        Some("half ".to_owned()),
        "the draft holds the words before any timer ran"
    );
    cx.simulate_input("more");
    assert_eq!(
        ws.read_with(cx, |w, _| w.reader.drafts.get(&card).cloned()),
        Some("half more".to_owned()),
        "and follows every key"
    );
}

/// Another path listed the open note first (a re-list, a save): the listing that lands after it
/// still binds the reader, which gives the top bar Delu and makes Check me work.
#[gpui::test]
fn a_note_listed_by_another_path_first_is_still_bound(cx: &mut TestAppContext) {
    let (ws, cx) = open(cx);
    draw(cx, &ws, (390., 844.));
    let (id, entries, dir) = tour_and_its_listing(&ws, cx);
    cx.update(|window, app| ws.update(app, |w, cx| w.open(&id, window, cx)));
    cx.run_until_parked();
    ws.update(cx, |w, _| {
        let rows = w.store.list();
        w.entries.set(rows);
    });
    cx.update(|window, app| ws.update(app, |w, cx| w.loaded(entries, window, cx)));
    cx.run_until_parked();
    assert!(ws.read_with(cx, |w, _| w.reader.path.is_some()));
    let _ = std::fs::remove_dir_all(dir);
}

/// A press of Check me on a page Delu does not have says why, in one line.
#[gpui::test]
fn check_me_says_why_on_a_page_delu_does_not_have(cx: &mut TestAppContext) {
    let (ws, cx) = open(cx);
    draw(cx, &ws, (390., 844.));
    let (id, entries, dir) = tour_and_its_listing(&ws, cx);
    cx.update(|window, app| ws.update(app, |w, cx| w.loaded(entries, window, cx)));
    let press = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| {
        ws.update(cx, |w, cx| w.reader_check_me(cx));
        cx.run_until_parked();
        cx.update(|_, app| crate::design::toast::titles(app))
    };
    let says = |shown: Vec<String>, line: &str| {
        assert!(shown.iter().any(|t| t == line), "{line:?} not in {shown:?}");
    };
    says(press(&ws, cx), "Open a note, then press Check me.");

    // a file opened from outside the folders
    let outside = std::env::temp_dir().join(format!("{}.md", uuid::Uuid::new_v4().simple()));
    std::fs::write(&outside, "# Outside\n\nWords.\n").expect("a file outside");
    let local = ws.update(cx, |w, _| {
        let local = w.store.open_local(&outside).expect("opened");
        let rows = w.store.list();
        w.entries.set(rows);
        local
    });
    cx.update(|window, app| ws.update(app, |w, cx| w.open(&local, window, cx)));
    cx.run_until_parked();
    says(
        press(&ws, cx),
        "Delu does not read files outside your folders.",
    );

    // a note of the folders that lost its binding
    cx.update(|window, app| ws.update(app, |w, cx| w.open(&id, window, cx)));
    cx.run_until_parked();
    ws.update(cx, |w, _| w.reader.path = None);
    says(
        press(&ws, cx),
        "Delu could not open this note. Open it again to try.",
    );

    // the folder's own Delu files would not open
    cx.update(|window, app| ws.update(app, |w, cx| w.open(&local, window, cx)));
    cx.update(|window, app| ws.update(app, |w, cx| w.open(&id, window, cx)));
    cx.run_until_parked();
    mock_bridge(&ws, cx);
    ws.update(cx, |w, _| w.reader.bridge = None);
    says(press(&ws, cx), "Delu could not start for this folder.");
    let _ = std::fs::remove_file(outside);
    let _ = std::fs::remove_dir_all(dir);
}
