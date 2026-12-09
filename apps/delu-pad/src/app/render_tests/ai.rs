//! Check me, the consent sheet, the hold and the remote bridge.
//!
//! Tests moved verbatim from `app::render_tests`; library data is temporary.

use super::{
    SIZES, WORDS, a_card, consent_open, consent_pending, draw, fake_bridge_http, long_note,
    open_with_note, open_with_text, ready_remote, ready_remote_as,
};
use crate::app::{View, Workspace};
use crate::delu_graph::ui::Mode;
use gpui::{Entity, TestAppContext, VisualTestContext, px};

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

/// Esc stops a running Check me while the caret is in the note, before the editor spends it.
#[gpui::test]
fn escape_stops_a_running_check_me_with_the_caret_in_the_note(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1360., 900.));
    let (tx, mut rx) = futures::channel::oneshot::channel::<()>();
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| {
            let key = w.reader.note_key().expect("a note").to_owned();
            w.reader.runs.insert(
                key,
                crate::delu_reader::state::Run {
                    cancel: Some(tx),
                    ..Default::default()
                },
            );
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
    ws.read_with(cx, |w, _| {
        assert!(w.reader.run().is_none_or(|r| r.cancel.is_none()))
    });
}

/// ⌘↵ is Check me with a note open, and nothing on the Graph's pages (the Tensions list once seemed to confirm).
#[gpui::test]
fn cmd_enter_is_check_me_only_on_a_note(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1360., 900.));
    ws.update(cx, |w, cx| w.gx_open(Mode::Graph, cx));
    draw(cx, &ws, (1360., 900.));
    cx.simulate_keystrokes("cmd-enter");
    ws.read_with(cx, |w, _| {
        assert!(w.shell.check_at.get().is_none(), "no Check me on the Graph")
    });
    ws.update_in(cx, |w, window, cx| {
        w.view = View::Doc;
        window.focus(&w.focus.clone(), cx);
        cx.notify();
    });
    draw(cx, &ws, (1360., 900.));
    cx.simulate_keystrokes("cmd-enter");
    ws.read_with(cx, |w, _| {
        assert!(w.shell.check_at.get().is_some(), "Check me on a note")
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

fn consent_auto(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> bool {
    let id = ws.entity_id();
    cx.update(|_, app| crate::delu_consent::auto_allowed(app, id))
}

#[gpui::test]
fn the_consent_sheet_draws_on_a_phone_a_tablet_and_a_desktop(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1360., 900.));
    ready_remote(&ws, cx);
    draw(cx, &ws, (1360., 900.));
    assert!(
        ws.read_with(cx, |w, _| w.reader.consent_held),
        "a saved remote key holds the reader until it is confirmed"
    );
    ws.update(cx, |_, cx| crate::delu_consent::review(cx));
    for s in SIZES {
        draw(cx, &ws, s);
        assert!(
            cx.debug_bounds("consent-sheet").is_some(),
            "{s:?}: the sheet is drawn"
        );
    }
}

/// The consent sheet closes like every other transient surface: it stays drawn for its exit (the
/// card and its scrim fading together, the card sliding back down on a phone) and nothing of it is
/// left once `--dur-exit` is up (design/motion.md, "Phone bottom sheet").
#[gpui::test]
fn the_consent_sheet_fades_out_with_its_scrim(cx: &mut TestAppContext) {
    use std::time::Duration;
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (390., 844.));
    ready_remote(&ws, cx);
    draw(cx, &ws, (390., 844.));
    ws.update(cx, |_, cx| crate::delu_consent::review(cx));
    crate::design::motion::freeze(Some(Duration::from_millis(500)));
    draw(cx, &ws, (390., 844.));
    assert!(consent_open(&ws, cx));
    let open = cx.debug_bounds("consent-sheet").expect("the sheet at rest");
    // dismissed: the first frame of the exit still draws it, from the place it had
    crate::design::motion::freeze(Some(Duration::ZERO));
    ws.update(cx, |w, cx| w.consent_dismiss(cx));
    draw(cx, &ws, (390., 844.));
    assert!(!consent_open(&ws, cx), "the state says closed");
    assert_eq!(
        cx.debug_bounds("consent-sheet"),
        Some(open),
        "still drawn on the first frame of the exit"
    );
    assert!(
        cx.debug_bounds("page-text").is_some(),
        "the note is underneath"
    );
    // 60 ms in: still drawn, sliding back down
    crate::design::motion::freeze(Some(Duration::from_millis(60)));
    draw(cx, &ws, (390., 844.));
    let mid = cx
        .debug_bounds("consent-sheet")
        .expect("still drawn mid-exit");
    assert!(
        mid.origin.y > open.origin.y,
        "the phone sheet slides back down: {open:?} -> {mid:?}"
    );
    // and gone once the exit is over, with nothing kept
    crate::design::motion::freeze(Some(Duration::from_millis(120)));
    draw(cx, &ws, (390., 844.));
    assert_eq!(
        cx.debug_bounds("consent-sheet"),
        None,
        "gone on the frame the exit ends"
    );
    crate::design::motion::freeze(None);
}

#[gpui::test]
fn the_held_banner_draws_until_it_is_closed_for_the_session(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1360., 900.));
    ready_remote(&ws, cx);
    draw(cx, &ws, (1360., 900.));
    assert!(cx.debug_bounds("consent-banner").is_some());
    let id = ws.entity_id();
    cx.update(|_, app| crate::delu_consent::hide_banner(app, id));
    assert!(cx.update(|_, app| crate::delu_consent::banner_hidden(app, id)));
    draw(cx, &ws, (1360., 900.));
    assert!(cx.debug_bounds("consent-banner").is_none());
    // a new launch (a fresh UI) brings it back while the hold remains
    cx.update(|_, app| app.set_global(crate::delu_consent::ConsentUi::default()));
    draw(cx, &ws, (1360., 900.));
    assert!(cx.debug_bounds("consent-banner").is_some());
}

/// The counting LLM alone, for the tests that do not call Jev.
#[cfg(not(target_family = "wasm"))]
fn fake_bridge(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> std::sync::Arc<delu_ai::MockLlm> {
    fake_bridge_http(ws, cx).0
}

/// No provider request is made while the hold is on: the bridge's MockLlm (the fake transport) is
/// not called by Check me, and confirming the sheet runs it once.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn the_hold_sends_nothing_and_confirming_releases_the_request(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1360., 900.));
    ready_remote(&ws, cx);
    draw(cx, &ws, (1360., 900.));
    let mock = fake_bridge(&ws, cx);
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    assert_eq!(mock.calls(), 0, "the hold sent nothing");
    assert!(consent_open(&ws, cx));
    assert_eq!(
        consent_pending(&ws, cx),
        Some(crate::delu_consent::Action::CheckMe)
    );

    ws.update(cx, |w, cx| w.consent_confirm(cx));
    cx.run_until_parked();
    assert!(!consent_open(&ws, cx));
    assert!(mock.calls() > 0, "Turn on Delu releases the held Check me");
}

/// `Not now` is no consent: the held Check me is dropped, nothing is sent, and automatic work never
/// reopens the sheet on its own.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn not_now_sends_nothing_and_the_hold_stays(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1360., 900.));
    ready_remote(&ws, cx);
    draw(cx, &ws, (1360., 900.));
    let mock = fake_bridge(&ws, cx);
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    assert!(consent_open(&ws, cx));
    ws.update(cx, |w, cx| w.consent_dismiss(cx));
    cx.run_until_parked();
    assert_eq!(mock.calls(), 0, "Not now sends nothing");
    assert!(!consent_open(&ws, cx));
    assert!(!consent_auto(&ws, cx));
    assert!(
        ws.read_with(cx, |w, _| w.reader.consent_held),
        "the hold remains"
    );
    // An automatic send may not reopen it either.
    let reopened = ws.update(cx, |_, cx| {
        crate::delu_consent::request_auto(crate::delu_consent::Action::AutoRead, cx)
    });
    assert!(!reopened && !consent_open(&ws, cx));
    // A send the person asks for again does reopen it; Argue back is one of those.
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    assert!(consent_open(&ws, cx));
    ws.update(cx, |w, cx| w.consent_dismiss(cx));
    ws.update(cx, |w, cx| {
        w.reader_reply("an-annotation", "my own words", cx)
    });
    assert!(consent_open(&ws, cx));
    assert_eq!(
        consent_pending(&ws, cx),
        Some(crate::delu_consent::Action::Reply {
            id: "an-annotation".to_owned(),
            body: "my own words".to_owned(),
        })
    );
    assert_eq!(mock.calls(), 0);
}

/// The Jev router sends through the gated HTTP client: nothing while held, nothing after Not now,
/// one request after Turn on Delu, with the transcript in its body.
#[gpui::test]
fn a_jev_route_waits_for_consent(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1360., 900.));
    ready_remote_as(&ws, cx, crate::delu_settings::Provider::OpenCodeGo);
    draw(cx, &ws, (1360., 900.));
    let (mock, http) = fake_bridge_http(&ws, cx);
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.voice.ai_routing = true, cx);
        w.voice_test_card(WORDS, cx);
        w.voice_route_ai(cx);
    });
    assert_eq!(http.seen().len(), 0, "Jev sent while held");
    assert_eq!(mock.calls(), 0);
    ws.update(cx, |w, cx| w.consent_dismiss(cx));
    ws.update(cx, |w, cx| w.voice_route_ai(cx));
    assert_eq!(http.seen().len(), 0, "Jev sent after Not now");
    ws.update(cx, |_, cx| crate::delu_consent::review(cx));
    ws.update(cx, |w, cx| w.voice_route_ai(cx));
    assert_eq!(http.seen().len(), 0, "Jev sent before Turn on Delu");
    ws.update(cx, |w, cx| w.consent_confirm(cx));
    cx.run_until_parked();
    let seen = http.seen();
    assert_eq!(seen.len(), 1, "Turn on Delu sends the held route once");
    let body = String::from_utf8_lossy(&seen[0].body);
    assert!(body.contains(&WORDS[..20]), "the transcript is in the body");
    assert!(
        body.contains("Voice note:"),
        "the choice question is in the body"
    );
}

#[gpui::test]
fn relation_and_voice_paths_wait_for_the_sheet(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1360., 900.));
    ready_remote(&ws, cx);
    draw(cx, &ws, (1360., 900.));
    let mock = fake_bridge(&ws, cx);
    let reset = |cx: &mut VisualTestContext| {
        cx.update(|_, app| app.set_global(crate::delu_consent::ConsentUi::default()));
    };

    ws.update(cx, |w, cx| {
        let asked_by = cx.entity_id();
        w.graph
            .update(cx, |g, cx| g.start_library_pass(asked_by, cx))
    });
    assert!(consent_open(&ws, cx), "the relation pass opened the sheet");
    assert_eq!(
        consent_pending(&ws, cx),
        Some(crate::delu_consent::Action::Relations(ws.entity_id()))
    );
    assert_eq!(mock.calls(), 0);
    reset(cx);

    ws.update(cx, |w, cx| {
        w.set_pref(
            |p| {
                p.voice.ai_routing = true;
                p.voice.suggest_title = true;
            },
            cx,
        );
        w.voice_test_card(WORDS, cx);
        w.voice_route_ai(cx);
    });
    assert!(consent_open(&ws, cx), "voice routing opened the sheet");
    assert_eq!(
        consent_pending(&ws, cx),
        Some(crate::delu_consent::Action::VoiceRoute)
    );
    assert_eq!(mock.calls(), 0);
    reset(cx);

    // The title call, when the card offers a new note.
    let offered = ws.update(cx, |w, cx| {
        let ix = w.voice.session.suggestion().and_then(|s| {
            s.options
                .iter()
                .position(|o| o.target == delu_voice::Target::NewNote)
        });
        if let Some(ix) = ix {
            w.voice.card.selected = Some(ix);
        }
        w.voice.card.title_state = crate::voice::TitleState::Idle;
        w.voice_maybe_title(cx);
        ix.is_some()
    });
    assert!(offered, "the card offers a new note");
    assert_eq!(
        consent_pending(&ws, cx),
        Some(crate::delu_consent::Action::VoiceTitle)
    );
    assert_eq!(mock.calls(), 0);
    ws.update(cx, |w, cx| w.consent_confirm(cx));
    cx.run_until_parked();
    assert_eq!(mock.calls(), 1, "Turn on Delu runs the held title once");
}

#[gpui::test]
async fn each_window_has_its_own_sheet_and_pending_request(cx: &mut TestAppContext) {
    let (a, cx) = open_with_note(cx);
    draw(cx, &a, (1360., 900.));
    ready_remote(&a, cx);
    draw(cx, &a, (1360., 900.));
    let mock_a = fake_bridge(&a, cx);
    let note = a.read_with(cx, |w, _| w.current.clone().expect("open"));
    let b_handle = cx
        .update(|_window, app| {
            app.open_window(gpui::WindowOptions::default(), |window, app| {
                gpui::AppContext::new(app, |cx| Workspace::new(window, cx))
            })
        })
        .await
        .expect("a second window");
    b_handle
        .update(cx, |w, window, cx| w.open(&note, window, cx))
        .expect("opened");
    let b = b_handle.root(cx).expect("the second window's root");
    cx.run_until_parked();
    b.update(cx, |w, cx| w.reader_apply_prefs(cx));
    let mock_b = fake_bridge(&b, cx);

    a.update(cx, |w, cx| w.reader_check_me(cx));
    assert!(consent_open(&a, cx));
    assert!(
        !consent_open(&b, cx),
        "the second window drew no sheet for the first's send"
    );
    assert_eq!(
        consent_pending(&a, cx),
        Some(crate::delu_consent::Action::CheckMe)
    );
    assert_eq!(mock_a.calls(), 0);

    b.update(cx, |w, cx| w.reader_check_me(cx));
    assert!(consent_open(&b, cx));
    assert_eq!(
        consent_pending(&b, cx),
        Some(crate::delu_consent::Action::CheckMe)
    );
    assert_eq!(mock_b.calls(), 0);

    a.update(cx, |w, cx| w.consent_dismiss(cx));
    assert!(!consent_open(&a, cx));
    assert!(
        consent_open(&b, cx),
        "dismissing one window leaves the other"
    );

    // The Graph's Check opens only the window that pressed it, and does not re-arm the other.
    b.update(cx, |w, cx| w.consent_dismiss(cx));
    let auto_b = consent_auto(&b, cx);
    a.update(cx, |w, cx| {
        let asked_by = cx.entity_id();
        w.graph
            .update(cx, |g, cx| g.start_library_pass(asked_by, cx));
    });
    assert!(consent_open(&a, cx), "the asking window opens its sheet");
    assert_eq!(
        consent_pending(&a, cx),
        Some(crate::delu_consent::Action::Relations(a.entity_id()))
    );
    assert!(!consent_open(&b, cx), "the other window stays closed");
    assert_eq!(consent_pending(&b, cx), None);
    assert_eq!(consent_auto(&b, cx), auto_b, "its Not now is untouched");
    assert!(!consent_auto(&a, cx), "a Graph check keeps A's Not now");
}

#[gpui::test]
fn the_sheet_confirms_the_provider_it_described(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1360., 900.));
    ready_remote(&ws, cx);
    draw(cx, &ws, (1360., 900.));
    ws.update(cx, |_, cx| crate::delu_consent::review(cx));
    assert!(consent_open(&ws, cx));
    ws.update(cx, |w, cx| {
        w.set_pref(
            |p| p.reader.provider = crate::delu_settings::Provider::Google,
            cx,
        )
    });
    ws.update(cx, |w, cx| w.consent_confirm(cx));
    let (anthropic, google) = ws.read_with(cx, |_, _| {
        let p = crate::settings::prefs().reader;
        (
            p.is_confirmed(crate::delu_settings::Provider::Anthropic),
            p.is_confirmed(crate::delu_settings::Provider::Google),
        )
    });
    assert!(anthropic, "the sheet's provider is confirmed");
    assert!(!google, "the provider changed behind the sheet is not");
}

/// Every automatic path after one `Not now`: each is called in turn and both the LLM double and
/// the fake HTTP transport stay untouched. The table is the list of automatic triggers in
/// `delu_consent.rs`; an explicit Check me or Argue back is covered by the tests above.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn every_automatic_path_after_not_now_sends_nothing(cx: &mut TestAppContext) {
    #[derive(Clone, Copy, Debug)]
    enum Automatic {
        Read,
        Relations,
        VoiceRoute,
        VoiceTitle,
        FiledRead,
    }

    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1360., 900.));
    ready_remote(&ws, cx);
    draw(cx, &ws, (1360., 900.));
    let (mock, http) = fake_bridge_http(&ws, cx);
    let (id, filed) = ws.update(cx, |w, cx| {
        w.set_pref(
            |p| {
                p.voice.ai_routing = true;
                p.voice.suggest_title = true;
                p.voice.read_after_filing = true;
            },
            cx,
        );
        w.voice_test_card(WORDS, cx);
        if let Some(ix) = w.voice.session.suggestion().and_then(|s| {
            s.options
                .iter()
                .position(|o| o.target == delu_voice::Target::NewNote)
        }) {
            w.voice.card.selected = Some(ix);
        }
        w.voice.card.title_state = crate::voice::TitleState::Idle;
        let (_, text) = w.reader_note(cx).expect("the open note");
        (
            w.current.clone().expect("open"),
            delu_voice::Filed {
                text: text.clone(),
                range: 0..text.len(),
                hash: delu_voice::hash_bytes(&text),
                quote: String::new(),
                first_block: None,
            },
        )
    });

    // One explicit request, declined: this is the state every automatic path must respect.
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    assert!(consent_open(&ws, cx));
    ws.update(cx, |w, cx| w.consent_dismiss(cx));
    assert!(!consent_auto(&ws, cx), "Not now is recorded");
    assert_eq!(http.seen().len(), 0, "the declined request sent HTTP");
    assert_eq!(mock.calls(), 0, "the declined request called the model");

    let cases = [
        Automatic::Read,
        Automatic::Relations,
        Automatic::VoiceRoute,
        Automatic::VoiceTitle,
        Automatic::FiledRead,
    ];
    for case in cases {
        ws.update(cx, |w, cx| match case {
            Automatic::Read => w.reader_evaluate(cx),
            Automatic::Relations => {
                let asked_by = cx.entity_id();
                w.graph
                    .update(cx, |g, cx| g.start_library_pass(asked_by, cx));
            }
            Automatic::VoiceRoute => w.voice_route_ai(cx),
            Automatic::VoiceTitle => w.voice_maybe_title(cx),
            Automatic::FiledRead => w.voice_read_filed(&id, &filed, cx),
        });
        assert_eq!(
            http.seen().len(),
            0,
            "{case:?} reached the HTTP transport after Not now"
        );
        assert_eq!(mock.calls(), 0, "{case:?} reached MockLlm after Not now");
    }
}

#[gpui::test]
fn a_filed_voice_read_waits_and_does_not_rearm_after_not_now(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1360., 900.));
    ready_remote(&ws, cx);
    draw(cx, &ws, (1360., 900.));
    let mock = fake_bridge(&ws, cx);
    let (id, path, text) = ws.update(cx, |w, cx| {
        w.set_pref(|p| p.voice.read_after_filing = true, cx);
        let (path, text) = w.reader_note(cx).expect("the open note");
        (w.current.clone().expect("open"), path, text)
    });
    let _ = path;
    let filed = delu_voice::Filed {
        text: text.clone(),
        range: 0..text.len(),
        hash: delu_voice::hash_bytes(&text),
        quote: String::new(),
        first_block: None,
    };
    ws.update(cx, |w, cx| w.voice_read_filed(&id, &filed, cx));
    assert_eq!(mock.calls(), 0, "the filed read sent while held");
    assert!(consent_open(&ws, cx));
    assert_eq!(
        consent_pending(&ws, cx),
        Some(crate::delu_consent::Action::VoiceRead {
            id: id.clone(),
            filed: filed.clone(),
        })
    );

    ws.update(cx, |w, cx| w.consent_dismiss(cx));
    ws.update(cx, |w, cx| w.voice_read_filed(&id, &filed, cx));
    assert!(!consent_open(&ws, cx), "Not now re-armed an automatic send");
    assert_eq!(mock.calls(), 0);
}

/// Sheets are bounded by live windows: closing a window drops its state on the next draw, and
/// opening and closing windows does not accumulate entries.
#[gpui::test]
async fn sheets_are_pruned_when_a_window_closes(cx: &mut TestAppContext) {
    let (a, cx) = open_with_note(cx);
    draw(cx, &a, (1360., 900.));
    ready_remote(&a, cx);
    draw(cx, &a, (1360., 900.));
    a.update(cx, |_, cx| crate::delu_consent::review(cx));
    assert_eq!(cx.update(|_, app| crate::delu_consent::sheet_count(app)), 1);

    let mut handles = Vec::new();
    for _ in 0..2 {
        let h = cx
            .update(|_window, app| {
                app.open_window(gpui::WindowOptions::default(), |window, app| {
                    gpui::AppContext::new(app, |cx| Workspace::new(window, cx))
                })
            })
            .await
            .expect("a window");
        h.update(cx, |_, _, cx| crate::delu_consent::review(cx))
            .expect("review");
        handles.push(h);
    }
    assert_eq!(cx.update(|_, app| crate::delu_consent::sheet_count(app)), 3);
    handles
        .pop()
        .expect("one")
        .update(cx, |_, window, _| window.remove_window())
        .expect("closed");
    draw(cx, &a, (1360., 900.));
    assert_eq!(cx.update(|_, app| crate::delu_consent::sheet_count(app)), 2);
    for h in handles.drain(..) {
        h.update(cx, |_, window, _| window.remove_window())
            .expect("closed");
    }
    draw(cx, &a, (1360., 900.));
    assert_eq!(cx.update(|_, app| crate::delu_consent::sheet_count(app)), 1);

    // Repeating it does not grow the Vec: one entry per live window at most.
    for _ in 0..20 {
        let h = cx
            .update(|_window, app| {
                app.open_window(gpui::WindowOptions::default(), |window, app| {
                    gpui::AppContext::new(app, |cx| Workspace::new(window, cx))
                })
            })
            .await
            .expect("a window");
        h.update(cx, |_, _, cx| crate::delu_consent::review(cx))
            .expect("review");
        h.update(cx, |_, window, _| window.remove_window())
            .expect("closed");
        draw(cx, &a, (1360., 900.));
        assert_eq!(cx.update(|_, app| crate::delu_consent::sheet_count(app)), 1);
    }
}

/// An automatic read opens the sheet once; after Not now it never reopens by itself.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn an_automatic_read_opens_the_sheet_but_not_after_not_now(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1360., 900.));
    ready_remote(&ws, cx);
    draw(cx, &ws, (1360., 900.));
    let mock = fake_bridge(&ws, cx);
    let opened = ws.update(cx, |_, cx| {
        crate::delu_consent::request_auto(crate::delu_consent::Action::AutoRead, cx)
    });
    assert!(opened && consent_open(&ws, cx));
    assert_eq!(
        consent_pending(&ws, cx),
        Some(crate::delu_consent::Action::AutoRead)
    );
    assert_eq!(mock.calls(), 0);
    ws.update(cx, |w, cx| w.consent_dismiss(cx));
    let again = ws.update(cx, |_, cx| {
        crate::delu_consent::request_auto(crate::delu_consent::Action::AutoRead, cx)
    });
    assert!(!again && !consent_open(&ws, cx));
    assert_eq!(mock.calls(), 0);
}

/// The hold covers the sends that are not Check me: a run handed to `reader_start`, and Argue
/// back. Neither reaches the client, and the reply waits for the sheet.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn the_hold_stops_a_run_and_argue_back(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1360., 900.));
    ready_remote(&ws, cx);
    draw(cx, &ws, (1360., 900.));
    let mock = fake_bridge(&ws, cx);
    assert!(
        ws.read_with(cx, |w, _| w.reader.consent_held),
        "the hold is on"
    );

    let run = ws.update(cx, |w, _cx| {
        let path = w.reader.path.clone().expect("a note is open");
        w.reader
            .bridge
            .as_mut()
            .expect("bridge")
            .check_me(&path)
            .expect("a run")
    });
    let before = mock.calls();
    ws.update(cx, |w, cx| w.reader_start(run, cx));
    cx.run_until_parked();
    assert_eq!(mock.calls(), before, "a run sent while held");

    ws.update(cx, |w, cx| {
        w.reader_reply("an-annotation", "my own words", cx)
    });
    cx.run_until_parked();
    assert_eq!(mock.calls(), before, "Argue back sent while held");
    assert!(consent_open(&ws, cx));
    assert_eq!(
        consent_pending(&ws, cx),
        Some(crate::delu_consent::Action::Reply {
            id: "an-annotation".to_owned(),
            body: "my own words".to_owned(),
        })
    );
}

/// The read-only guide closes from its Close button, its ✕, a press on the scrim and Esc. Every
/// one of them runs inside this window's own update, so none may enter it again: QA 50 P1-1 froze
/// at 1440 with a `RefCell` borrow loop after Close.
#[gpui::test]
fn the_network_guide_closes_from_every_way_out(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    for (w, h) in [(1440., 900.), (390., 844.)] {
        for way in 0..4 {
            ws.update_in(cx, |w, window, cx| w.open_network_guide(window, cx));
            draw(cx, &ws, (w, h));
            assert!(
                cx.debug_bounds("network-guide-mask").is_some(),
                "{w}: the guide is drawn"
            );
            match way {
                0 => {
                    let b = cx
                        .debug_bounds("network-guide-close")
                        .unwrap_or_else(|| panic!("{w}: the Close button"));
                    cx.simulate_click(b.center(), gpui::Modifiers::none());
                }
                1 => {
                    let b = cx
                        .debug_bounds("dialog-close")
                        .unwrap_or_else(|| panic!("{w}: the ✕"));
                    cx.simulate_click(b.center(), gpui::Modifiers::none());
                }
                2 => {
                    // the scrim: its corner, clear of the centred card
                    let m = cx
                        .debug_bounds("network-guide-mask")
                        .unwrap_or_else(|| panic!("{w}: the scrim"));
                    cx.simulate_click(
                        gpui::point(m.origin.x + px(6.), m.origin.y + px(6.)),
                        gpui::Modifiers::none(),
                    );
                }
                _ => cx.simulate_keystrokes("escape"),
            }
            draw(cx, &ws, (w, h));
            assert!(
                ws.read_with(cx, |w, _| w.guide.is_none()),
                "{w}, way {way}: the guide closed"
            );
            assert!(
                cx.debug_bounds("network-guide-mask").is_none(),
                "{w}, way {way}: it is gone"
            );
        }
    }
}

/// A held bar keeps "held until you choose" where a plain status line would fold into its counter.
/// QA 50 P2-1: at 1440 the Connections pill took the room, so the hold vanished from the top bar.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn the_held_chip_stays_in_the_top_bar_where_a_status_would_fold(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, &long_note());
    // 1000 with the library beside it is the narrowest desktop bar; the status line folds here.
    ws.update(cx, |w, cx| {
        w.sidebar_open = true;
        w.sidebar_auto_hidden = false;
        cx.notify();
    });
    draw(cx, &ws, (1000., 900.));
    assert!(
        cx.debug_bounds("reader-held").is_none(),
        "a plain status line folds at this width"
    );
    ready_remote(&ws, cx);
    for (w, h) in [(1000., 900.), (1440., 900.), (820., 1100.)] {
        draw(cx, &ws, (w, h));
        let b = cx
            .debug_bounds("reader-held")
            .unwrap_or_else(|| panic!("{w}: the held chip is drawn"));
        assert!(
            b.right() <= px(w) && b.origin.x >= px(0.),
            "{w}: the held chip is inside the bar: {b:?}"
        );
        assert!(
            f32::from(b.size.width) >= 28.,
            "{w}: it keeps its words, not a cut glyph: {b:?}"
        );
    }
}

#[cfg(not(target_family = "wasm"))]
fn reply_focused(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> bool {
    use gpui::Focusable as _;
    cx.update(|window, cx| {
        ws.read_with(cx, |w, cx| {
            w.reader
                .reply_field
                .read(cx)
                .focus_handle(cx)
                .is_focused(window)
        })
    })
}

/// QA 50 P2-2: a pointer on Argue back opened nothing: the card's own click toggled it shut and
/// took the caret back to the note. It opens the reply field, that field keeps the card open, and
/// a held reply opens the sheet; Turn on Delu sends it once.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn argue_back_opens_with_a_pointer_and_a_held_reply_opens_the_sheet(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, &long_note());
    draw(cx, &ws, (1440., 900.));
    let id = a_card(&ws, cx);
    for (w, h) in [(1440., 900.), (820., 1100.)] {
        // the layout takes a frame after a width change; open the card once it has, so its margin
        // is the one that width draws (a column at 1440, the gutter at 820)
        draw(cx, &ws, (w, h));
        draw(cx, &ws, (w, h));
        // each width starts held: the width before chose Turn on Delu
        ready_remote(&ws, cx);
        let mock = fake_bridge(&ws, cx);
        ws.update_in(cx, |w, window, cx| {
            w.reader_select(None, window, cx);
            w.reader_select(Some(id.clone()), window, cx);
        });
        draw(cx, &ws, (w, h));
        draw(cx, &ws, (w, h));
        // Argue back is a button on the desktop column and the reply pill on the tablet's card
        let opener = cx
            .debug_bounds("note-argue")
            .or_else(|| cx.debug_bounds("reply-pill"))
            .unwrap_or_else(|| panic!("{w}: Argue back is drawn"));
        cx.simulate_click(opener.center(), gpui::Modifiers::none());
        draw(cx, &ws, (w, h));
        assert_eq!(
            ws.read_with(cx, |w, _| w.reader.selected.clone()),
            Some(id.clone()),
            "{w}: the card stays open"
        );
        assert_eq!(
            ws.read_with(cx, |w, _| w.reader.replying.clone()),
            Some(id.clone()),
            "{w}: the reply field opens"
        );
        assert!(reply_focused(&ws, cx), "{w}: the field has the caret");

        ws.update(cx, |w, cx| {
            w.reader
                .reply_field
                .update(cx, |f, cx| f.set_text("My words", cx))
        });
        let before = mock.calls();
        if w < 1000. {
            // the tablet card's send arrow, which was inert (QA 50 P2-2)
            let send = cx
                .debug_bounds("reply-send")
                .unwrap_or_else(|| panic!("{w}: the send arrow is drawn"));
            cx.simulate_click(send.center(), gpui::Modifiers::none());
        } else {
            cx.simulate_keystrokes("enter");
        }
        draw(cx, &ws, (w, h));
        assert!(consent_open(&ws, cx), "{w}: the held reply opens the sheet");
        assert_eq!(
            consent_pending(&ws, cx),
            Some(crate::delu_consent::Action::Reply {
                id: id.clone(),
                body: "My words".to_owned(),
            })
        );
        assert_eq!(mock.calls(), before, "{w}: nothing sent while held");
        ws.update(cx, |w, cx| w.consent_confirm(cx));
        cx.run_until_parked();
        assert_eq!(mock.calls(), before + 1, "{w}: Turn on Delu sends it once");
        // a fresh sheet for the next width; the card is opened again after its resize
        cx.update(|_, app| app.set_global(crate::delu_consent::ConsentUi::default()));
    }
}

/// QA 50 P3-6: at 820 and 390 a tap on a margin glyph did nothing, and only a tap on the
/// annotation's text line opened its card. The glyph has to be a hit area of its own.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn a_margin_glyph_opens_its_card_at_tablet_and_phone_widths(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(
        cx,
        "# Parking\n\nEveryone hates sitting in traffic, and nobody has ever defended a parking lot in a town square. The evidence is all around us.\n",
    );
    draw(cx, &ws, (820., 1100.));
    let id = a_card(&ws, cx);
    for (w, h) in [(820., 1100.), (390., 844.)] {
        // a resize settles the editor's column a frame after the window's; the test takes its
        // bounds from the frame the app then keeps drawing (as a person's second look does)
        draw(cx, &ws, (w, h));
        draw(cx, &ws, (w, h));
        let b = cx
            .debug_bounds("glyph-hit")
            .unwrap_or_else(|| panic!("{w}: the glyph is drawn"));
        cx.simulate_click(b.center(), gpui::Modifiers::none());
        draw(cx, &ws, (w, h));
        assert_eq!(
            ws.read_with(cx, |w, _| w.reader.selected.clone()),
            Some(id.clone()),
            "{w}: the glyph opens its card, at {b:?}"
        );
        ws.update_in(cx, |w, window, cx| w.reader_select(None, window, cx));
    }
}

// ---- The writing surface's small effects (docs/plans/gpu-ui-ideas.html W2, W3, W5, A3)
