//! Voice filing and undo across two voice notes, and routing off the UI thread. Library data is
//! temporary (never a user's).

use gpui::{Entity, TestAppContext, VisualTestContext};

use super::store;
use crate::app::Workspace;
use crate::shared_store::SharedStore;
use delu_voice::{Target, VoiceEvent};

const WORDS: &str =
    "Cities keep copying the same parking quota from each other and nobody checks the numbers.";

/// A window over a temporary library with one note, Parking, open.
fn open_parking(cx: &mut TestAppContext) -> (Entity<Workspace>, &mut VisualTestContext) {
    crate::test_state::fresh(cx);
    let dir = delu_doc::test_dir::test_dir("delu-voice-flow");
    std::fs::write(
        dir.join("Parking.md"),
        "# Parking\n\nCities copy the same parking quota.\n",
    )
    .expect("note");
    cx.update(|cx| {
        crate::input::bind_keys(cx);
        crate::editor::keymap::bind_keys(cx);
        crate::app::bind_keys(cx);
        crate::regions::bind_keys(cx);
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

/// Takes the card's first option whose target matches, then "Put it here".
fn put_into(ws: &Entity<Workspace>, cx: &mut VisualTestContext, want: fn(&Target) -> bool) {
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| {
            let ix = w
                .voice
                .session
                .suggestion()
                .and_then(|s| s.options.iter().position(|o| want(&o.target)))
                .expect("the option is offered");
            w.voice_choose(Some(ix), cx);
            w.voice_put_here(window, cx);
        })
    });
    cx.run_until_parked();
}

fn is_note(t: &Target) -> bool {
    matches!(t, Target::Note(_))
}

fn is_new(t: &Target) -> bool {
    matches!(t, Target::NewNote)
}

/// The open note's file.
fn parking(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> std::path::PathBuf {
    ws.read_with(cx, |w, _| {
        let id = w.current.clone().expect("open");
        w.store.file_path(&w.store.key(&id)).expect("path")
    })
}

/// The voice log's events.
fn events(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<VoiceEvent> {
    let root = ws.read_with(cx, |w, _| w.voice_root().expect("a library"));
    store::log_state(&root).0
}

/// A12-01: a voice note filed into a note, then a second one made into a new note. The new note's
/// toast has no Undo, and an Undo pressed then leaves the first filing where it is.
#[gpui::test]
fn a_new_note_after_a_filing_does_not_undo_the_filing(cx: &mut TestAppContext) {
    let (ws, cx) = open_parking(cx);
    let path = parking(&ws, cx);
    ws.update(cx, |w, cx| w.voice_test_card(WORDS, cx));
    put_into(&ws, cx, is_note);
    let filed = std::fs::read_to_string(&path).expect("read");
    assert!(filed.contains("nobody checks the numbers"), "{filed}");
    // L1: the filing went through the checked store write: what it
    // replaced is a version first, and the open editor shows the filing.
    let id = ws.read_with(cx, |w, _| w.current.clone()).expect("open");
    let kept: Vec<String> = ws.read_with(cx, |w, _| {
        w.store
            .versions(&w.store.key(&id))
            .iter()
            .map(|v| {
                w.store
                    .version_text(&w.store.key(&id), &v.name)
                    .unwrap_or_default()
            })
            .collect()
    });
    assert!(
        kept.iter()
            .any(|t| t.contains("Cities copy the same parking quota.")
                && !t.contains("nobody checks")),
        "the pre-filing text is kept: {kept:?}"
    );
    let shown = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the editor")
            .read(cx)
            .core
            .doc
            .plain_text()
    });
    assert!(
        shown.contains("nobody checks"),
        "the editor shows the filing: {shown}"
    );

    ws.update(cx, |w, cx| {
        w.voice_test_card("Second thought about kerbs and curb cuts.", cx)
    });
    put_into(&ws, cx, is_new);
    ws.read_with(cx, |w, _| {
        assert!(w.voice.undo.is_none(), "a made note offers no Undo");
    });
    cx.update(|window, cx| ws.update(cx, |w, cx| w.voice_undo(window, cx)));
    cx.run_until_parked();
    assert_eq!(
        std::fs::read_to_string(&path).expect("read"),
        filed,
        "the earlier filing stays"
    );
}

/// A12-01: Undo logs Undone for the voice note it files back, not for the one on screen now.
#[gpui::test]
fn undo_logs_the_voice_note_it_belongs_to(cx: &mut TestAppContext) {
    let (ws, cx) = open_parking(cx);
    ws.update(cx, |w, cx| w.voice_test_card(WORDS, cx));
    put_into(&ws, cx, is_note);
    let first = events(&ws, cx)
        .into_iter()
        .find_map(|e| match e {
            VoiceEvent::Filed { voice, .. } => Some(voice),
            _ => None,
        })
        .expect("the filing is logged");
    // a second voice note is on screen when the first one's Undo is pressed
    ws.update(cx, |w, cx| {
        w.voice_test_card("Second thought about kerbs and curb cuts.", cx)
    });
    let second = ws.read_with(cx, |w, _| {
        w.voice
            .record
            .as_ref()
            .map(|r| r.as_str().to_owned())
            .expect("saved")
    });
    assert_ne!(first, second);
    cx.update(|window, cx| ws.update(cx, |w, cx| w.voice_undo(window, cx)));
    cx.run_until_parked();
    let undone: Vec<String> = events(&ws, cx)
        .into_iter()
        .filter_map(|e| match e {
            VoiceEvent::Undone { voice, .. } => Some(voice),
            _ => None,
        })
        .collect();
    assert_eq!(undone, vec![first], "Undone names the filed voice note");
}

/// L1 (review H3): a filing into a note open only in a peer window reaches
/// that window: replace_text made the filed text the shared baseline, so
/// the peer's next save would otherwise write its pre-filing text over
/// the filing with no refusal.
#[gpui::test]
async fn a_filing_reaches_a_peer_window_showing_the_note(cx: &mut TestAppContext) {
    let (a, cx) = open_parking(cx);
    let parking_id = a
        .read_with(cx, |w, _| w.current.clone())
        .expect("Parking is open");
    let path = parking(&a, cx);
    // The filing window moves to another note; Parking stays open only in
    // the second window.
    let dir = path.parent().expect("the library folder").to_path_buf();
    std::fs::write(dir.join("Other.md"), "# Other\n\nSeed.\n").expect("other note");
    let other_id = a
        .update(cx, |w, _cx| {
            w.store
                .list()
                .into_iter()
                .find(|e| e.title == "Other")
                .map(|e| e.id)
        })
        .expect("the other note is listed");
    cx.update(|window, cx| a.update(cx, |w, cx| w.open(&other_id, window, cx)));
    let b = cx
        .update(|_window, app| {
            app.open_window(gpui::WindowOptions::default(), |window, app| {
                gpui::AppContext::new(app, |cx| Workspace::new(window, cx))
            })
        })
        .await
        .expect("a second window");
    b.update(cx, |w, window, cx| w.open(&parking_id, window, cx))
        .expect("opened");
    cx.run_until_parked();
    a.update(cx, |w, cx| w.voice_test_card(WORDS, cx));
    put_into(&a, cx, is_note);
    let filed = std::fs::read_to_string(&path).expect("read");
    assert!(filed.contains("nobody checks the numbers"), "{filed}");
    // The peer window shows the filing, and its own save keeps it.
    let shown = b
        .read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the editor")
                .read(cx)
                .core
                .doc
                .plain_text()
        })
        .expect("peer editor");
    assert!(
        shown.contains("nobody checks"),
        "peer shows the filing: {shown}"
    );
    b.update(cx, |w, _window, cx| assert!(w.flush(cx)))
        .expect("flushed");
    let landed = std::fs::read_to_string(&path).expect("read");
    assert!(
        landed.contains("nobody checks"),
        "filing survives peer save: {landed}"
    );
    assert!(
        landed.contains("Cities copy the same parking quota."),
        "{landed}"
    );
    // The filing window still shows its own note, untouched.
    let shown_a = a.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the editor")
            .read(cx)
            .core
            .doc
            .plain_text()
    });
    assert!(
        shown_a.contains("Seed."),
        "filing window unchanged: {shown_a}"
    );
}
