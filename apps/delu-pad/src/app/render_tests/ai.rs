//! Check me, the consent sheet, the hold and the remote bridge.
//!
//! Tests moved verbatim from `app::render_tests`; library data is temporary.

#[cfg(unix)]
use super::PermGuard;
#[cfg_attr(
    not(feature = "voice"),
    allow(unused_imports, reason = "WORDS serves only the voice filing tests")
)]
use super::{
    SIZES, WORDS, a_card, block_with_text, body_text, consent_open, consent_pending, draw,
    fake_bridge_http, fake_bridge_http_with, finger, full_return_press, held_key_press, long_note,
    mock_bridge, note_markdown, note_snapshot, open_files, open_with_note, open_with_text,
    ready_remote, ready_remote_as, select_text, select_words, text_block, text_blocks,
    without_id_block,
};
use crate::app::{View, Workspace};
use crate::delu_graph::ui::Mode;
use crate::delu_reader::state::CommentsTrouble;
use crate::settings::Page;
use gpui::{AppContext as _, Entity, TestAppContext, VisualTestContext, px};

/// The Delu state word is readable wherever the comment count is (owner,
/// 2026-12-16): from 700 px up, reading, waiting, failed and stopped all draw
/// the word in the count's slot, and no width takes it away again.
#[gpui::test]
fn state_word_readable_at_every_width(cx: &mut TestAppContext) {
    let text = "# A rather long note title for the top bar\n\nEveryone always agrees with this claim and nobody has ever shown otherwise at all.\n";
    let (ws, cx) = open_with_text(cx, text);
    {
        for state in ["reading", "waiting", "failed", "stopped"] {
            ws.update(cx, |w, cx| {
                w.sidebar_open = false;
                w.reader_sync_client(cx);
                // an AI is connected: with none, the bar has no words
                w.reader.refusal = None;
                w.reader.held = crate::delu_reader::state::Hold::None;
                let key = w.reader.note_key().expect("a note").to_owned();
                let now = crate::delu_reader::clock::now_ms();
                w.reader.runs.remove(&key);
                w.reader.stopped = None;
                w.reader.nothing_until = 0;
                w.reader.wake_at = None;
                w.reader.failures.remove(&key);
                w.reader.errors.remove(&key);
                match state {
                    "reading" => {
                        w.reader.runs.insert(
                            key,
                            crate::delu_reader::state::Run {
                                progress: Some(crate::delu_reader::state::Progress::new(now)),
                                ..Default::default()
                            },
                        );
                    }
                    "waiting" => {
                        w.reader.wake_at = Some(now + 60_000);
                    }
                    "failed" => {
                        w.reader
                            .set_trouble_at(&key, "Something went wrong.".into());
                    }
                    _ => {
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
                }
                let _ = cx;
            });
            for width in (700..=1600).step_by(20) {
                let width = width as f32;
                draw(cx, &ws, (width, 900.));
                let (word, bridge, has_path) = ws.read_with(cx, |w, cx| {
                    (
                        w.reader.bar_status(cx, ws.entity_id()).word.clone(),
                        w.reader.bridge.is_some(),
                        w.reader.path.is_some(),
                    )
                });
                let bounds = cx.update(|window, _| window.debug_bounds("reader-state-word"));
                assert!(
                    bounds.is_some_and(|b| b.size.width > px(20.)),
                    "width {width} state {state}: the word shares the count's slot"
                );
                assert!(
                    !word.is_empty() && bridge && has_path,
                    "width {width} state {state}: word {word:?} bridge {bridge} path {has_path}"
                );
            }
        }
    }
}

/// A note with a link keeps its Links button at narrow widths: the word
/// folds at 800, the glyph (with its tooltip) never does; at 1280 the
/// word is back.
#[gpui::test]
fn links_button_survives_narrow_widths(cx: &mut TestAppContext) {
    let (ws, cx) = open_files(
        cx,
        &[
            (
                "Parking".to_owned(),
                "# Parking\n\nEveryone always agrees and nobody shows otherwise. See [[Links target]].\n".to_owned(),
            ),
            (
                "Links target".to_owned(),
                "# Links target\n\nSome text here for the target note.\n".to_owned(),
            ),
        ],
    );
    ws.update(cx, |w, cx| {
        w.sidebar_open = false;
        w.reader_sync_client(cx);
    });
    for width in [800., 900.] {
        draw(cx, &ws, (width, 900.));
        let conn = cx.update(|window, _| window.debug_bounds("tb-conn"));
        assert!(
            conn.is_some_and(|b| b.size.width > px(20.)),
            "width {width}: Links glyph bounds {conn:?}"
        );
    }
    draw(cx, &ws, (1280., 900.));
    let conn_wide = cx.update(|window, _| window.debug_bounds("tb-conn"));
    assert!(
        conn_wide.is_some_and(|b| b.size.width >= px(33.)),
        "the button is present at 1280 (word when the folder leaves room): {conn_wide:?}"
    );
}

/// A refused press says its reason once: on the note's line when the
/// comments column stands beside the text (wide), as a toast when it does
/// not (narrow). Never both.
#[gpui::test]
fn refused_press_says_reason_once_wide(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, "# Title only\n");
    draw(cx, &ws, (1280., 900.));
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    draw(cx, &ws, (1280., 900.));
    let line = ws.read_with(cx, |w, _| {
        let key = w.reader.note_key().expect("a note").to_owned();
        w.reader.errors.get(&key).cloned()
    });
    let titles = cx.update(|_, cx| crate::design::toast::titles(cx));
    assert!(
        line.as_deref()
            .is_some_and(|l| l.contains("nothing to read yet")),
        "wide: the reason is on the note's line: {line:?}"
    );
    assert!(
        !titles.iter().any(|t| t.contains("nothing to read yet")),
        "wide: and not also in a toast: {titles:?}"
    );
}

#[gpui::test]
fn refused_press_says_reason_once_narrow(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, "# Title only\n");
    draw(cx, &ws, (700., 900.));
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    draw(cx, &ws, (700., 900.));
    let line = ws.read_with(cx, |w, _| {
        let key = w.reader.note_key().expect("a note").to_owned();
        w.reader.errors.get(&key).cloned()
    });
    let titles = cx.update(|_, cx| crate::design::toast::titles(cx));
    assert!(
        titles.iter().any(|t| t.contains("nothing to read yet")),
        "narrow: the reason is in a toast: {titles:?}"
    );
    assert!(
        !line
            .as_deref()
            .is_some_and(|l| l.contains("nothing to read yet")),
        "narrow: and not also on the note's line: {line:?}"
    );
}

/// Looking at a provider row never activates it: only its Use button
/// (or an accepted deliberate connect) does.
#[gpui::test]
fn looking_at_a_provider_row_does_not_activate_it(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    use crate::delu_settings::Provider;

    let (ws, cx) = open_with_text(cx, &long_note());
    draw(cx, &ws, (1360., 900.));
    ready_remote(&ws, cx);
    ws.update(cx, |w, cx| {
        w.open_settings(crate::settings::Page::Reader, cx)
    });
    for _ in 0..2 {
        draw(cx, &ws, (1360., 900.));
    }
    let click = |cx: &mut VisualTestContext, name: &'static str| {
        let b = cx
            .debug_bounds(name)
            .unwrap_or_else(|| panic!("{name} is drawn"));
        cx.simulate_click(b.center(), gpui::Modifiers::none());
        draw(cx, &ws, (1360., 900.));
    };
    assert_eq!(
        crate::settings::prefs().reader.provider,
        Provider::Anthropic,
        "the remote helper made Anthropic active"
    );
    click(cx, "OpenAI");
    assert_eq!(
        crate::settings::prefs().reader.provider,
        Provider::Anthropic,
        "looking at the OpenAI row (no key) does not activate it"
    );
    let viewed = cx.update(|_, cx| cx.global::<crate::delu_settings::ReaderUi>().viewed);
    assert_eq!(
        viewed,
        Some(Provider::OpenAi),
        "its detail is being looked at"
    );
    // Connected (its key answered Works), Use activates it (the row click
    // alone only looks: it closes the detail it was already showing).
    cx.update(|_, app| {
        crate::delu_settings::save_test_key(app, Provider::OpenAi, "sk-test-000000000000");
        crate::delu_settings::seed_test_key_check(
            app,
            Provider::OpenAi,
            crate::delu_settings::KeyCheck::Works("gpt-6.1-terra".into()),
        );
    });
    // An open row carries no button of its own: close it, then Use.
    click(cx, "OpenAI");
    click(cx, "reader-right-OpenAi");
    assert_eq!(
        crate::settings::prefs().reader.provider,
        Provider::OpenAi,
        "Use on the connected row: active"
    );
}

/// The key field remembers the provider it was opened for: typed (and
/// pasted, and replaced) for B while A is in use saves under B only, A's
/// key is untouched, the check goes to B's address only, and A stays active.
#[gpui::test]
fn a_typed_key_saves_under_the_viewed_provider_only(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&[
        "sk-openai-pasted-2222",
        "sk-openai-replaced-3333",
        "sk-openai-typed-1111",
        "sk-test-000000000000",
    ]);
    use crate::delu_settings::Provider;

    let (ws, cx) = open_with_text(cx, &long_note());
    draw(cx, &ws, (1360., 900.));
    ready_remote(&ws, cx);
    let (_mock, http) = fake_bridge_http(&ws, cx);
    let anthropic_key = cx
        .update(|_, app| {
            crate::delu_settings::resolve_key(
                &crate::delu_settings::secrets(app),
                Provider::Anthropic,
            )
            .map(|v| v.expose().to_owned())
        })
        .expect("Anthropic keyed by the remote helper");
    ws.update(cx, |w, cx| {
        w.open_settings(crate::settings::Page::Reader, cx)
    });
    for _ in 0..2 {
        draw(cx, &ws, (1360., 900.));
    }
    let click = |cx: &mut VisualTestContext, name: &'static str| {
        let b = cx
            .debug_bounds(name)
            .unwrap_or_else(|| panic!("{name} is drawn"));
        cx.simulate_click(b.center(), gpui::Modifiers::none());
        draw(cx, &ws, (1360., 900.));
    };
    // Look at OpenAI (no key): Anthropic stays in use.
    click(cx, "OpenAI");
    assert_eq!(
        crate::settings::prefs().reader.provider,
        Provider::Anthropic
    );
    // Open its key field and type: saved under OpenAI, check to OpenAI only.
    click(cx, "reader-key");
    cx.simulate_input("sk-openai-typed-1111");
    cx.simulate_keystrokes("enter");
    for _ in 0..10 {
        cx.run_until_parked();
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(200));
    }
    draw(cx, &ws, (1360., 900.));
    let secrets = cx.update(|_, app| crate::delu_settings::secrets(app));
    assert_eq!(
        crate::delu_settings::resolve_key(&secrets, Provider::Anthropic)
            .map(|v| v.expose().to_owned())
            .as_deref(),
        Some(anthropic_key.as_str()),
        "Anthropic's key untouched"
    );
    assert_eq!(
        crate::delu_settings::resolve_key(&secrets, Provider::OpenAi)
            .map(|v| v.expose().to_owned())
            .as_deref(),
        Some("sk-openai-typed-1111"),
        "typed key saved under OpenAI"
    );
    assert_eq!(
        crate::settings::prefs().reader.provider,
        Provider::Anthropic,
        "Anthropic still in use"
    );
    let _ = &http;
    let checked = cx.update(|_, app| {
        app.global::<crate::delu_settings::ReaderUi>()
            .key_checks
            .keys()
            .copied()
            .collect::<Vec<_>>()
    });
    assert!(
        checked.contains(&Provider::OpenAi),
        "the saved key was checked for OpenAI: {checked:?}"
    );
    assert!(
        !checked.contains(&Provider::Anthropic),
        "never checked for Anthropic: {checked:?}"
    );
    // The save may have raised the consent sheet for OpenAI: dismiss it so the
    // paste controls below are the ones clicked.
    if consent_open(&ws, cx) {
        ws.update(cx, |w, cx| w.consent_dismiss(cx));
        draw(cx, &ws, (1360., 900.));
    }
    // Clipboard paste into the field also lands under OpenAI.
    cx.update(|_, app| {
        app.write_to_clipboard(gpui::ClipboardItem::new_string(
            "sk-openai-pasted-2222".to_owned(),
        ));
    });
    let clip = cx.read_from_clipboard().and_then(|i| i.text());
    assert_eq!(
        clip.as_deref(),
        Some("sk-openai-pasted-2222"),
        "clipboard set"
    );
    draw(cx, &ws, (1360., 900.));
    {
        let b = cx.debug_bounds("reader-paste").expect("paste drawn");
        cx.simulate_mouse_move(
            b.center(),
            None::<gpui::MouseButton>,
            gpui::Modifiers::none(),
        );
        cx.simulate_mouse_down(b.center(), gpui::MouseButton::Left, gpui::Modifiers::none());
        cx.simulate_mouse_up(b.center(), gpui::MouseButton::Left, gpui::Modifiers::none());
        draw(cx, &ws, (1360., 900.));
    }
    for _ in 0..10 {
        cx.run_until_parked();
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(200));
    }
    draw(cx, &ws, (1360., 900.));
    let secrets = cx.update(|_, app| crate::delu_settings::secrets(app));
    let prefs_now = crate::settings::prefs();
    let hint_now = prefs_now.reader.key_hint(Provider::OpenAi);
    let store_failed =
        cx.update(|_, app| app.global::<crate::delu_settings::ReaderUi>().store_failed);
    assert_eq!(
        crate::delu_settings::resolve_key(&secrets, Provider::OpenAi)
            .map(|v| v.expose().to_owned())
            .as_deref(),
        Some("sk-openai-pasted-2222"),
        "pasted key saved under OpenAI (hint now {hint_now:?} store_failed {store_failed})"
    );
    assert_eq!(
        crate::delu_settings::resolve_key(&secrets, Provider::Anthropic)
            .map(|v| v.expose().to_owned())
            .as_deref(),
        Some(anthropic_key.as_str()),
        "Anthropic still untouched after paste"
    );
    // Replace: type again through the field.
    click(cx, "reader-key");
    cx.simulate_input("sk-openai-replaced-3333");
    cx.simulate_keystrokes("enter");
    for _ in 0..10 {
        cx.run_until_parked();
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(200));
    }
    let secrets = cx.update(|_, app| crate::delu_settings::secrets(app));
    assert_eq!(
        crate::delu_settings::resolve_key(&secrets, Provider::OpenAi)
            .map(|v| v.expose().to_owned())
            .as_deref(),
        Some("sk-openai-replaced-3333"),
        "replaced key saved under OpenAI"
    );
    assert_eq!(
        crate::delu_settings::resolve_key(&secrets, Provider::Anthropic)
            .map(|v| v.expose().to_owned())
            .as_deref(),
        Some(anthropic_key.as_str()),
        "Anthropic still untouched after replace"
    );
    assert_eq!(
        crate::settings::prefs().reader.provider,
        Provider::Anthropic
    );
}

/// At the button: all kinds off, press (said, nothing sent), kinds back
/// on, press again on the same note: a request goes out.
#[gpui::test]
fn kinds_off_then_on_presses_again(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(
        cx,
        "# Parking\n\nEveryone always agrees that the rent carries the bill for every cafe on the street and nobody checks the numbers at all here today now.\n",
    );
    draw(cx, &ws, (1360., 900.));
    ws.update(cx, |w, cx| {
        w.set_pref(
            |p| {
                p.reader.consent_once = true;
                p.reader.kinds = [false; 5];
                p.reader.provider = crate::delu_settings::Provider::OnThisComputer;
                p.reader.local_kind = crate::delu_settings::LocalKind::Ollama;
                p.reader.model = "mock".to_owned();
            },
            cx,
        );
    });
    // A counting mock behind a local built client, installed after the prefs
    // sync so the press-time sync sees the same choice and keeps it.
    let mock = std::sync::Arc::new(delu_ai::MockLlm::new());
    {
        let shared: std::sync::Arc<dyn delu_ai::LlmClient + Send + Sync> = mock.clone();
        let client = crate::delu_egress::Egress::with_fake_llm_http(
            shared,
            delu_ports::ReplayHttp::new(),
            false,
        );
        let hold = client.test_hold();
        let built = crate::delu_egress::Built {
            client: delu_reader::SharedLlm::new(client),
            model: delu_ai::ModelRef {
                provider: delu_ai::ProviderKind::Ollama,
                model: "mock".into(),
            },
            test_double: true,
            refusal: None,
            hold: hold.clone(),
        };
        ws.update(cx, |w, cx| {
            if let Some(bridge) = w.reader.bridge.as_mut() {
                bridge.set_client(&built);
            }
            w.reader.choice = Some(crate::delu_settings::reader_choice(cx));
            w.reader.test_double = true;
            w.reader.refusal = None;
            w.reader.llm = Some((built.client.clone(), built.model.clone()));
            w.reader.hold = Some(hold);
            w.reader.consent_held = false;
        });
    }
    draw(cx, &ws, (1360., 900.));
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    for _ in 0..20 {
        cx.run_until_parked();
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(100));
    }
    assert_eq!(mock.calls(), 0, "all kinds off: nothing sent");
    assert!(
        ws.read_with(cx, |w, _| w.reader.stopped_open),
        "the refusal opens its sentence instead of storing a line"
    );
    let (word, tip, status) = ws.read_with(cx, |w, cx| {
        let bare = w.reader.bar_status(cx, ws.entity_id());
        (
            bare.word.clone(),
            bare.tip.clone(),
            w.reader.status_text(cx, ws.entity_id()),
        )
    });
    assert_eq!(
        word, "nothing switched on",
        "drawn word beside the note: {status:?}"
    );
    assert_eq!(tip, "Everything Delu looks for is switched off.");
    assert!(
        status.contains("Everything Delu looks for is switched off."),
        "drawn status: {status:?}"
    );
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.reader.kinds = [true; 5], cx);
    });
    draw(cx, &ws, (1360., 900.));
    // The word follows the switches: one kind back on and it is gone,
    // before any press, with no mouse move needed.
    let (word, status) = ws.read_with(cx, |w, cx| {
        (
            w.reader.bar_status(cx, ws.entity_id()).word.clone(),
            w.reader.status_text(cx, ws.entity_id()),
        )
    });
    assert_ne!(
        word, "nothing switched on",
        "word gone once a kind is on: {status:?}"
    );
    assert!(
        !status.contains("Everything Delu looks for is switched off."),
        "the line itself is gone: {status:?}"
    );
    let calls = check_me_and_wait(&ws, cx, &mock);
    let (line2, reading2, choice2, run2) = ws.read_with(cx, |w, _| {
        let key = w.reader.note_key().expect("a note").to_owned();
        (
            w.reader.errors.get(&key).cloned(),
            w.reader.reading(),
            format!("{:?}", w.reader.choice),
            format!(
                "{:?}",
                w.reader.runs.get(&key).map(|r| r.progress.is_some())
            ),
        )
    });
    assert!(
        calls >= 1,
        "kinds back on: the press sends a request (calls {calls} line {line2:?} reading {reading2} choice {choice2} run {run2})"
    );
}

/// A local answer that was read but cannot be pointed at (gemma quoting
/// the title): the line says Delu found nothing it could point to and the
/// header never says failed. "Couldn't read" is for unparseable answers.
#[gpui::test]
fn a_local_answer_quoting_the_title_is_found_nothing_not_failed(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(
        cx,
        "# Zebra crossings\n\nEveryone always agrees that the rent carries the bill for every cafe on the street and nobody checks the numbers at all here today now.\n",
    );
    draw(cx, &ws, (1360., 900.));
    ws.update(cx, |w, cx| {
        w.set_pref(
            |p| {
                p.reader.consent_once = true;
                p.reader.kinds = [true; 5];
                p.reader.provider = crate::delu_settings::Provider::OnThisComputer;
                p.reader.local_kind = crate::delu_settings::LocalKind::Ollama;
                p.reader.model = "mock".to_owned();
            },
            cx,
        );
    });
    let reply = r#"{"annotations":[{"block_id":"t-title","quote":"Zebra crossings","kind":"question","severity":"minor","confidence":"high","title":"Who crosses?","body":"Who would use zebra crossings on this street?","question_for_author":"Who crosses here?","sources":[]}]}"#;
    let mock = std::sync::Arc::new(delu_ai::MockLlm::with_responses([reply]));
    {
        let shared: std::sync::Arc<dyn delu_ai::LlmClient + Send + Sync> = mock.clone();
        let client = crate::delu_egress::Egress::with_fake_llm_http(
            shared,
            delu_ports::ReplayHttp::new(),
            false,
        );
        let hold = client.test_hold();
        let built = crate::delu_egress::Built {
            client: delu_reader::SharedLlm::new(client),
            model: delu_ai::ModelRef {
                provider: delu_ai::ProviderKind::Ollama,
                model: "mock".into(),
            },
            test_double: true,
            refusal: None,
            hold: hold.clone(),
        };
        ws.update(cx, |w, cx| {
            if let Some(bridge) = w.reader.bridge.as_mut() {
                bridge.set_client(&built);
            }
            w.reader.choice = Some(crate::delu_settings::reader_choice(cx));
            w.reader.test_double = true;
            w.reader.refusal = None;
            w.reader.llm = Some((built.client.clone(), built.model.clone()));
            w.reader.hold = Some(hold);
            w.reader.consent_held = false;
        });
    }
    draw(cx, &ws, (1360., 900.));
    let calls = check_me_and_wait(&ws, cx, &mock);
    assert!(calls >= 1, "the press sent its request (calls {calls})");
    let (cards, word, line) = ws.read_with(cx, |w, cx| {
        let key = w.reader.note_key().expect("a note").to_owned();
        (
            w.reader.cards.len(),
            w.reader.bar_status(cx, ws.entity_id()).word.clone(),
            w.reader.errors.get(&key).cloned(),
        )
    });
    assert_eq!(cards, 0, "the title quote placed nothing");
    assert_ne!(word, "failed", "header word: {word} (line {line:?})");
    assert!(
        line.as_deref()
            .is_some_and(|l| l.contains("found nothing it could point to")),
        "the found-nothing line stands: {line:?}"
    );
    // Drawn, not only stored: the bar word, its tip and the status words
    // (what the desktop bar and the phone dock render) say the same.
    let (word, tip, status) = ws.read_with(cx, |w, cx| {
        let bare = w.reader.bar_status(cx, ws.entity_id());
        (
            bare.word.clone(),
            bare.tip.clone(),
            w.reader.status_text(cx, ws.entity_id()),
        )
    });
    assert_eq!(word, "couldn't place it", "drawn word: {status:?}");
    assert!(
        tip.contains("found nothing it could point to"),
        "tip: {tip:?}"
    );
    assert!(
        status.contains("found nothing it could point to"),
        "drawn status: {status:?}"
    );
    draw(cx, &ws, (390., 844.));
    let (word, status) = ws.read_with(cx, |w, cx| {
        (
            w.reader.bar_status(cx, ws.entity_id()).word.clone(),
            w.reader.status_text(cx, ws.entity_id()),
        )
    });
    assert_eq!(word, "couldn't place it", "phone width word: {status:?}");
    assert!(status.contains("found nothing it could point to"));
}

/// A withdrawn model (HTTP 410 from the provider): the bar says the model
/// is gone in its own words, pressing again shows the window and sends
/// nothing, and picking another model lets the next read go out.
#[gpui::test]
fn a_gone_model_shows_its_window_and_change_model_resumes(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(
        cx,
        "# Zebra crossings\n\nEveryone always agrees that the rent carries the bill for every cafe on the street and nobody checks the numbers at all here today now.\n",
    );
    draw(cx, &ws, (1360., 900.));
    ws.update(cx, |w, cx| {
        w.set_pref(
            |p| {
                p.reader.consent_once = true;
                p.reader.kinds = [true; 5];
                p.reader.provider = crate::delu_settings::Provider::Anthropic;
                p.reader.model = "mock-gone".to_owned();
            },
            cx,
        );
    });
    let gone = delu_ai::LlmError::ModelGone {
        model: "mock-gone".into(),
        provider: "Anthropic".into(),
    };
    let mock = std::sync::Arc::new(delu_ai::MockLlm::with_results([
        Err(gone),
        Ok(r#"{"annotations":[],"nothing_to_flag":true}"#.to_owned()),
        Ok(r#"{"annotations":[],"nothing_to_flag":true}"#.to_owned()),
    ]));
    {
        let shared: std::sync::Arc<dyn delu_ai::LlmClient + Send + Sync> = mock.clone();
        let client = crate::delu_egress::Egress::with_fake_llm_http(
            shared,
            delu_ports::ReplayHttp::new(),
            false,
        );
        let hold = client.test_hold();
        let built = crate::delu_egress::Built {
            client: delu_reader::SharedLlm::new(client),
            model: delu_ai::ModelRef {
                provider: delu_ai::ProviderKind::Anthropic,
                model: "mock-gone".into(),
            },
            test_double: true,
            refusal: None,
            hold: hold.clone(),
        };
        ws.update(cx, |w, cx| {
            if let Some(bridge) = w.reader.bridge.as_mut() {
                bridge.set_client(&built);
            }
            w.reader.choice = Some(crate::delu_settings::reader_choice(cx));
            w.reader.test_double = true;
            w.reader.refusal = None;
            w.reader.llm = Some((built.client.clone(), built.model.clone()));
            w.reader.hold = Some(hold);
            w.reader.consent_held = false;
        });
    }
    draw(cx, &ws, (1360., 900.));
    // The list read before the withdrawal still names the model: it must not end the stop.
    ws.update(cx, |_, cx| {
        crate::delu_settings::seed_test_live_models(
            cx,
            crate::delu_settings::Provider::Anthropic,
            &["mock-gone"],
        )
    });
    let calls = check_me_and_wait(&ws, cx, &mock);
    assert_eq!(calls, 1, "the press went out once");
    let (word, tip, status, action) = ws.read_with(cx, |w, cx| {
        let bare = w.reader.bar_status(cx, ws.entity_id());
        (
            bare.word.clone(),
            bare.tip.clone(),
            w.reader.status_text(cx, ws.entity_id()),
            w.reader.stopped.as_ref().map(|s| s.action),
        )
    });
    assert_eq!(word, "model gone", "drawn word: {status:?}");
    assert!(
        tip.contains("Mock-gone is no longer offered by Anthropic."),
        "the sentence, capitalised: {tip:?}"
    );
    assert!(
        status.contains("no longer offered by Anthropic"),
        "status: {status:?}"
    );
    assert_eq!(
        action,
        Some(delu_reader::FailureAction::ChangeModel),
        "the window offers Change model, never Try again"
    );
    let gone_prefs = crate::settings::prefs().reader.stops.clone();
    assert!(
        gone_prefs
            .iter()
            .any(|s| s.reason == delu_ai::StopReason::ModelGone && s.model == "mock-gone"),
        "remembered on this device: {gone_prefs:?}"
    );
    // Pressing again probes the model: the person's own press is never
    // refused for good (a still-gone model would fail and stop again).
    let calls = check_me_and_wait(&ws, cx, &mock);
    assert_eq!(calls, 2, "the second press went out");
    let word = ws.read_with(cx, |w, cx| {
        w.reader.bar_status(cx, ws.entity_id()).word.clone()
    });
    assert_ne!(
        word, "model gone",
        "the answered probe clears the stop: {word:?}"
    );
    // Pick another model: the stop clears with the choice stamp and the
    // next press goes out (the mock is reinstalled for the new pick, as
    // the real client would be rebuilt for it).
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.reader.model = "mock-other".to_owned(), cx);
    });
    draw(cx, &ws, (1360., 900.));
    let word = ws.read_with(cx, |w, cx| {
        w.reader.bar_status(cx, ws.entity_id()).word.clone()
    });
    assert_ne!(
        word, "model gone",
        "the pick itself clears the stop: {word:?}"
    );
    {
        let shared: std::sync::Arc<dyn delu_ai::LlmClient + Send + Sync> = mock.clone();
        let client = crate::delu_egress::Egress::with_fake_llm_http(
            shared,
            delu_ports::ReplayHttp::new(),
            false,
        );
        let hold = client.test_hold();
        let built = crate::delu_egress::Built {
            client: delu_reader::SharedLlm::new(client),
            model: delu_ai::ModelRef {
                provider: delu_ai::ProviderKind::Anthropic,
                model: "mock-other".into(),
            },
            test_double: true,
            refusal: None,
            hold: hold.clone(),
        };
        ws.update(cx, |w, cx| {
            if let Some(bridge) = w.reader.bridge.as_mut() {
                bridge.set_client(&built);
            }
            w.reader.choice = Some(crate::delu_settings::reader_choice(cx));
            w.reader.test_double = true;
            w.reader.refusal = None;
            w.reader.llm = Some((built.client.clone(), built.model.clone()));
            w.reader.hold = Some(hold);
            w.reader.consent_held = false;
        });
    }
    let calls = check_me_and_wait(&ws, cx, &mock);
    assert_eq!(
        calls, 3,
        "the next read after picking another model went out"
    );
    let word = ws.read_with(cx, |w, cx| {
        w.reader.bar_status(cx, ws.entity_id()).word.clone()
    });
    assert_ne!(
        word, "model gone",
        "the gone word is gone after the pick: {word:?}"
    );
}

/// A read that failed but will be tried again by itself is not "failed":
/// while a retry is owed the word is reading, and failed shows only once
/// nothing more will run. (Run 3: the bar said failed, then a comment
/// landed about 40 s later.)
#[gpui::test]
fn a_retried_read_never_says_failed(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, THREE_PARAS);
    draw(cx, &ws, (1360., 900.));
    // a retry is owed where an AI is connected and a paragraph still waits for its read
    ws.update(cx, |w, _| w.reader.window_active = true);
    connect(&ws, cx, std::sync::Arc::new(delu_ai::MockLlm::new()));
    type_a_paragraph(&ws, cx);
    ws.update(cx, |w, _| {
        let key = w.reader.note_key().expect("a note").to_owned();
        w.reader.held = crate::delu_reader::state::Hold::None;
        w.reader
            .set_trouble_at(&key, "Delu couldn't reach the model.".into());
        w.reader.wake_at = Some(crate::delu_reader::clock::now_ms() + 60_000);
    });
    let word = ws.read_with(cx, |w, cx| {
        w.reader.bar_status(cx, ws.entity_id()).word.clone()
    });
    assert_eq!(word, "reading", "a retry is owed: never failed");
    ws.update(cx, |w, _| w.reader.wake_at = None);
    let word = ws.read_with(cx, |w, cx| {
        w.reader.bar_status(cx, ws.entity_id()).word.clone()
    });
    assert_eq!(word, "failed", "over: the failure shows");
}

/// The phone's comments sheet is the one place for every word: for every bar
/// state (the walk is exhaustive) a tap on the pill opens the sheet, its top
/// draws that state's sentence, and its button when the state has one - in a
/// note with and without comments.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn every_bar_state_opens_the_phone_sheet_with_its_sentence(cx: &mut TestAppContext) {
    use crate::delu_reader::state::{CoreKind, DeluReader};
    fn has_sentence(kind: &CoreKind) -> bool {
        match kind {
            CoreKind::Idle => false,
            CoreKind::ReadOnly
            | CoreKind::Consent
            | CoreKind::Stopped(_)
            | CoreKind::Reading(_)
            | CoreKind::Failure(_)
            | CoreKind::Line(_)
            | CoreKind::Waiting
            | CoreKind::Nothing => true,
        }
    }
    fn has_action(kind: &CoreKind) -> bool {
        match kind {
            CoreKind::Stopped(_) | CoreKind::Consent | CoreKind::Reading(_) => true,
            CoreKind::Line(l) => {
                l.as_str() == delu_reader::NO_KINDS_LINE
                    || l.as_str() == crate::delu_settings::unreadable_line(false)
            }
            CoreKind::ReadOnly
            | CoreKind::Failure(_)
            | CoreKind::Waiting
            | CoreKind::Nothing
            | CoreKind::Idle => false,
        }
    }
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_files(cx, &[("Untitled 5".to_owned(), THREE_PARAS.to_owned())]);
    draw(cx, &ws, (390., 844.));
    // The sheet says the permission sentence only once the banner is closed.
    close_banner(&ws, cx);
    let arrive = |cx: &mut VisualTestContext| {
        for _ in 0..10 {
            cx.run_until_parked();
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(50));
        }
    };
    for with_comments in [false, true] {
        if with_comments {
            mock_bridge(&ws, cx);
            let _ = a_card(&ws, cx);
            assert!(ws.read_with(cx, |w, _| !w.reader.cards.is_empty()));
        }
        for kind in DeluReader::all_core_kinds_for_test() {
            ws.update(cx, |w, _| w.reader.set_core_kind_for_test(&kind));
            draw(cx, &ws, (390., 844.));
            let pill = cx.debug_bounds("bb-notes").expect("the notes pill");
            cx.simulate_click(pill.center(), gpui::Modifiers::none());
            arrive(cx);
            draw(cx, &ws, (390., 844.));
            assert!(
                cx.debug_bounds("touch-sheet").is_some(),
                "{kind:?} (comments {with_comments}): a tap always opens the sheet"
            );
            assert_eq!(
                cx.debug_bounds("sheet-sentence").is_some(),
                has_sentence(&kind),
                "{kind:?} (comments {with_comments}): the sentence is drawn exactly when there is one"
            );
            assert_eq!(
                cx.debug_bounds("sheet-sentence-action").is_some(),
                has_action(&kind),
                "{kind:?} (comments {with_comments}): the button when the state has one"
            );
            ws.update_in(cx, |w, window, cx| w.reader_select(None, window, cx));
            arrive(cx);
            draw(cx, &ws, (390., 844.));
        }
    }
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// H5: a local model that thinks inside its reply drafts a card there. It never reaches
/// the margin, neither while the reply streams nor when it ends.
#[gpui::test]
fn a_local_models_thinking_never_becomes_a_comment(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(
        cx,
        "# Parking\n\nEveryone always agrees that the rent carries the bill for every cafe on the street and nobody checks the numbers at all here today now.\n",
    );
    draw(cx, &ws, (1360., 900.));
    ws.update(cx, |w, cx| {
        w.set_pref(
            |p| {
                p.reader.consent_once = true;
                p.reader.kinds = [true; 5];
                p.reader.provider = crate::delu_settings::Provider::OnThisComputer;
                p.reader.local_kind = crate::delu_settings::LocalKind::Ollama;
                p.reader.model = "mock".to_owned();
            },
            cx,
        );
    });
    let draft = r#"{"annotations":[{"block_id":"b1","quote":"Everyone always agrees","kind":"question","severity":"minor","confidence":"high","title":"Who agrees?","body":"Which people agree about the rent?","question_for_author":"Who agrees?","sources":[]}]}"#;
    let reply = format!(
        "Let me try: {draft} No, that is weak.</think>{{\"annotations\":[],\"nothing_to_flag\":true}}"
    );
    let mock = std::sync::Arc::new(delu_ai::MockLlm::with_responses([reply]));
    install_local_mock(cx, &ws, mock.clone());
    draw(cx, &ws, (1360., 900.));
    let calls = check_me_and_wait(&ws, cx, &mock);
    assert!(calls >= 1, "the press sent its request (calls {calls})");
    let cards = ws.read_with(cx, |w, _| w.reader.cards.len());
    assert_eq!(cards, 0, "a drafted card in the thinking was stored");
}

/// A local server that says its model is loading and then keeps still.
struct StillLoading;

impl delu_ai::LlmClient for StillLoading {
    fn complete(
        &self,
        _: delu_ai::CompletionRequest,
    ) -> delu_ai::LlmFuture<'_, Result<delu_ai::CompletionResponse, delu_ai::LlmError>> {
        Box::pin(futures::future::pending())
    }

    fn complete_stream<'a>(
        &'a self,
        req: delu_ai::CompletionRequest,
        sink: &'a mut delu_ai::StreamSink<'a>,
    ) -> delu_ai::LlmFuture<'a, Result<delu_ai::CompletionResponse, delu_ai::LlmError>> {
        sink(delu_ai::StreamEvent::Loading);
        self.complete(req)
    }
}

/// A note open with local AI on and Ollama picked, ready for a mock client.
fn open_on_ollama<'a>(
    cx: &'a mut TestAppContext,
    text: &str,
) -> (Entity<Workspace>, &'a mut VisualTestContext) {
    let (ws, cx) = open_with_text(cx, text);
    draw(cx, &ws, (1360., 900.));
    ws.update(cx, |w, cx| {
        w.set_pref(
            |p| {
                p.reader.consent_once = true;
                p.reader.kinds = [true; 5];
                p.reader.provider = crate::delu_settings::Provider::OnThisComputer;
                p.reader.local_kind = crate::delu_settings::LocalKind::Ollama;
                p.reader.model = "mock".to_owned();
            },
            cx,
        );
    });
    (ws, cx)
}

fn settle(cx: &mut VisualTestContext) {
    for _ in 0..10 {
        cx.run_until_parked();
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(100));
    }
}

fn note_line(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> Option<String> {
    ws.read_with(cx, |w, _| {
        let key = w.reader.note_key().expect("a note").to_owned();
        w.reader.errors.get(&key).cloned()
    })
}

/// A provider that turns the key down is said to have refused it, on the note's line and on the
/// bar: never "Add a key", which is for when there is no key to send.
#[gpui::test]
fn check_me_says_the_provider_refused_the_key(cx: &mut TestAppContext) {
    let (ws, cx) = open_on_ollama(
        cx,
        "# Parking\n\nEveryone always agrees that the rent carries the bill for every cafe on the street and nobody checks the numbers at all here today now.\n",
    );
    let mock = std::sync::Arc::new(delu_ai::MockLlm::with_results([Err(
        delu_ai::LlmError::KeyRefused,
    )]));
    install_local_mock(cx, &ws, mock.clone());
    draw(cx, &ws, (1360., 900.));
    assert_eq!(check_me_and_wait(&ws, cx, &mock), 1);
    assert_eq!(
        note_line(&ws, cx).as_deref(),
        Some("The provider refused your key. Replace it in Settings \u{203a} Delu AI.")
    );
    let tip = ws.read_with(cx, |w, cx| w.reader.bar_status(cx, ws.entity_id()).tip);
    assert!(tip.starts_with("The provider refused your key"), "{tip:?}");
}

/// A key refused by a run stays refused on record, so the row still says so after a restart
/// instead of Connected. An answered run takes it back.
#[gpui::test]
fn a_refused_key_is_not_connected_after_a_restart(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    use crate::delu_settings::{Provider, StatusState};
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1360., 900.));
    ready_remote(&ws, cx);
    draw(cx, &ws, (1360., 900.));
    let fakes = fake_bridge_http_with(
        &ws,
        cx,
        std::sync::Arc::new(delu_ai::MockLlm::with_results([Err(
            delu_ai::LlmError::KeyRefused,
        )])),
    );
    yes_after_silence(cx, &ws, &fakes);
    assert_eq!(check_me_and_wait(&ws, cx, &fakes.0), 1);
    let prefs = crate::settings::prefs().reader;
    assert!(prefs.key_refused(Provider::Anthropic), "kept on record");
    // as after a restart: this session's checks are gone, the record stays
    cx.update(|_, cx| crate::delu_settings::forget_key_checks_for_test(cx));
    // the row is read by the settings page
    ws.update(cx, |w, cx| {
        w.open_settings(Page::Reader, cx);
        cx.notify();
    });
    draw(cx, &ws, (1360., 900.));
    let shown = cx
        .update(|_, cx| crate::delu_settings::status_state(cx, &prefs, Some(Provider::Anthropic)));
    assert_eq!(shown, StatusState::Refused);
}

/// H4: a server still loading its model is said on the status line.
#[gpui::test]
fn a_loading_local_model_says_so(cx: &mut TestAppContext) {
    let (ws, cx) = open_on_ollama(
        cx,
        "# Parking\n\nEveryone always agrees that the rent carries the bill for every cafe on the street and nobody checks the numbers at all here today now.\n",
    );
    install_local_mock(cx, &ws, std::sync::Arc::new(StillLoading));
    draw(cx, &ws, (1360., 900.));
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    settle(cx);
    let shown = ws.read_with(cx, |w, _| {
        let key = w.reader.note_key().expect("a note").to_owned();
        w.reader.runs[&key]
            .progress
            .as_ref()
            .map(|p| p.shown.clone())
    });
    assert_eq!(shown.as_deref(), Some("Loading your local model\u{2026}"));
}

/// H3: a note that only partly fits the model's window says what was read.
#[gpui::test]
fn a_shrunk_local_read_says_what_was_read(cx: &mut TestAppContext) {
    // Two paragraphs of about 10,000 tokens each: one fits Ollama's 16,384, both do not.
    let paragraph = "word ".repeat(8_000);
    let (ws, cx) = open_on_ollama(cx, &format!("# Parking\n\n{paragraph}\n\n{paragraph}\n"));
    let mock = std::sync::Arc::new(delu_ai::MockLlm::with_responses([
        r#"{"annotations":[],"nothing_to_flag":true}"#,
    ]));
    install_local_mock(cx, &ws, mock.clone());
    draw(cx, &ws, (1360., 900.));
    let calls = check_me_and_wait(&ws, cx, &mock);
    assert!(calls >= 1, "the press sent its request (calls {calls})");
    assert_eq!(
        note_line(&ws, cx).as_deref(),
        Some("Read 1 of 2 paragraphs. Check again for the rest.")
    );
    // The next press reads the other one: the note is read, so there is no rest to ask for.
    let again = check_me_and_wait(&ws, cx, &mock);
    assert!(again > calls, "the second press sent its own request");
    assert_eq!(note_line(&ws, cx).as_deref(), Some("read · nothing to ask"));
}

/// Puts a counting mock behind a local Ollama client, after the prefs sync, so the
/// press-time sync sees the same choice and keeps it.
fn install_local_mock(
    cx: &mut VisualTestContext,
    ws: &Entity<Workspace>,
    shared: std::sync::Arc<dyn delu_ai::LlmClient + Send + Sync>,
) {
    let client = crate::delu_egress::Egress::with_fake_llm_http(
        shared,
        delu_ports::ReplayHttp::new(),
        false,
    );
    let hold = client.test_hold();
    let built = crate::delu_egress::Built {
        client: delu_reader::SharedLlm::new(client),
        model: delu_ai::ModelRef {
            provider: delu_ai::ProviderKind::Ollama,
            model: "mock".into(),
        },
        test_double: true,
        refusal: None,
        hold: hold.clone(),
    };
    ws.update(cx, |w, cx| {
        if let Some(bridge) = w.reader.bridge.as_mut() {
            bridge.set_client(&built);
        }
        w.reader.choice = Some(crate::delu_settings::reader_choice(cx));
        w.reader.test_double = true;
        w.reader.refusal = None;
        w.reader.llm = Some((built.client.clone(), built.model.clone()));
        w.reader.hold = Some(hold);
        w.reader.consent_held = false;
    });
}

/// The saved model missing from the last answered list: the press asks the
/// server once before refusing (header neutral, nothing sent), and when the
/// model is back on the server the next press's own look finds it and the
/// check runs in that same press, with no Settings visit and no new choice.
#[gpui::test]
fn a_missing_saved_model_press_rechecks_the_server_once(cx: &mut TestAppContext) {
    use crate::app::render_tests::getting_started::{FakeLocal, set_fake_local};

    let (ws, cx) = open_with_text(
        cx,
        "# Parking\n\nEveryone always agrees that the rent carries the bill for every cafe on the street and nobody checks the numbers at all here today now.\n",
    );
    draw(cx, &ws, (1360., 900.));
    ws.update(cx, |w, cx| {
        w.set_pref(
            |p| {
                p.reader.consent_once = true;
                p.reader.kinds = [true; 5];
                p.reader.provider = crate::delu_settings::Provider::OnThisComputer;
                p.reader.local_kind = crate::delu_settings::LocalKind::Ollama;
                p.reader.model = "fake-model-1:latest".to_owned();
            },
            cx,
        );
    });
    // Opening Delu AI creates the reader UI; the fake server (listing
    // fake-model-0 only) is installed after it exists, then one probe
    // against it leaves the answered list lacking the saved pick.
    let fake = FakeLocal::new(true, true, 0);
    ws.update(cx, |w, cx| {
        w.open_settings(crate::settings::Page::Reader, cx);
    });
    draw(cx, &ws, (1360., 900.));
    set_fake_local(cx, &fake);
    fake.open_gate();
    ws.update(cx, |w, cx| w.reader_probe_local_now(cx));
    for _ in 0..10 {
        cx.run_until_parked();
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(100));
    }
    draw(cx, &ws, (1360., 900.));
    let hits_before = fake.hits();
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    for _ in 0..40 {
        cx.run_until_parked();
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(100));
    }
    draw(cx, &ws, (1360., 900.));
    let (word, line, refused) = ws.read_with(cx, |w, cx| {
        let key = w.reader.note_key().expect("a note").to_owned();
        (
            w.reader.bar_status(cx, ws.entity_id()).word.clone(),
            w.reader.errors.get(&key).cloned(),
            w.reader.refusal.clone(),
        )
    });
    assert!(
        fake.hits() > hits_before,
        "the press asked the server itself (hits {} -> {})",
        hits_before,
        fake.hits()
    );
    assert!(refused.is_some(), "still missing: refused after the look");
    assert_ne!(word, "failed", "header word: {word} (line {line:?})");
    assert!(
        line.as_deref()
            .is_some_and(|l| l.contains("fake-model-1:latest isn't on this computer")),
        "the missing-model line stands: {line:?}"
    );

    // The model is pulled again: the next press looks, finds it, and runs
    // in that same press. The look is gated so the press's own sync lands
    // first; a counting mock stands behind the choice the look proclaims,
    // so the resumed check runs on the mock, deterministically.
    let _ = fake.clone().with_models(2);
    fake.close_gate();
    let hits_before = fake.hits();
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    for _ in 0..5 {
        cx.run_until_parked();
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(100));
    }
    let mock = std::sync::Arc::new(delu_ai::MockLlm::with_responses([
        r#"{"annotations":[]}"#.to_owned()
    ]));
    {
        let shared: std::sync::Arc<dyn delu_ai::LlmClient + Send + Sync> = mock.clone();
        let client = crate::delu_egress::Egress::with_fake_llm_http(
            shared,
            delu_ports::ReplayHttp::new(),
            false,
        );
        let hold = client.test_hold();
        let built = crate::delu_egress::Built {
            client: delu_reader::SharedLlm::new(client),
            model: delu_ai::ModelRef {
                provider: delu_ai::ProviderKind::Ollama,
                model: "fake-model-1:latest".into(),
            },
            test_double: true,
            refusal: None,
            hold: hold.clone(),
        };
        ws.update(cx, |w, _| {
            if let Some(bridge) = w.reader.bridge.as_mut() {
                bridge.set_client(&built);
            }
            let mut choice = w.reader.choice.clone().expect("a choice stands");
            choice.model = "fake-model-1:latest".to_owned();
            w.reader.choice = Some(choice);
            w.reader.test_double = true;
            w.reader.llm = Some((built.client.clone(), built.model.clone()));
            w.reader.hold = Some(hold);
            w.reader.consent_held = false;
        });
    }
    fake.open_gate();
    let mut calls = 0;
    for _ in 0..60 {
        cx.run_until_parked();
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(100));
        calls = mock.calls();
        if calls >= 1 && ws.read_with(cx, |w, _| w.reader.refusal.is_none()) {
            break;
        }
    }
    assert!(
        fake.hits() > hits_before,
        "the second press asked the server too (hits {} -> {})",
        hits_before,
        fake.hits()
    );
    assert_eq!(
        ws.read_with(cx, |w, _| w.reader.refusal.clone()),
        None,
        "after the re-pull the press's own look clears the refusal"
    );
    assert!(
        calls >= 1,
        "the check ran in that same press (mock calls {calls})"
    );
}

/// The missing-model rig with the gate shut: the saved pick is
/// fake-model-1, the fake server lists fake-model-0 only, and one probe
/// has answered so already. Returns the window, context, fake and note key.
#[cfg(not(target_family = "wasm"))]
fn missing_model_gated_setup(
    cx: &mut TestAppContext,
) -> (
    Entity<Workspace>,
    &mut VisualTestContext,
    crate::app::render_tests::getting_started::FakeLocal,
) {
    missing_model_gated_setup_files(
        cx,
        &[(
            "Parking".to_owned(),
            "# Parking\n\nEveryone always agrees that the rent carries the bill for every cafe on the street and nobody checks the numbers at all here today now.\n".to_owned(),
        )],
    )
}

#[cfg(not(target_family = "wasm"))]
fn missing_model_gated_setup_files<'a>(
    cx: &'a mut TestAppContext,
    files: &[(String, String)],
) -> (
    Entity<Workspace>,
    &'a mut VisualTestContext,
    crate::app::render_tests::getting_started::FakeLocal,
) {
    use crate::app::render_tests::getting_started::{FakeLocal, set_fake_local};

    let (ws, cx) = open_files(cx, files);
    draw(cx, &ws, (1360., 900.));
    ws.update(cx, |w, cx| {
        w.set_pref(
            |p| {
                p.reader.consent_once = true;
                p.reader.kinds = [true; 5];
                p.reader.provider = crate::delu_settings::Provider::OnThisComputer;
                p.reader.local_kind = crate::delu_settings::LocalKind::Ollama;
                p.reader.model = "fake-model-1:latest".to_owned();
            },
            cx,
        );
    });
    let fake = FakeLocal::new(true, true, 0);
    ws.update(cx, |w, cx| {
        w.open_settings(crate::settings::Page::Reader, cx);
    });
    draw(cx, &ws, (1360., 900.));
    set_fake_local(cx, &fake);
    fake.open_gate();
    ws.update(cx, |w, cx| w.reader_probe_local_now(cx));
    for _ in 0..10 {
        cx.run_until_parked();
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(100));
    }
    fake.close_gate();
    (ws, cx, fake)
}

#[cfg(not(target_family = "wasm"))]
fn press_recheck_state(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> (bool, String) {
    let pending = cx.update(|_, app| {
        app.global::<crate::delu_settings::ReaderUi>()
            .press_recheck
            .as_ref()
            .map(|p| (p.started_ms, p.provider))
    });
    let word = ws.read_with(cx, |w, cx| {
        w.reader.bar_status(cx, ws.entity_id()).word.clone()
    });
    (
        pending.is_some(),
        format!(
            "word={word} started={:?} provider={:?}",
            pending.map(|(s, _)| s),
            pending.map(|(_, p)| p)
        ),
    )
}

#[cfg(not(target_family = "wasm"))]
fn pump_ms(cx: &mut VisualTestContext, steps: usize) {
    for _ in 0..steps {
        cx.run_until_parked();
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(100));
    }
}

/// A waiting press whose look is replaced by another look is dropped (not
/// left Some forever) and the next press asks anew; a press waiting past
/// the probe's time limit starts anew at the next press.
#[gpui::test]
fn a_replaced_look_drops_the_waiting_press(cx: &mut TestAppContext) {
    let (ws, cx, _fake) = missing_model_gated_setup(cx);
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    pump_ms(cx, 5);
    let (pending, why) = press_recheck_state(&ws, cx);
    assert!(
        pending && why.contains("word=reading"),
        "the press waits on its look: {why}"
    );
    assert_eq!(
        ws.read_with(cx, |w, cx| w
            .reader
            .bar_status(cx, ws.entity_id())
            .word
            .clone()),
        "reading",
        "the header shows the busy word while waiting: {why}"
    );

    // Another look replaces the waiting press's look (a fresh probe answer
    // is seeded, then a new probe begins): the press is dropped.
    cx.update(|_, app| {
        crate::delu_settings::seed_local_probe(
            app,
            Some(delu_llm::DiscoveredLocalServer {
                kind: delu_llm::LocalServerKind::Ollama,
                root: delu_llm::OLLAMA_ROOT.to_owned(),
                models: vec![delu_llm::LocalModelInfo {
                    id: "fake-model-0:latest".to_owned(),
                    size_bytes: None,
                    context_length: None,
                    chat: None,
                }],
                online: Vec::new(),
            }),
        );
    });
    ws.update(cx, |w, cx| w.reader_probe_local_now(cx));
    let (pending, why) = press_recheck_state(&ws, cx);
    assert!(
        !pending && !why.contains("word=reading"),
        "the replaced look dropped the waiting press: {why}"
    );

    // And the next press waits anew (it is not stuck behind the old one).
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    pump_ms(cx, 5);
    let (pending, why) = press_recheck_state(&ws, cx);
    assert!(
        pending && why.contains("word=reading"),
        "a fresh press waits anew: {why}"
    );

    // Backdated past the probe's time limit, the next press starts anew:
    // a new probe generation answers it.
    let gen_before = cx.update(|_, app| {
        app.global::<crate::delu_settings::ReaderUi>()
            .local_probe_gen
    });
    cx.update(|_, app| {
        if let Some(p) = app
            .global_mut::<crate::delu_settings::ReaderUi>()
            .press_recheck
            .as_mut()
        {
            p.started_ms = p.started_ms.saturating_sub(60_000);
        }
    });
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    pump_ms(cx, 5);
    let gen_after = cx.update(|_, app| {
        app.global::<crate::delu_settings::ReaderUi>()
            .local_probe_gen
    });
    assert!(
        gen_after > gen_before,
        "the expired press started a new look ({gen_before} -> {gen_after})"
    );
}

/// The provider changed while the look was out: the waiting press is
/// dropped and nothing is checked for the new provider by it.
#[gpui::test]
fn a_provider_change_drops_the_waiting_press(cx: &mut TestAppContext) {
    let (ws, cx, fake) = missing_model_gated_setup(cx);
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    pump_ms(cx, 5);
    let (pending, why) = press_recheck_state(&ws, cx);
    assert!(pending, "the press waits: {why}");
    ws.update(cx, |w, cx| {
        w.set_pref(
            |p| p.reader.provider = crate::delu_settings::Provider::Anthropic,
            cx,
        );
    });
    fake.open_gate();
    pump_ms(cx, 10);
    let (pending, why) = press_recheck_state(&ws, cx);
    assert!(
        !pending && !why.contains("word=reading"),
        "the provider change dropped the waiting press: {why}"
    );
    let runs = ws.read_with(cx, |w, _| w.reader.runs.len());
    assert_eq!(runs, 0, "nothing was checked by the dropped press");
}

/// Another note is open when the look lands: the waiting press checks
/// nothing there.
#[gpui::test]
fn a_note_change_drops_the_waiting_press(cx: &mut TestAppContext) {
    let long = "Everyone always agrees that the rent carries the bill for every cafe on the street and nobody checks the numbers at all here today now.";
    let (ws, cx, fake) = missing_model_gated_setup_files(
        cx,
        &[
            ("Parking".to_owned(), format!("# Parking\n\n{long}\n")),
            ("Other".to_owned(), format!("# Other\n\n{long}\n")),
        ],
    );
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    pump_ms(cx, 5);
    let (pending, why) = press_recheck_state(&ws, cx);
    assert!(pending, "the press waits: {why}");
    let second = ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .find(|e| Some(&e.id) != w.current.as_ref())
            .map(|e| e.id.clone())
            .expect("the second note")
    });
    ws.update_in(cx, |w, window, cx| w.open(&second, window, cx));
    pump_ms(cx, 3);
    fake.open_gate();
    pump_ms(cx, 10);
    let (pending, why) = press_recheck_state(&ws, cx);
    assert!(
        !pending && !why.contains("word=reading"),
        "the note change dropped the waiting press: {why}"
    );
    let runs = ws.read_with(cx, |w, _| w.reader.runs.len());
    assert_eq!(runs, 0, "nothing was checked anywhere by the dropped press");
}

/// Two windows share the one press_recheck (app-global) but each window
/// derives its own busy word: a look begun in window 2 drops window 1's
/// waiting press and redraws window 1, and a look landing in window 2
/// resumes the press in window 1 (its own window), never checking in
/// window 2.
#[gpui::test]
fn a_look_in_another_window_drops_then_resumes_the_press_in_its_own(cx: &mut TestAppContext) {
    let (ws, cx, fake) = missing_model_gated_setup(cx);
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    pump_ms(cx, 5);
    let (pending, why) = press_recheck_state(&ws, cx);
    assert!(
        pending && why.contains("word=reading"),
        "window 1 waits: {why}"
    );

    // Window 2 begins its own look, replacing window 1's: window 1's press
    // is dropped there and its busy word goes, derived from the press.
    let mut tcx = cx.cx.clone();
    let (ws2, vcx2) = tcx.add_window_view(Workspace::new);
    vcx2.run_until_parked();
    ws2.update(cx, |w, cx| w.reader_probe_saved_server(true, cx));
    vcx2.run_until_parked();
    pump_ms(cx, 3);
    let (pending, why) = press_recheck_state(&ws, cx);
    assert!(
        !pending && !why.contains("word=reading"),
        "window 2's look dropped window 1's press: {why}"
    );

    // A fresh press in window 1 attaches to window 2's in-flight look.
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    pump_ms(cx, 5);
    let (pending, why) = press_recheck_state(&ws, cx);
    assert!(
        pending && why.contains("word=reading"),
        "window 1 waits on window 2's look: {why}"
    );
    let word2 = ws2.read_with(vcx2, |w, cx| {
        w.reader.bar_status(cx, ws2.entity_id()).word.clone()
    });
    assert_ne!(word2, "reading", "window 2 never shows window 1's press");

    // The look lands in window 2: the press resumes in window 1 (still
    // missing there, refused neutrally on window 1's own line).
    fake.open_gate();
    vcx2.run_until_parked();
    pump_ms(cx, 10);
    let (pending, why) = press_recheck_state(&ws, cx);
    assert!(!pending, "the press resolved: {why}");
    let line = ws.read_with(cx, |w, _| {
        let key = w.reader.note_key().expect("a note").to_owned();
        w.reader.errors.get(&key).cloned()
    });
    assert!(
        line.as_deref()
            .is_some_and(|l| l.contains("fake-model-1:latest isn't on this computer")),
        "window 1 refused on its own line: {line:?}"
    );
    let runs2 = ws2.read_with(vcx2, |w, _| w.reader.runs.len());
    assert_eq!(runs2, 0, "window 2 checked nothing for window 1's press");
}

/// R on a detached comment with no selection: the panel sentence flashes;
/// the header does not say failed, and no undrawn line is set.
#[gpui::test]
fn r_on_detached_without_selection_flashes_the_panel_sentence(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(
        cx,
        include_str!(
            "../../../../../platforms/web/delu-library/Essays/Stop making cities build parking.md"
        ),
    );
    draw(cx, &ws, (1360., 900.));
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
    let quote = ws.read_with(cx, |w, _| {
        w.reader
            .cards
            .first()
            .map(|c| c.quote.clone())
            .expect("a card to detach")
    });
    select_words(&ws, cx, &quote);
    cx.simulate_input("gone");
    for _ in 0..8 {
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(2));
        cx.run_until_parked();
    }
    draw(cx, &ws, (1360., 900.));
    assert!(
        ws.read_with(cx, |w, _| !w.reader.detached.is_empty()),
        "setup: the note is detached"
    );
    // A clean finished check clears any failure line the editing raised, so
    // the header starts neutral for the R press itself.
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    for _ in 0..80 {
        cx.run_until_parked();
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(100));
        if ws.read_with(cx, |w, _| !w.reader.reading()) {
            break;
        }
    }
    cx.run_until_parked();
    let detached_id = ws.read_with(cx, |w, _| w.reader.detached.first().map(|d| d.id.clone()));
    for _ in 0..12 {
        cx.simulate_keystrokes("alt-]");
        draw(cx, &ws, (1360., 900.));
        if ws.read_with(cx, |w, _| w.reader.selected.clone()) == detached_id {
            break;
        }
    }
    let prep = ws.read_with(cx, |w, cx| {
        let key = w.reader.note_key().expect("a note").to_owned();
        format!(
            "before-r word={} failures={:?} errors={:?}",
            w.reader.bar_status(cx, ws.entity_id()).word,
            w.reader.failures.get(&key).cloned(),
            w.reader.errors.get(&key).cloned()
        )
    });
    cx.simulate_keystrokes("r");
    draw(cx, &ws, (1360., 900.));
    let (flashing, line, failed_word) = ws.read_with(cx, |w, cx| {
        let key = w.reader.note_key().expect("a note").to_owned();
        (
            w.reader.detached_hint_until > crate::delu_reader::clock::now_ms(),
            w.reader.errors.get(&key).cloned(),
            w.reader.bar_status(cx, ws.entity_id()).word.clone(),
        )
    });
    assert!(
        flashing,
        "the panel sentence flashes after R with no selection ({prep})"
    );
    assert!(
        !line
            .as_deref()
            .is_some_and(|l| l.contains("Select the new words")),
        "the never-drawn line is gone: {line:?}"
    );
    assert_ne!(
        failed_word, "failed",
        "the header does not say failed ({prep}) line now: {line:?}"
    );
    assert!(
        ws.read_with(cx, |w, _| !w.reader.detached.is_empty()),
        "still detached: nothing re-attached without a selection"
    );
}

/// Pictures of the reading state at 800 and 900, light and dark, when
/// `DELU_NARROW_SHOTS` names the folder (skipped otherwise).
#[gpui::test]
#[ignore = "a picture tool, not a check: run it with cargo xtask shot narrow-reading"]
fn narrow_reading_shots(cx: &mut TestAppContext) {
    let Ok(dir) = std::env::var("DELU_NARROW_SHOTS") else {
        return;
    };
    let text = "# Parking\n\nEveryone always agrees with this claim and nobody has ever shown otherwise at all.\n";
    let (ws, cx) = open_with_text(cx, text);
    let handle = cx.windows()[0];
    for dark in [false, true] {
        crate::theme::set_dark(dark);
        for width in [800., 900.] {
            ws.update(cx, |w, cx| {
                w.sidebar_open = false;
                w.reader_sync_client(cx);
                // an AI is connected: with none, the bar has no words
                w.reader.refusal = None;
                w.reader.held = crate::delu_reader::state::Hold::None;
                let key = w.reader.note_key().expect("a note").to_owned();
                w.reader.runs.insert(
                    key,
                    crate::delu_reader::state::Run {
                        progress: Some(crate::delu_reader::state::Progress::new(
                            crate::delu_reader::clock::now_ms(),
                        )),
                        ..Default::default()
                    },
                );
            });
            draw(cx, &ws, (width, 900.));
            let img = cx
                .update(|window, _| window.render_to_image())
                .expect("screenshot");
            let _ = handle;
            let path = std::path::Path::new(&dir).join(format!(
                "narrow-reading-{}-{}.png",
                width as u32,
                if dark { "dark" } else { "light" }
            ));
            let mut png = Vec::new();
            img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
                .expect("encode");
            std::fs::create_dir_all(&dir).expect("shots dir");
            std::fs::write(&path, png).expect("write shot");
        }
    }
    crate::theme::set_dark(false);
}

/// Esc, 1 to 3 and Enter reach the voice card while the caret is in the note.
#[cfg(feature = "voice")]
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

/// B1: Check me reads the whole note even with a selection open, and its label never
/// changes (the scoped reads are the palette's explicit commands). The essay gives
/// the mock cards on more than one paragraph; a selection-scoped read stops at one.
#[gpui::test]
fn check_me_reads_the_whole_note_even_with_a_selection(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(
        cx,
        include_str!(
            "../../../../../platforms/web/delu-library/Essays/Stop making cities build parking.md"
        ),
    );
    draw(cx, &ws, (1360., 900.));
    select_words(&ws, cx, "folklore, copied from one city");
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    for _ in 0..60 {
        cx.run_until_parked();
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(1));
        if ws.read_with(cx, |w, _| w.reader.cards.len() >= 2) {
            break;
        }
    }
    cx.run_until_parked();
    let cards = ws.read_with(cx, |w, _| w.reader.cards.len());
    assert!(
        cards >= 2,
        "the whole note was read, not only the selection: {cards} cards"
    );
}

/// H1: "Also check on manual saves" fires on an explicit save (⌘S) only — never on the
/// shared `flush` that sync rounds, note switches and quit use. F10 hung the trigger
/// on `flush`, so leaving a note started a read nobody asked for.
#[gpui::test]
fn check_on_save_fires_only_on_an_explicit_save(cx: &mut TestAppContext) {
    use delu_doc::editor::core::{Pos, Selection};
    // a paragraph the engine will read (25+ words), so an edit makes it dirty
    let (ws, cx) = open_with_text(
        cx,
        "# Parking\n\nCities keep copying the same parking quota from each other and \
         nobody checks the numbers, so every new cafe opens with more spaces than \
         seats and the rent carries the bill for all of us.\n",
    );
    draw(cx, &ws, (1360., 900.));
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.reader.on_save_check = true, cx);
        // the test platform reports its window inactive; the focus gate needs it true
        w.reader.window_active = true;
    });
    // make the one paragraph dirty, as typing would
    ws.update_in(cx, |w, window, cx| {
        let ed = w.editor.clone().expect("editor");
        ed.update(cx, |e, _| {
            let mut last = None;
            e.core.doc.for_each_block(|b| {
                if b.kind.has_text() {
                    last = Some((b.id, b.text.len()));
                }
            });
            let (id, n) = last.expect("a paragraph");
            e.core.sel = Selection::caret(Pos::new(id, n));
            e.core.insert_text(" Every city, always.");
        });
        w.schedule_save(window, cx);
        assert!(w.flush(cx), "the flush saves");
        assert!(
            !w.reader.reading(),
            "a flush that is not an explicit save starts no check"
        );
    });
    // the explicit save: cmd-s with the caret in the note (no clock advance and no
    // park first: a settled tick in between would read the block itself and start
    // the cooldown, which is exactly the automatic path this test keeps out)
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| {
            if let Some(ed) = w.editor.clone() {
                window.focus(&ed.read(cx).focus.clone(), cx);
            }
        })
    });
    cx.simulate_keystrokes("cmd-s");
    assert!(
        ws.read_with(cx, |w, _| w.reader.reading()),
        "an explicit save starts the on-save check"
    );
    cx.run_until_parked();
    assert!(
        !ws.read_with(cx, |w, _| w.reader.troubled()),
        "the on-save check ran clean"
    );
}

/// The paragraph trigger: finishing a paragraph (Enter at its end) reads it once,
/// without waiting for the settle timer, and the read that follows is the only one.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn enter_at_the_end_of_a_paragraph_reads_it_once(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    let text = "# Parking\n\nCities keep copying the same parking quota from each other and \
         nobody checks the numbers, so every new cafe opens with more spaces than \
         seats and the rent carries the bill for all of us.\n";
    let (ws, cx) = open_with_text(cx, text);
    draw(cx, &ws, (1360., 900.));
    ready_remote(&ws, cx);
    draw(cx, &ws, (1360., 900.));
    let (mock, _http) = fake_bridge_http(&ws, cx);
    // the test machine's power state must not decide the test
    crate::delu_reader::env::set_power_for_test(Some((Some(false), Some(false))));
    ws.update(cx, |w, cx| {
        // Turn on Delu: the hold answered
        w.set_pref(|p| p.reader.consent_once = true, cx);
        // the test platform reports its window inactive; the focus gate needs it true
        w.reader.window_active = true;
    });
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| {
            let ed = w.editor.clone().expect("editor");
            window.focus(&ed.read(cx).focus.clone(), cx);
        })
    });
    // type at the end of the paragraph, then finish it
    select_words(&ws, cx, "for all of us.");
    cx.simulate_input("for all of us, every time.");
    cx.simulate_keystrokes("enter");
    for _ in 0..20 {
        cx.run_until_parked();
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(100));
    }
    crate::delu_reader::env::set_power_for_test(None);
    assert_eq!(mock.calls(), 1, "the finished paragraph was read once");
}

/// Owner repro (beta.2 Mac app): four short paragraphs (<25 words each),
/// Enter after each ("After each paragraph"), let time pass. Each paragraph
/// must be read: the first at once, the rest coalesced after the 90 s gap.
/// Goes through the real editor -> caret-left -> sync -> gate -> tick path.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn enter_after_each_of_four_short_paragraphs_reads_them(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    let text = "# Parking\n";
    let (ws, cx) = open_with_text(cx, text);
    // The owner's provider: OpenCode Go, so the Jev gate is asked first.
    draw(cx, &ws, (1360., 900.));
    ready_remote_as(&ws, cx, crate::delu_settings::Provider::OpenCodeGo);
    draw(cx, &ws, (1360., 900.));
    let (mock, http) = fake_bridge_http(&ws, cx);
    crate::delu_reader::env::set_power_for_test(Some((Some(false), Some(false))));
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.reader.consent_once = true, cx);
        w.reader.window_active = true;
    });
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| {
            let ed = w.editor.clone().expect("editor");
            window.focus(&ed.read(cx).focus.clone(), cx);
        })
    });
    // The caret rests in the empty paragraph under the title, as after
    // opening a fresh note and clicking into the body.
    ws.update(cx, |w, cx| {
        use delu_doc::editor::core::{Pos, Selection};
        let ed = w.editor.clone().expect("editor");
        ed.update(cx, |e, cx| {
            let mut last = None;
            e.core.doc.for_each_block(|b| {
                if b.kind.has_text() {
                    last = Some((b.id, b.text.len()));
                }
            });
            let (id, n) = last.expect("a paragraph");
            e.core.sel = Selection::caret(Pos::new(id, n));
            cx.notify();
        });
    });
    let http_before = http.seen().len();
    // Pin the reader clock so the 90 s gap can be crossed by holding time
    // forward instead of waiting in real time.
    let t0 = crate::delu_reader::clock::now_ms();
    crate::clock::set_unix_ms(t0);
    let paras = [
        "Parking minimums are a land tax dressed as safety.",
        "The council voted for them in secret last winter.",
        "Shoppers circle the block three times before buying coffee.",
        "Nobody checks the numbers before the rent goes up.",
    ];
    for p in paras {
        cx.simulate_input(p);
        cx.simulate_keystrokes("enter");
        pump_clock(cx, 20);
    }
    // Inside the gap: the rest are waiting, never lost.
    let waiting = ws.read_with(cx, |w, cx| w.reader.status_text(cx, ws.entity_id()));
    assert!(
        waiting.contains("will read"),
        "the bar says the finished paragraphs are waiting out the gap: {waiting}"
    );
    // Let the gap end: one coalesced run for the three waiting paragraphs.
    crate::clock::set_unix_ms(t0 + 95_000);
    ws.update(cx, |w, cx| w.reader_evaluate(cx));
    for _ in 0..200 {
        cx.run_until_parked();
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(200));
        if mock.calls() >= 2 {
            break;
        }
    }
    cx.run_until_parked();
    let calls = mock.calls();
    let gates = gate_posts(&http, http_before);
    crate::delu_reader::env::set_power_for_test(None);
    assert_eq!(
        calls, 2,
        "first paragraph at once, the other three coalesced after the gap"
    );
    assert!(gates >= 1, "the gate was asked before the reads");
}

/// A used-up plan stops automatic reads and says so on the bar, with what
/// to do; Check me can still be tried, and a success clears the stop.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn stopped_plan_holds_automatic_reads_and_check_me_still_tries(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    let text = "# Parking\n\nCities keep copying the same parking quota from each other and \
         nobody checks the numbers, so every new cafe opens with more spaces than \
         seats and the rent carries the bill for all of us.\n";
    let (ws, cx) = open_with_text(cx, text);
    let (mock, _http) = auto_read_ready(&ws, cx, (1360., 900.));
    // A real stop in the session (the same record a quota failure raises),
    // not a UI copy: the automatic gate reads the matched stop list.
    let now = crate::delu_reader::clock::now_ms();
    let subject = ws.update(cx, |w, cx| w.reader_stop_subject(cx));
    let stop = delu_ai::Stop::new(
        subject.provider.unwrap_or(delu_ai::ProviderKind::Anthropic),
        subject.model,
        subject.key,
        delu_ai::StopReason::Quota,
        now + 3_600_000,
        now,
    );
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.reader.stops = vec![stop], cx);
        if let Some(b) = w.reader.bridge.as_mut() {
            b.apply_settings(crate::settings::prefs().reader.to_settings());
        }
        w.reader_refresh_stopped(cx);
    });
    select_words(&ws, cx, "for all of us.");
    cx.simulate_input("for all of us, every time.");
    cx.simulate_keystrokes("enter");
    pump_clock(cx, 30);
    let status = ws.read_with(cx, |w, cx| w.reader.status_text(cx, ws.entity_id()));
    assert_eq!(mock.calls(), 0, "stopped: no automatic read was sent");
    // H1: the on-save automatic path knows "stopped" too.
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.reader.on_save_check = true, cx);
    });
    select_words(&ws, cx, "every time.");
    cx.simulate_input("every single time.");
    ws.update(cx, |w, cx| w.reader_after_save(cx));
    pump_clock(cx, 20);
    assert_eq!(mock.calls(), 0, "stopped: the on-save path sent nothing");
    assert!(
        status.contains("stopped") && status.contains("plan limit"),
        "the bar says stopped and why: {status}"
    );
    let tip = ws.read_with(cx, |w, cx| {
        w.reader.bar_status(cx, ws.entity_id()).tip.clone()
    });
    assert!(
        tip.contains("Plan limit used up"),
        "the popover sentence: {tip}"
    );
    // L2: one core kind — consent held wins over waiting in both
    // formatters; stopped wins over replying in both.
    ws.update(cx, |w, _| {
        w.reader.stopped = None;
        w.reader.consent_held = true;
        w.reader.wake_at = Some(crate::delu_reader::clock::now_ms() + 60_000);
    });
    let (long, short) = ws.read_with(cx, |w, cx| {
        (
            w.reader.status_text(cx, ws.entity_id()),
            w.reader.bar_status(cx, ws.entity_id()).word.clone(),
        )
    });
    assert_eq!(long, crate::delu_reader::state::say::PERMISSION);
    assert_eq!(
        short, "",
        "the short word never claims waiting under consent"
    );
    ws.update(cx, |w, _| {
        w.reader.consent_held = false;
        w.reader.stopped = Some(crate::delu_reader::state::Stopped {
            line: "plan limit used up".into(),
            action: delu_reader::FailureAction::ChangeModel,
            until_ms: crate::delu_reader::clock::now_ms() + 3_600_000,
            reset_ms: None,
            provider: String::new(),
            model: String::new(),
            gone: false,
        });
        w.reader.replying = Some("n1".into());
    });
    let (long, short) = ws.read_with(cx, |w, cx| {
        (
            w.reader.status_text(cx, ws.entity_id()),
            w.reader.bar_status(cx, ws.entity_id()).word.clone(),
        )
    });
    assert!(long.starts_with("stopped"), "{long}");
    assert_eq!(short, "stopped");
    ws.update(cx, |w, _| {
        w.reader.replying = None;
        w.reader.wake_at = None;
    });
    // M3: a stop is a fact about the choice. It persists device-locally,
    // shows while it matches, hides when the model changes, and comes back
    // when the model goes back while it is still true.
    let now = crate::delu_reader::clock::now_ms();
    let subject = ws.update(cx, |w, cx| w.reader_stop_subject(cx));
    let stop = delu_ai::Stop::new(
        subject.provider.unwrap_or(delu_ai::ProviderKind::Anthropic),
        subject.model,
        subject.key,
        delu_ai::StopReason::Quota,
        now + 3_600_000,
        now,
    );
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.reader.stops = vec![stop.clone()], cx);
        w.reader_apply_prefs(cx);
        w.reader_refresh_stopped(cx);
    });
    assert!(
        ws.read_with(cx, |w, _| w.reader.stopped.is_some()),
        "the stop shows for the same choice"
    );
    // A model change: the stop no longer matches (the record stays).
    let orig_prefs = crate::settings::prefs();
    let mut changed = orig_prefs.clone();
    changed.reader.model = "claude-sonnet-5-5".into();
    crate::settings::set_prefs_for_test(changed);
    ws.update(cx, |w, cx| w.reader_apply_prefs(cx));
    assert!(
        ws.read_with(cx, |w, _| w.reader.stopped.is_none()),
        "a model change hides the stop"
    );
    // Back: it is still true, so it comes back without anyone lowering it.
    crate::settings::set_prefs_for_test(orig_prefs.clone());
    ws.update(cx, |w, cx| w.reader_apply_prefs(cx));
    assert!(
        ws.read_with(cx, |w, _| w.reader.stopped.is_some()),
        "going back brings back what is still true"
    );
    // Check me can still be tried; a success clears the stop. Resync first
    // (the mismatch leg rebuilt the client), then put the mock back behind
    // the now-current choice so no later sync replaces it.
    ws.update(cx, |w, cx| w.reader_sync_client(cx));
    let http = delu_ports::ReplayHttp::new();
    let shared: std::sync::Arc<dyn delu_ai::LlmClient + Send + Sync> = mock.clone();
    let client = crate::delu_egress::Egress::with_fake_llm_http(shared, http, true);
    let hold = client.test_hold();
    hold.set(false);
    let built = crate::delu_egress::Built {
        client: delu_reader::SharedLlm::new(client),
        model: delu_ai::ModelRef {
            provider: delu_ai::ProviderKind::Anthropic,
            model: "claude-haiku-5-5".into(),
        },
        test_double: false,
        refusal: None,
        hold: hold.clone(),
    };
    ws.update(cx, |w, _| {
        let bridge = w.reader.bridge.as_mut().expect("the note has a bridge");
        bridge.set_client(&built);
        w.reader.test_double = false;
        w.reader.refusal = None;
        w.reader.llm = Some((built.client.clone(), built.model.clone()));
        w.reader.hold = Some(hold);
    });
    let subject = ws.update(cx, |w, cx| w.reader_stop_subject(cx));
    ws.update(cx, |w, cx| {
        let now = crate::delu_reader::clock::now_ms();
        let stop = delu_ai::Stop::new(
            subject.provider.unwrap_or(delu_ai::ProviderKind::Anthropic),
            subject.model,
            subject.key,
            delu_ai::StopReason::Quota,
            now + 3_600_000,
            now,
        );
        w.set_pref(|p| p.reader.stops = vec![stop], cx);
        let settings = crate::settings::prefs().reader.to_settings();
        if let Some(b) = w.reader.bridge.as_mut() {
            b.apply_settings(settings);
        }
        w.reader_refresh_stopped(cx);
    });
    assert!(
        ws.read_with(cx, |w, _| w.reader.stopped.is_some()),
        "the stop is up before the press"
    );
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    for _ in 0..40 {
        cx.run_until_parked();
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(100));
        if mock.calls() >= 1 {
            break;
        }
    }
    cx.run_until_parked();
    assert!(mock.calls() >= 1, "Check me was sent while stopped");
    let status = ws.read_with(cx, |w, cx| w.reader.status_text(cx, ws.entity_id()));
    crate::delu_reader::env::set_power_for_test(None);
    assert!(
        !status.contains("stopped"),
        "a successful Check me clears the stop: {status}"
    );
    assert!(
        crate::settings::prefs().reader.stops.is_empty(),
        "and the saved record with it"
    );
}

/// Enter inside an untouched paragraph splits it without changing any words:
/// no gate call and no read, however long the settle wait.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn enter_inside_an_untouched_paragraph_reads_nothing(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    let text = "# Parking\n\nCities keep copying the same parking quota from each other and \
         nobody checks the numbers, so every new cafe opens with more spaces than \
         seats and the rent carries the bill for all of us, every single time.\n";
    let (ws, cx) = open_with_text(cx, text);
    draw(cx, &ws, (1360., 900.));
    ready_remote(&ws, cx);
    draw(cx, &ws, (1360., 900.));
    let (mock, http) = fake_bridge_http(&ws, cx);
    crate::delu_reader::env::set_power_for_test(Some((Some(false), Some(false))));
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.reader.consent_once = true, cx);
        w.reader.window_active = true;
    });
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| {
            let ed = w.editor.clone().expect("editor");
            window.focus(&ed.read(cx).focus.clone(), cx);
        })
    });
    // the caret ends mid-paragraph, after a long enough left half
    select_words(&ws, cx, "the rent carries the bill");
    cx.simulate_input("the rent carries the bill");
    let http_before = http.seen().len();
    cx.simulate_keystrokes("enter");
    for _ in 0..40 {
        cx.run_until_parked();
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(1));
    }
    cx.run_until_parked();
    crate::delu_reader::env::set_power_for_test(None);
    assert_eq!(mock.calls(), 0, "a pure split reads nothing");
    assert_eq!(
        gate_posts(&http, http_before),
        0,
        "a pure split asks no decision gate"
    );
}

/// Moving the caret to another paragraph (a click, an arrow) finishes the one left: read once.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn leaving_a_paragraph_reads_it_once(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    let text = "# Parking\n\nCities keep copying the same parking quota from each other and \
         nobody checks the numbers, so every new cafe opens with more spaces than \
         seats and the rent carries the bill for all of us.\n\nA second paragraph sits here.\n";
    let (ws, cx) = open_with_text(cx, text);
    draw(cx, &ws, (1360., 900.));
    ready_remote(&ws, cx);
    draw(cx, &ws, (1360., 900.));
    let (mock, _http) = fake_bridge_http(&ws, cx);
    crate::delu_reader::env::set_power_for_test(Some((Some(false), Some(false))));
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.reader.consent_once = true, cx);
        w.reader.window_active = true;
    });
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| {
            let ed = w.editor.clone().expect("editor");
            window.focus(&ed.read(cx).focus.clone(), cx);
        })
    });
    select_words(&ws, cx, "for all of us.");
    cx.simulate_input("for all of us, always.");
    // the caret moves to the next paragraph, as a click there does
    ws.update(cx, |w, cx| {
        use delu_doc::editor::core::{Pos, Selection};
        let ed = w.editor.clone().expect("editor");
        ed.update(cx, |e, cx| {
            let mut second = None;
            e.core.doc.for_each_block(|b| {
                if b.text.text.contains("A second paragraph sits here") {
                    second = Some(b.id);
                }
            });
            e.core.sel = Selection::caret(Pos::new(second.expect("a second block"), 0));
            cx.notify();
        });
    });
    for _ in 0..20 {
        cx.run_until_parked();
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(100));
    }
    crate::delu_reader::env::set_power_for_test(None);
    assert_eq!(mock.calls(), 1, "the left paragraph was read once");
}

/// "Also check on manual saves" with a connected provider: ⌘S reads the dirty paragraph once.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn check_on_save_reads_once_with_a_connected_provider(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    use delu_doc::editor::core::{Pos, Selection};
    let text = "# Parking\n\nCities keep copying the same parking quota from each other and \
         nobody checks the numbers, so every new cafe opens with more spaces than \
         seats and the rent carries the bill for all of us.\n";
    let (ws, cx) = open_with_text(cx, text);
    draw(cx, &ws, (1360., 900.));
    ready_remote(&ws, cx);
    draw(cx, &ws, (1360., 900.));
    let (mock, _http) = fake_bridge_http(&ws, cx);
    crate::delu_reader::env::set_power_for_test(Some((Some(false), Some(false))));
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.reader.consent_once = true, cx);
        w.set_pref(|p| p.reader.on_save_check = true, cx);
        w.reader.window_active = true;
    });
    ws.update_in(cx, |w, window, cx| {
        let ed = w.editor.clone().expect("editor");
        ed.update(cx, |e, _| {
            let mut last = None;
            e.core.doc.for_each_block(|b| {
                if b.kind.has_text() {
                    last = Some((b.id, b.text.len()));
                }
            });
            let (id, n) = last.expect("a paragraph");
            e.core.sel = Selection::caret(Pos::new(id, n));
            e.core.insert_text(" Every city, always.");
        });
        window.focus(&ed.read(cx).focus.clone(), cx);
        cx.notify();
        w.schedule_save(window, cx);
    });
    cx.simulate_keystrokes("cmd-s");
    for _ in 0..20 {
        cx.run_until_parked();
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(100));
    }
    crate::delu_reader::env::set_power_for_test(None);
    assert_eq!(mock.calls(), 1, "the saved paragraph was read once");
}

/// Enter inside an untouched paragraph on the phone layout: still no words
/// changed, so no gate call and no read (the shared editor path).
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn enter_inside_an_untouched_paragraph_reads_nothing_on_the_phone_layout(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    let text = "# Parking\n\nCities keep copying the same parking quota from each other and \
         nobody checks the numbers, so every new cafe opens with more spaces than \
         seats and the rent carries the bill for all of us, every single time.\n";
    let (ws, cx) = open_with_text(cx, text);
    draw(cx, &ws, (390., 844.));
    ready_remote(&ws, cx);
    draw(cx, &ws, (390., 844.));
    let (mock, http) = fake_bridge_http(&ws, cx);
    crate::delu_reader::env::set_power_for_test(Some((Some(false), Some(false))));
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.reader.consent_once = true, cx);
        w.reader.window_active = true;
    });
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| {
            let ed = w.editor.clone().expect("editor");
            window.focus(&ed.read(cx).focus.clone(), cx);
        })
    });
    select_words(&ws, cx, "the rent carries the bill");
    cx.simulate_input("the rent carries the bill");
    let http_before = http.seen().len();
    cx.simulate_keystrokes("enter");
    for _ in 0..40 {
        cx.run_until_parked();
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(1));
    }
    cx.run_until_parked();
    crate::delu_reader::env::set_power_for_test(None);
    assert_eq!(
        mock.calls(),
        0,
        "a pure split reads nothing on the phone either"
    );
    assert_eq!(gate_posts(&http, http_before), 0);
}

/// On battery (the default switch on) an automatic read is paused, and the status line
/// says so instead of "idle" while Enter does nothing; Check me is unaffected (covered by
/// the bridge tests).
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn on_battery_the_status_says_automatic_reads_are_paused(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    let text = "# Parking\n\nCities keep copying the same parking quota from each other and \
         nobody checks the numbers, so every new cafe opens with more spaces than \
         seats and the rent carries the bill for all of us.\n";
    let (ws, cx) = open_with_text(cx, text);
    draw(cx, &ws, (1360., 900.));
    ready_remote(&ws, cx);
    draw(cx, &ws, (1360., 900.));
    let (mock, _http) = fake_bridge_http(&ws, cx);
    crate::delu_reader::env::set_power_for_test(Some((Some(true), Some(false))));
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.reader.consent_once = true, cx);
        w.reader.window_active = true;
    });
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| {
            let ed = w.editor.clone().expect("editor");
            window.focus(&ed.read(cx).focus.clone(), cx);
        })
    });
    select_words(&ws, cx, "for all of us.");
    cx.simulate_input("for all of us, every time.");
    cx.simulate_keystrokes("enter");
    for _ in 0..20 {
        cx.run_until_parked();
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(100));
    }
    let status = ws.read_with(cx, |w, cx| w.reader.status_text(cx, ws.entity_id()));
    crate::delu_reader::env::set_power_for_test(None);
    assert_eq!(mock.calls(), 0, "on battery nothing was read on its own");
    assert!(
        status.contains("paused on battery"),
        "the bar says why Enter read nothing: {status}"
    );
}

/// A note whose next paragraph is edited, synced and waiting out its settle pause: the setup
/// the stale-index cases need. The paragraph after the caret's is dirty (edited and synced,
/// not yet read), so leaving by a stale pre-sync index would read it at once.
const THREE_PARAS: &str = "# Parking\n\n\
    Everyone hates parking and nobody has ever shown otherwise in any town so the matter \
    is settled for good and the argument is over now for every street.\n\n\
    The council voted to double every minimum beside the station last winter and the \
    minutes say the mayor promised office rents would fall by spring for shoppers.\n\n\
    Shoppers keep circling the block three times before buying coffee because the prices \
    on the corner garage rise every month and nobody posts the hourly rate anywhere.\n";

/// The automatic-read rig (a counting mock behind the bridge), as in the Enter tests above.
#[cfg(not(target_family = "wasm"))]
fn auto_read_ready(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    size: (f32, f32),
) -> (std::sync::Arc<delu_ai::MockLlm>, delu_ports::ReplayHttp) {
    draw(cx, ws, size);
    ready_remote(ws, cx);
    draw(cx, ws, size);
    let ready = fake_bridge_http(ws, cx);
    crate::delu_reader::env::set_power_for_test(Some((Some(false), Some(false))));
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.reader.consent_once = true, cx);
        w.reader.window_active = true;
    });
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| {
            let ed = w.editor.clone().expect("editor");
            window.focus(&ed.read(cx).focus.clone(), cx);
        })
    });
    ready
}

/// Advance the test clock in 100 ms steps, parking between each (as the Enter tests do).
#[cfg(not(target_family = "wasm"))]
pub(super) fn pump_clock(cx: &mut VisualTestContext, steps: usize) {
    for _ in 0..steps {
        cx.run_until_parked();
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(100));
    }
}

/// Remember the block holding `needle` as the caret's block, without moving the editor caret:
/// the next editor move inside that block then reports no leave, so setup edits read nothing.
#[cfg(not(target_family = "wasm"))]
fn remember_block(ws: &Entity<Workspace>, cx: &mut VisualTestContext, needle: &str) {
    ws.update(cx, |w, cx| {
        let ed = w.editor.clone().expect("editor");
        let mut found = None;
        ed.read(cx).core.doc.for_each_block(|b| {
            if b.text.text.contains(needle) {
                found = Some((b.id, b.text.plain_text()));
            }
        });
        let (id, text) = found.expect("a block holds the needle");
        w.reader.caret_block = Some(id.0);
        w.reader.caret_text = Some(text);
    });
}

/// Put the editor caret just after `upto` in the block holding `needle` (the block's start when
/// `upto` is empty), and remember that block as the caret's, with its full text: the state a
/// synced mirror and a caret resting there leave behind.
#[cfg(not(target_family = "wasm"))]
fn put_caret_at_offset(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    needle: &str,
    upto: &str,
) {
    use delu_doc::editor::core::{Pos, Selection};
    ws.update(cx, |w, cx| {
        let ed = w.editor.clone().expect("editor");
        let mut found = None;
        ed.update(cx, |e, cx| {
            e.core.doc.for_each_block(|b| {
                if b.text.text.contains(needle) {
                    let at = b.text.text.find(upto).expect("upto is in the block");
                    found = Some((b.id, at + upto.len(), b.text.plain_text()));
                }
            });
            let (id, off, _) = found.clone().expect("a block holds the needle");
            e.core.sel = Selection::caret(Pos::new(id, off));
            cx.notify();
        });
        let (id, _, text) = found.expect("a block holds the needle");
        w.reader.caret_block = Some(id.0);
        w.reader.caret_text = Some(text);
    });
}

/// Edits the last paragraph of `THREE_PARAS` and lets the mirror sync it (1 s of clock: past
/// the 350 ms sync pause, far short of the 20 s settle). Nothing is read: the caret has not
/// left the paragraph, and its bookkeeping was remembered first so the move there leaves nothing.
#[cfg(not(target_family = "wasm"))]
fn dirty_last_paragraph(ws: &Entity<Workspace>, cx: &mut VisualTestContext) {
    remember_block(ws, cx, "Shoppers keep circling");
    select_words(ws, cx, "hourly rate anywhere.");
    cx.simulate_input("hourly rate in writing.");
    pump_clock(cx, 10);
}

/// Deletes the block holding `needle` through the editor core, as a block deletion does, and
/// reports the edit as an editor edit does (`reader_changed` schedules the mirror sync the
/// caret observer then forces).
#[cfg(not(target_family = "wasm"))]
fn delete_block_with(ws: &Entity<Workspace>, cx: &mut VisualTestContext, needle: &str) {
    ws.update_in(cx, |w, window, cx| {
        let ed = w.editor.clone().expect("editor");
        let mut found = None;
        ed.update(cx, |e, cx| {
            e.core.doc.for_each_block(|b| {
                if b.text.text.contains(needle) {
                    found = Some(b.id);
                }
            });
            e.core
                .delete_block(found.expect("a block holds the needle"));
            cx.notify();
        });
        w.reader_changed(window, cx);
    });
}

/// The open note's Markdown, for setup preconditions.
#[cfg(not(target_family = "wasm"))]
fn open_markdown(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> String {
    ws.read_with(cx, note_markdown)
}

/// Backspace at a paragraph's start merges it into the previous one: the caret lands in the
/// merged paragraph still being edited, so nothing is read at once — least of all the next
/// paragraph, which the pre-merge index points at after the sync.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn merging_with_backspace_reads_nothing_at_once(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    merging_with_backspace_reads_nothing_at_once_at(cx, (1360., 900.));
}

/// The same merge on the phone layout (the trigger is the shared editor path).
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn merging_with_backspace_reads_nothing_at_once_on_the_phone_layout(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    merging_with_backspace_reads_nothing_at_once_at(cx, (390., 844.));
}

#[cfg(not(target_family = "wasm"))]
fn merging_with_backspace_reads_nothing_at_once_at(cx: &mut TestAppContext, size: (f32, f32)) {
    let (ws, cx) = open_with_text(cx, THREE_PARAS);
    let (mock, _http) = auto_read_ready(&ws, cx, size);
    dirty_last_paragraph(&ws, cx);
    put_caret_at_offset(&ws, cx, "The council voted", "");
    assert_eq!(mock.calls(), 0, "setup read nothing");
    cx.simulate_keystrokes("backspace");
    pump_clock(cx, 20);
    crate::delu_reader::env::set_power_for_test(None);
    assert!(
        !open_markdown(&ws, cx).contains("\n\nThe council voted"),
        "backspace merged the paragraph into the previous one"
    );
    assert_eq!(
        mock.calls(),
        0,
        "merging reads nothing at once: the caret is in the merged paragraph"
    );
}

/// Deleting the caret's paragraph puts the caret on the next block: that block is where the
/// caret now rests, not one it left, so nothing is read at once.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn deleting_the_caret_paragraph_reads_nothing_at_once(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    deleting_the_caret_paragraph_reads_nothing_at_once_at(cx, (1360., 900.));
}

/// The same deletion on the phone layout.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn deleting_the_caret_paragraph_reads_nothing_at_once_on_the_phone_layout(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    deleting_the_caret_paragraph_reads_nothing_at_once_at(cx, (390., 844.));
}

#[cfg(not(target_family = "wasm"))]
fn deleting_the_caret_paragraph_reads_nothing_at_once_at(
    cx: &mut TestAppContext,
    size: (f32, f32),
) {
    let (ws, cx) = open_with_text(cx, THREE_PARAS);
    let (mock, _http) = auto_read_ready(&ws, cx, size);
    dirty_last_paragraph(&ws, cx);
    put_caret_at_offset(&ws, cx, "The council voted", "");
    assert_eq!(mock.calls(), 0, "setup read nothing");
    delete_block_with(&ws, cx, "The council voted");
    pump_clock(cx, 20);
    crate::delu_reader::env::set_power_for_test(None);
    assert!(
        !open_markdown(&ws, cx).contains("The council voted"),
        "the caret paragraph was deleted"
    );
    assert_eq!(
        mock.calls(),
        0,
        "deleting reads nothing at once: the caret rests on the next paragraph"
    );
}

/// Undoing an Enter split merges the halves again and the caret lands in the surviving
/// paragraph: nothing is read at once — the pre-undo index points at the next paragraph.
/// The split is made near the paragraph's start; it is a pure split (no
/// words changed), so leaving the first half at the split reads nothing
/// (no run, no cooldown) before the undo.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn undoing_a_split_reads_nothing_at_once(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    undoing_a_split_reads_nothing_at_once_at(cx, (1360., 900.));
}

/// The same undo on the phone layout.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn undoing_a_split_reads_nothing_at_once_on_the_phone_layout(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    undoing_a_split_reads_nothing_at_once_at(cx, (390., 844.));
}

#[cfg(not(target_family = "wasm"))]
fn undoing_a_split_reads_nothing_at_once_at(cx: &mut TestAppContext, size: (f32, f32)) {
    let (ws, cx) = open_with_text(cx, THREE_PARAS);
    let (mock, _http) = auto_read_ready(&ws, cx, size);
    dirty_last_paragraph(&ws, cx);
    put_caret_at_offset(
        &ws,
        cx,
        "The council voted",
        "The council voted to double every minimum beside the station",
    );
    cx.simulate_keystrokes("enter");
    pump_clock(cx, 5);
    let md = open_markdown(&ws, cx);
    assert!(
        md.contains("last winter and the minutes") && !md.contains("station last winter"),
        "Enter split the paragraph: {md}"
    );
    assert_eq!(mock.calls(), 0, "the short first half read nothing");
    cx.simulate_keystrokes("cmd-z");
    pump_clock(cx, 20);
    crate::delu_reader::env::set_power_for_test(None);
    assert!(
        open_markdown(&ws, cx).contains("beside the station last winter"),
        "undo merged the halves again"
    );
    assert_eq!(
        mock.calls(),
        0,
        "undoing a split reads nothing at once: the caret is in the merged paragraph"
    );
}

/// [`auto_read_ready`] with an OpenCodeGo choice, so the decision gate really
/// posts to `/systemone` through the fake HTTP (gate counts are observable).
#[cfg(not(target_family = "wasm"))]
fn auto_read_ready_remote(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    size: (f32, f32),
) -> (std::sync::Arc<delu_ai::MockLlm>, delu_ports::ReplayHttp) {
    draw(cx, ws, size);
    ready_remote_as(ws, cx, crate::delu_settings::Provider::OpenCodeGo);
    draw(cx, ws, size);
    let ready = fake_bridge_http(ws, cx);
    crate::delu_reader::env::set_power_for_test(Some((Some(false), Some(false))));
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.reader.consent_once = true, cx);
        w.reader.window_active = true;
    });
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| {
            let ed = w.editor.clone().expect("editor");
            window.focus(&ed.read(cx).focus.clone(), cx);
        })
    });
    ready
}

/// Decision-gate POSTs (`/systemone`) seen since `before`.
#[cfg(not(target_family = "wasm"))]
fn gate_posts(http: &delu_ports::ReplayHttp, before: usize) -> usize {
    http.seen()
        .iter()
        .skip(before)
        .filter(|r| r.url.contains("/systemone"))
        .count()
}

/// Advance the test clock one second at a time, parking between steps.
#[cfg(not(target_family = "wasm"))]
fn pump_seconds(cx: &mut VisualTestContext, secs: u64) {
    for _ in 0..secs {
        cx.run_until_parked();
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(1));
    }
    cx.run_until_parked();
}

/// Check me (manual: no gate) and wait until its run lands. Returns the mock count.
#[cfg(not(target_family = "wasm"))]
fn check_me_and_wait(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    mock: &std::sync::Arc<delu_ai::MockLlm>,
) -> usize {
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    for _ in 0..80 {
        cx.run_until_parked();
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(100));
        if ws.read_with(cx, |w, _| !w.reader.reading()) {
            break;
        }
    }
    cx.run_until_parked();
    mock.calls()
}

/// Moves the editor caret into the heading without touching the reader's
/// caret bookkeeping, so the caret observer reports leaving the paragraph
/// (the settle trigger `leaving_a_paragraph_reads_it_once` uses).
#[cfg(not(target_family = "wasm"))]
fn move_caret_to_heading(ws: &Entity<Workspace>, cx: &mut VisualTestContext) {
    ws.update(cx, |w, cx| {
        let ed = w.editor.clone().expect("editor");
        ed.update(cx, |e, cx| {
            let mut heading = None;
            e.core.doc.for_each_block(|b| {
                if b.text.text == "Parking" {
                    heading = Some(b.id);
                }
            });
            e.core.sel = delu_doc::editor::core::Selection::caret(
                delu_doc::editor::core::Pos::new(heading.expect("the heading"), 0),
            );
            cx.notify();
        });
    });
}

#[cfg(not(target_family = "wasm"))]
fn card_ids(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<String> {
    ws.read_with(cx, |w, _| {
        w.reader.cards.iter().map(|c| c.id.clone()).collect()
    })
}

#[cfg(not(target_family = "wasm"))]
const LONG_A: &str = "Everyone always agrees that the rent carries the bill for every cafe on the street and nobody checks the numbers at all here today now. Nobody ever rides the bus by choice and transit agencies always waste money on empty routes in every city without fail here always now again.";

#[cfg(not(target_family = "wasm"))]
const LONG_B: &str = "Everyone always says the corner garage raises every price each month and nobody posts the hourly rate in writing anywhere today in town here now. Nobody ever checks the council minutes before voting on the new parking minimums for the station district again now every single year in this town.";

#[cfg(not(target_family = "wasm"))]
const LONG_A_S1: &str = "Everyone always agrees that the rent carries the bill for every cafe on the street and nobody checks the numbers at all here today now.";

/// The mirror's copy of the open note.
#[cfg(not(target_family = "wasm"))]
fn mirror_text(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> String {
    ws.read_with(cx, |w, _| {
        let path = w.reader.path.as_deref().expect("a note is open");
        let bridge = w.reader.bridge.as_ref().expect("bridge");
        bridge.note_text(path).expect("the mirror holds the note")
    })
}

/// Moves the editor caret to the start of the block holding `needle`, as an arrow key would.
#[cfg(not(target_family = "wasm"))]
fn move_caret_to(ws: &Entity<Workspace>, cx: &mut VisualTestContext, needle: &str) {
    use delu_doc::editor::core::{Pos, Selection};
    let id = block_with_text(ws, cx, needle);
    ws.update(cx, |w, cx| {
        let ed = w.editor.clone().expect("editor");
        ed.update(cx, |e, cx| {
            e.core.sel = Selection::caret(Pos::new(id, 0));
            cx.notify();
        });
    });
    cx.run_until_parked();
}

/// The caret leaving an edited paragraph does not sync in that frame: the sync comes with the
/// typing pause, which typing on does not put off, and the paragraph left is then read once.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn a_paragraph_left_waits_for_the_typing_pause(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    let text = format!("# Parking\n\n{LONG_A}\n\n{LONG_B}\n");
    let (ws, cx) = open_with_text(cx, &text);
    let (mock, _http) = auto_read_ready_remote(&ws, cx, (1360., 900.));
    assert_eq!(check_me_and_wait(&ws, cx, &mock), 1, "setup read both");
    let calls_before = mock.calls();
    put_caret_at_offset(&ws, cx, "Everyone always agrees", "Everyone always agrees");
    cx.simulate_input(" loudly, and every mayor says nobody will ever pay the bill for it,");
    cx.run_until_parked();
    move_caret_to(&ws, cx, "Everyone always says");
    assert!(
        !mirror_text(&ws, cx).contains("loudly"),
        "the move did no sync"
    );
    let step = |cx: &mut VisualTestContext, ms: u64| {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(ms));
        cx.run_until_parked();
    };
    step(cx, 300);
    assert!(!mirror_text(&ws, cx).contains("loudly"), "not yet paused");
    cx.simulate_input("So ");
    step(cx, 60);
    assert!(
        mirror_text(&ws, cx).contains("loudly"),
        "350 ms after the edit, typing on or not"
    );
    pump_seconds(cx, 3);
    let calls = mock.calls();
    crate::delu_reader::env::set_power_for_test(None);
    assert_eq!(calls, calls_before + 1, "the paragraph left is read once");
}

/// Check me inside the pause gets the text on screen, and the paragraph that waited is left.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn check_me_inside_the_pause_finishes_the_paragraph_left(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    let text = format!("# Parking\n\n{LONG_A}\n\n{LONG_B}\n");
    let (ws, cx) = open_with_text(cx, &text);
    let (_mock, _http) = auto_read_ready_remote(&ws, cx, (1360., 900.));
    put_caret_at_offset(&ws, cx, "Everyone always agrees", "Everyone always agrees");
    cx.simulate_input(" loudly");
    cx.run_until_parked();
    move_caret_to(&ws, cx, "Everyone always says");
    assert!(ws.read_with(cx, |w, _| !w.reader.left_waiting.is_empty()));
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    let mirrored = mirror_text(&ws, cx);
    let waiting = ws.read_with(cx, |w, _| w.reader.left_waiting.len());
    crate::delu_reader::env::set_power_for_test(None);
    assert!(mirrored.contains("agrees loudly"));
    assert_eq!(waiting, 0);
}

/// Another note opened inside the pause drops the waiting sync: the comments catch up when the
/// note is opened again, each on its words.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn comments_stay_on_their_words_across_a_note_switch_inside_the_pause(cx: &mut TestAppContext) {
    let files = [
        (
            "Parking".to_owned(),
            "# Parking\n\nThe first paragraph.\n\nRents rose last year.\n".to_owned(),
        ),
        ("Other".to_owned(), "# Other\n\nElsewhere.\n".to_owned()),
    ];
    let (ws, cx) = open_files(cx, &files);
    // Opens the note of that file name; `open_files` opens whichever is listed first.
    let open = |cx: &mut VisualTestContext, name: &str| {
        cx.update(|window, cx| {
            ws.update(cx, |w, cx| {
                let id = w
                    .entries
                    .iter()
                    .find(|e| e.meta.rel == name)
                    .map(|e| e.id.clone())
                    .expect("the note is listed");
                w.open(&id, window, cx);
            })
        });
        draw(cx, &ws, (1360., 900.));
    };
    open(cx, "Parking.md");
    ws.update(cx, |w, _| {
        let path = w.reader.path.clone().expect("a note is open");
        let bridge = w.reader.bridge.as_mut().expect("bridge");
        bridge
            .annotate_user(
                &path,
                delu_annot::Kind::Comment,
                "Rents rose",
                "",
                " last year.",
                "c",
            )
            .expect("the comment");
    });
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| {
            let ed = w.editor.clone().expect("editor");
            window.focus(&ed.read(cx).focus.clone(), cx);
        })
    });
    put_caret_at_offset(&ws, cx, "The first paragraph", "The first");
    cx.simulate_input(" and longest");
    cx.run_until_parked();
    move_caret_to(&ws, cx, "Rents rose");
    assert!(
        !mirror_text(&ws, cx).contains("and longest"),
        "the sync is still waiting as the note is left"
    );
    open(cx, "Other.md");
    open(cx, "Parking.md");
    pump_seconds(cx, 2);
    assert!(mirror_text(&ws, cx).contains("and longest"));
    let quoted = ws.read_with(cx, |w, _| {
        let path = w.reader.path.clone().expect("a note is open");
        let bridge = w.reader.bridge.as_ref().expect("bridge");
        let text = bridge.note_text(&path).expect("the mirror holds the note");
        let chars: Vec<char> = text.chars().collect();
        bridge
            .annotations(&path)
            .iter()
            .map(|a| {
                chars[a.anchor.start..a.anchor.end]
                    .iter()
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
    });
    assert_eq!(quoted, ["Rents rose"]);
}

#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn pure_split_of_a_read_paragraph_makes_no_gate_or_read_call(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    let text = format!("# Parking\n\n{LONG_A}\n");
    let (ws, cx) = open_with_text(cx, &text);
    let (mock, http) = auto_read_ready_remote(&ws, cx, (1360., 900.));
    assert_eq!(
        check_me_and_wait(&ws, cx, &mock),
        1,
        "setup: Check me read it"
    );
    let cards_before = card_ids(&ws, cx);
    assert!(!cards_before.is_empty(), "setup made a card");
    let (calls_before, http_before) = (mock.calls(), http.seen().len());
    select_words(&ws, cx, "the rent carries the bill");
    cx.simulate_input("the rent carries the bill");
    cx.simulate_keystrokes("enter");
    pump_seconds(cx, 35);
    let (calls, gates, cards, read_to, detached) = (
        mock.calls(),
        gate_posts(&http, http_before),
        card_ids(&ws, cx),
        ws.read_with(cx, |w, _| w.reader.read_to),
        ws.read_with(cx, |w, _| w.reader.detached.len()),
    );
    crate::delu_reader::env::set_power_for_test(None);
    assert_eq!(calls, calls_before, "the split read nothing");
    assert_eq!(gates, 0, "the split asked no decision gate");
    assert_eq!(cards, cards_before, "no card dropped");
    assert_eq!(detached, 0);
    assert_eq!(read_to, Some(2), "the frontier renumbered with the split");
}

/// ⌘N from a note with live Delu annotations: the new note (titled, Enter
/// pressed, saves and mirror syncs pumped) shows an empty panel — never the
/// previous note's annotations as Detached — and the previous note's sidecar
/// is untouched, so coming back finds everything attached.
#[gpui::test]
fn cmd_n_new_note_shows_no_detached_from_the_open_note(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(
        cx,
        include_str!(
            "../../../../../platforms/web/delu-library/Essays/Stop making cities build parking.md"
        ),
    );
    draw(cx, &ws, (1360., 900.));
    let (a_id, a_path) = ws.read_with(cx, |w, _| {
        (
            w.current.clone().expect("note A open"),
            w.reader.path.clone().expect("reader on A"),
        )
    });
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    // Let the check get properly out, then switch notes while it is still
    // running: a late result for A must never touch B's panel.
    for _ in 0..3 {
        cx.run_until_parked();
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(100));
    }
    assert!(
        ws.read_with(cx, |w, _| w.reader.reading()),
        "setup: A's check is still running when ⌘N lands"
    );
    // The real path: ⌘N, type a title, Enter.
    cx.simulate_keystrokes("cmd-n");
    cx.run_until_parked();
    draw(cx, &ws, (1360., 900.));
    cx.simulate_keystrokes("f r e s h");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    for _ in 0..8 {
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(2));
        cx.run_until_parked();
    }
    draw(cx, &ws, (1360., 900.));
    let (b_id, b_path, detached, cards, a_states) = ws.read_with(cx, |w, _| {
        let a_states: Vec<String> = w
            .reader
            .bridge
            .as_ref()
            .map(|b| {
                b.annotations(&a_path)
                    .iter()
                    .map(|a| format!("{:?}", a.state))
                    .collect()
            })
            .unwrap_or_default();
        (
            w.current.clone(),
            w.reader.path.clone(),
            w.reader.detached.len(),
            w.reader.cards.len(),
            a_states,
        )
    });
    assert_ne!(b_id.as_deref(), Some(a_id.as_str()), "⌘N opened a new note");
    assert_eq!(
        detached, 0,
        "a new note shows no Detached list from the note before it \
         (reader path {b_path:?}, A path {a_path:?}, A states {a_states:?})"
    );
    assert_eq!(cards, 0, "the new note's panel is empty");
    assert!(
        a_states.len() >= 2,
        "A's late check landed its annotations: {a_states:?}"
    );
    assert!(
        a_states.iter().all(|s| s == "Open"),
        "A's annotations were never detached in its sidecar: {a_states:?}"
    );
    // Back on A: everything attached again.
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| w.open(&a_id, window, cx));
    });
    cx.run_until_parked();
    draw(cx, &ws, (1360., 900.));
    let (cards, detached) =
        ws.read_with(cx, |w, _| (w.reader.cards.len(), w.reader.detached.len()));
    assert!(cards >= 2, "back on A its cards are back ({cards})");
    assert_eq!(detached, 0, "and none of them detached");
}

/// The same swap, through a folder page: A has a genuinely detached note
/// (its words deleted in A itself, so Detached belongs there). Leaving A for
/// the folder page must swap the panel state out with the note; coming back
/// finds the detached note still listed, in A.
#[gpui::test]
fn leaving_a_note_for_its_folder_page_clears_its_detached_list(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(
        cx,
        include_str!(
            "../../../../../platforms/web/delu-library/Essays/Stop making cities build parking.md"
        ),
    );
    draw(cx, &ws, (1360., 900.));
    let a_id = ws.read_with(cx, |w, _| w.current.clone().expect("note A open"));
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
    // Delete the quoted words in A itself: the card whose quote goes is
    // detached, legitimately, in A.
    let quote = ws.read_with(cx, |w, _| {
        w.reader
            .cards
            .first()
            .map(|c| c.quote.clone())
            .expect("a card to detach")
    });
    select_words(&ws, cx, &quote);
    cx.simulate_input("gone");
    for _ in 0..8 {
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(2));
        cx.run_until_parked();
    }
    draw(cx, &ws, (1360., 900.));
    assert!(
        ws.read_with(cx, |w, _| !w.reader.detached.is_empty()),
        "setup: deleting the words in A lists the note as Detached in A"
    );
    // Leaving A for a folder page swaps the panel state out with the note.
    let folder = ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .find(|e| e.meta.folder.is_some())
            .map(|e| e.id.clone())
            .expect("the library has a folder page")
    });
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| w.open_folder(&w.store.key(&folder), window, cx));
    });
    cx.run_until_parked();
    let (detached, cards) =
        ws.read_with(cx, |w, _| (w.reader.detached.len(), w.reader.cards.len()));
    assert_eq!(
        detached, 0,
        "no Detached list survives leaving the note that owns it"
    );
    assert_eq!(cards, 0, "no cards survive either");
    // Back on A the detached note is listed again, in A where it belongs.
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| w.open(&a_id, window, cx));
    });
    cx.run_until_parked();
    draw(cx, &ws, (1360., 900.));
    assert!(
        ws.read_with(cx, |w, _| !w.reader.detached.is_empty()),
        "back on A the detached note is still listed there"
    );
}

/// A detached note is reached from the keyboard the way a card is: Alt+]
/// picks it (the margin takes the keys), R re-attaches it to the words now
/// selected in the note, and D deletes it — the letters the margin
/// already answers to, no new chord.
#[gpui::test]
fn a_detached_note_reattaches_and_deletes_from_the_keyboard(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(
        cx,
        include_str!(
            "../../../../../platforms/web/delu-library/Essays/Stop making cities build parking.md"
        ),
    );
    draw(cx, &ws, (1360., 900.));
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
    let quote = ws.read_with(cx, |w, _| {
        w.reader
            .cards
            .first()
            .map(|c| c.quote.clone())
            .expect("a card to detach")
    });
    let detach = |ws: &Entity<Workspace>, cx: &mut VisualTestContext, words: &str| {
        select_words(ws, cx, words);
        cx.simulate_input("gone");
        for _ in 0..8 {
            cx.executor()
                .advance_clock(std::time::Duration::from_secs(2));
            cx.run_until_parked();
        }
        draw(cx, ws, (1360., 900.));
    };
    detach(&ws, cx, &quote);
    assert!(
        ws.read_with(cx, |w, _| !w.reader.detached.is_empty()),
        "setup: the note is detached"
    );
    // Step to the detached note with Alt+], select new words there, press R.
    // Alt+] walks the live cards first; the detached note is last in the
    // cycle, so step until it is picked. (Selecting after stepping: the
    // stepping scrolls to each card's block, which would lose the words.)
    let detached_id = ws.read_with(cx, |w, _| w.reader.detached.first().map(|d| d.id.clone()));
    for _ in 0..12 {
        cx.simulate_keystrokes("alt-]");
        draw(cx, &ws, (1360., 900.));
        if ws.read_with(cx, |w, _| w.reader.selected.clone()) == detached_id {
            break;
        }
    }
    assert_eq!(
        ws.read_with(cx, |w, _| w.reader.selected.clone()),
        detached_id,
        "Alt+] picks the detached note as it picks a card"
    );
    select_words(&ws, cx, "parking spaces");
    cx.simulate_keystrokes("r");
    for _ in 0..8 {
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(2));
        cx.run_until_parked();
    }
    draw(cx, &ws, (1360., 900.));
    assert!(
        ws.read_with(cx, |w, _| w.reader.detached.is_empty()),
        "R re-attached it to the selection: nothing detached remains"
    );
    // Detach it again (its words are now the ones it was re-attached to),
    // step to it, and D deletes it from the keyboard.
    ws.update_in(cx, |w, window, cx| {
        let f = w.editor.as_ref().expect("the note").read(cx).focus.clone();
        window.focus(&f, cx);
    });
    detach(&ws, cx, "parking spaces");
    assert!(
        ws.read_with(cx, |w, _| !w.reader.detached.is_empty()),
        "setup again: detached"
    );
    let detached_id = ws.read_with(cx, |w, _| w.reader.detached.first().map(|d| d.id.clone()));
    for _ in 0..12 {
        cx.simulate_keystrokes("alt-]");
        draw(cx, &ws, (1360., 900.));
        if ws.read_with(cx, |w, _| w.reader.selected.clone()) == detached_id {
            break;
        }
    }
    assert_eq!(
        ws.read_with(cx, |w, _| w.reader.selected.clone()),
        detached_id,
        "Alt+] picks the detached note again"
    );
    cx.simulate_keystrokes("d");
    for _ in 0..8 {
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(2));
        cx.run_until_parked();
    }
    draw(cx, &ws, (1360., 900.));
    assert!(
        ws.read_with(cx, |w, _| w.reader.detached.is_empty()),
        "D deleted it: nothing detached remains"
    );
}

/// Nothing a person typed is lost by leaving a note: a half-typed own
/// comment (⌘⇧K, words in the field, no Enter) is kept in its own note
/// when ⌘N switches away, and a fresh comment left empty is removed
/// again, leaving no empty annotation behind.
#[gpui::test]
fn a_half_typed_own_comment_survives_cmd_n_as_a_draft_and_an_empty_one_is_kept_nowhere(
    cx: &mut TestAppContext,
) {
    let (ws, cx) = open_with_text(
        cx,
        "# Parking\n\nCities copy the same parking quota from each other and from the ferry town.\n",
    );
    draw(cx, &ws, (1440., 900.));
    let a_id = ws.read_with(cx, |w, _| w.current.clone().expect("note A open"));
    let a_path = ws.read_with(cx, |w, _| w.reader.path.clone().expect("reader on A"));
    let own_body = |ws: &gpui::Entity<Workspace>, cx: &mut gpui::VisualTestContext| {
        ws.read_with(cx, |w, _| {
            w.reader
                .bridge
                .as_ref()
                .map(|b| {
                    b.annotations(&a_path)
                        .iter()
                        .filter(|a| a.kind == delu_annot::Kind::Comment)
                        .map(|a| a.body.clone())
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default()
        })
    };
    // A fresh own comment on the selection, half typed, no Enter.
    select_words(&ws, cx, "parking quota");
    cx.simulate_keystrokes("cmd-shift-k");
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    assert!(
        ws.read_with(cx, |w, _| w.reader.editing.is_some()),
        "setup: the note field is open"
    );
    ws.update(cx, |w, cx| {
        w.reader
            .note_field
            .update(cx, |f, cx| f.set_text("half typed words", cx));
    });
    // ⌘N away and back: the words are in A's sidecar.
    cx.simulate_keystrokes("cmd-n");
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| w.open(&a_id, window, cx));
    });
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    assert!(
        own_body(&ws, cx).is_empty(),
        "no comment is made without Done"
    );
    assert_eq!(
        drafted(&ws, cx),
        vec!["half typed words".to_owned()],
        "the half-typed comment was kept as its draft, in its own note"
    );
    assert_eq!(
        ws.read_with(cx, |w, _| w
            .reader
            .cards
            .iter()
            .filter(|c| c.is_draft())
            .count()),
        1,
        "and its card is back in the margin"
    );
    // A fresh comment left empty (no Enter, switch away): removed, no orphan.
    select_words(&ws, cx, "ferry town");
    cx.simulate_keystrokes("cmd-shift-k");
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    assert!(
        ws.read_with(cx, |w, _| w.reader.editing.is_some()),
        "setup: a second fresh note is open, still empty"
    );
    cx.simulate_keystrokes("cmd-n");
    cx.run_until_parked();
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| w.open(&a_id, window, cx));
    });
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    assert!(own_body(&ws, cx).is_empty());
    assert_eq!(
        drafted(&ws, cx),
        vec!["half typed words".to_owned()],
        "the empty fresh comment left nothing behind"
    );
}

/// A comment that cannot be saved (its sidecar file is read-only) is
/// blocked by its own dialog at a flush, not the note's: it says the
/// comment could not be saved and the note text is not affected, and
/// leaving without it drops the comment and lets the flush proceed.
#[cfg(unix)]
#[gpui::test]
fn a_comment_that_cannot_be_saved_gets_its_own_dialog(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(
        cx,
        "# Parking\n\nCities copy the same parking quota from each other and from the ferry town.\n",
    );
    draw(cx, &ws, (1440., 900.));
    reopen_own_comment(&ws, cx, "parking quota");
    assert!(
        ws.read_with(cx, |w, _| w.reader.editing.is_some()),
        "setup: the note field is open"
    );
    ws.update(cx, |w, cx| {
        w.reader
            .note_field
            .update(cx, |f, cx| f.set_text("words that will not save", cx));
    });
    // The sidecar file goes read-only: appending the comment must fail,
    // while the note file itself stays writable.
    let id = ws.read_with(cx, |w, _| w.current.clone().expect("the note is open"));
    let root = ws
        .read_with(cx, |w, _| {
            w.store.file_path(&w.store.key(&id)).expect("the note file")
        })
        .parent()
        .expect("the library folder")
        .to_path_buf();
    fn jsonl_files(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        if let Ok(entries) = std::fs::read_dir(dir) {
            for e in entries.flatten() {
                let p = e.path();
                if p.is_dir() {
                    jsonl_files(&p, out);
                } else if p.extension().is_some_and(|x| x == "jsonl") {
                    out.push(p);
                }
            }
        }
    }
    let mut sidecars = Vec::new();
    jsonl_files(&root, &mut sidecars);
    assert!(!sidecars.is_empty(), "setup: the sidecar file exists");
    let mut guard = PermGuard::new();
    for f in &sidecars {
        guard.freeze(f, 0o444);
    }
    // A flush that must not lose the comment (the quit/switch path): it is
    // blocked, on the comment's own dialog.
    ws.update(cx, |w, cx| {
        w.save_before(cx, |_, _, _| {});
    });
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    ws.read_with(cx, |w, cx| {
        assert!(
            matches!(w.confirm, Some(crate::app::Confirm::CommentSaveFailed)),
            "the comment's own dialog, not the note's: {:?}",
            w.confirm
        );
        assert!(
            w.reader.comment_failed.is_some(),
            "the failure is recorded with its reason"
        );
        assert!(
            w.reader.editing.is_some(),
            "the half-written comment stays open"
        );
        assert_eq!(
            w.reader.note_field.read(cx).text,
            "words that will not save",
            "its words are still in the field"
        );
    });
    // Leave without it: the comment goes, the flush proceeds, no dialog.
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| {
            w.confirm = None;
            w.resolve_comment_failed(false, window, cx);
        });
    });
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    ws.read_with(cx, |w, cx| {
        assert!(w.confirm.is_none(), "no dialog remains");
        assert!(w.reader.comment_failed.is_none(), "the failure is cleared");
        assert!(w.reader.editing.is_none(), "the comment is gone");
        assert_eq!(
            w.reader.note_field.read(cx).text,
            "",
            "its words went with it"
        );
    });
}

/// Return in the note field saves the comment and nothing else: the text
/// tail and the held repeat of the same press must not reach the note, and
/// the note gets a plain caret at the end of the commented words.
#[gpui::test]
fn return_in_the_note_field_never_reaches_the_note(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(
        cx,
        "# Parking\n\nCities copy the same parking quota from each other and from the ferry town.\n",
    );
    draw(cx, &ws, (1440., 900.));
    let a_path = ws.read_with(cx, |w, _| w.reader.path.clone().expect("reader path"));
    select_words(&ws, cx, "parking quota");
    cx.simulate_keystrokes("cmd-shift-k");
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    assert!(
        ws.read_with(cx, |w, _| w.reader.editing.is_some()),
        "setup: the note field is open"
    );
    cx.simulate_input("a kind word");
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        ws.read_with(cx, |w, cx| w.reader.note_field.read(cx).text.clone()),
        "a kind word",
        "setup: the words typed into the field"
    );
    let (plain0, gen0, bytes0) = note_snapshot(&ws, cx);
    let (block, _) = text_block(&ws, cx);
    let block_text = body_text(&ws, cx, block);
    let block_end = block_text.find("parking quota").expect("the words") + "parking quota".len();
    full_return_press(&ws, cx, (1440., 900.));
    let editor_focused = cx.update(|window, cx| {
        ws.read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note is open")
                .read(cx)
                .focus
                .is_focused(window)
        })
    });
    assert!(editor_focused, "the keys are back in the note");
    ws.read_with(cx, |w, cx| {
        assert!(
            w.reader.editing.is_none(),
            "the comment saved and its field closed"
        );
        let bodies: Vec<String> = w
            .reader
            .bridge
            .as_ref()
            .expect("the bridge")
            .annotations(&a_path)
            .iter()
            .filter(|a| a.kind == delu_annot::Kind::Comment)
            .map(|a| a.body.clone())
            .collect();
        assert_eq!(bodies, vec!["a kind word".to_owned()], "the comment saved");
        let ed = w.editor.as_ref().expect("the note is open").read(cx);
        assert_eq!(
            ed.core.sel.anchor, ed.core.sel.head,
            "a plain caret, not the commented words still selected"
        );
        assert_eq!(
            ed.core.sel.head.block, block,
            "the caret is in the paragraph"
        );
        assert_eq!(
            ed.core.sel.head.offset, block_end,
            "the caret sits at the end of the commented words"
        );
    });
    let (plain1, gen1, bytes1) = note_snapshot(&ws, cx);
    assert_eq!(plain1, plain0, "the note text is unchanged by the press");
    assert_eq!(gen1, gen0, "no edit step reached the note");
    assert_eq!(
        without_id_block(&bytes1),
        without_id_block(&bytes0),
        "the note file is byte for byte the same (the first comment adds its id block)"
    );
}

/// A comment that cannot be saved: Return keeps the words, the field and
/// the keys in the field; a second Return (the folder writable again)
/// saves. Neither press touches the note.
#[cfg(unix)]
#[gpui::test]
fn return_with_an_unsavable_comment_keeps_the_keys_and_retries(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(
        cx,
        "# Parking\n\nCities copy the same parking quota from each other and from the ferry town.\n",
    );
    draw(cx, &ws, (1440., 900.));
    let a_path = ws.read_with(cx, |w, _| w.reader.path.clone().expect("reader path"));
    reopen_own_comment(&ws, cx, "parking quota");
    ws.update(cx, |w, cx| {
        w.reader
            .note_field
            .update(cx, |f, cx| f.set_text("words that will not save", cx));
    });
    draw(cx, &ws, (1440., 900.));
    let mut frozen = sidecar_frozen(&ws, cx);
    let (plain0, gen0, bytes0) = note_snapshot(&ws, cx);
    full_return_press(&ws, cx, (1440., 900.));
    let field_focused = cx.update(|window, cx| {
        ws.read_with(cx, |w, cx| w.reader.note_field.read(cx).is_focused(window))
    });
    assert!(
        field_focused,
        "the keys stayed in the field, not back in the note"
    );
    ws.read_with(cx, |w, cx| {
        assert!(
            w.reader.editing.is_some(),
            "the field stays open over the failed save"
        );
        assert!(
            w.reader.comment_failed.is_some(),
            "the failure is recorded for the card"
        );
        assert_eq!(
            w.reader.note_field.read(cx).text,
            "words that will not save",
            "its words are still in the field"
        );
    });
    let (plain1, gen1, bytes1) = note_snapshot(&ws, cx);
    assert_eq!(plain1, plain0, "the failed press left the note text alone");
    assert_eq!(gen1, gen0, "the failed press made no edit step");
    assert_eq!(bytes1, bytes0, "the failed press left the file alone");
    assert!(
        !ws.read_with(cx, |w, _| w.reader.troubled()),
        "no failed word or worried face: no read failed"
    );
    assert!(
        cx.debug_bounds("note-save-failed").is_some(),
        "the card carries the retry line"
    );
    // Writable again: Return tries again and saves, still without touching the note.
    frozen.thaw();
    full_return_press(&ws, cx, (1440., 900.));
    ws.read_with(cx, |w, cx| {
        assert!(w.reader.editing.is_none(), "the retry saved and closed");
        assert!(w.reader.comment_failed.is_none(), "the failure is cleared");
        let bodies: Vec<String> = w
            .reader
            .bridge
            .as_ref()
            .expect("the bridge")
            .annotations(&a_path)
            .iter()
            .filter(|a| a.kind == delu_annot::Kind::Comment)
            .map(|a| a.body.clone())
            .collect();
        assert_eq!(
            bodies,
            vec!["words that will not save".to_owned()],
            "the retry saved the words"
        );
        let ed = w.editor.as_ref().expect("the note is open").read(cx);
        assert_eq!(
            ed.core.sel.anchor, ed.core.sel.head,
            "a plain caret after the retry"
        );
    });
    assert!(
        cx.debug_bounds("note-save-failed").is_none(),
        "success says nothing: the line is gone"
    );
    let (plain2, gen2, bytes2) = note_snapshot(&ws, cx);
    assert_eq!(plain2, plain0, "the retry left the note text alone");
    assert_eq!(gen2, gen0, "the retry made no edit step");
    assert_eq!(bytes2, bytes0, "the retry left the file alone");
}

/// A Return press as the platform delivers it (see `held_key_press`).
fn enter_keystroke() -> gpui::Keystroke {
    gpui::Keystroke {
        modifiers: gpui::Modifiers::default(),
        key: "enter".into(),
        key_char: Some("\n".into()),
    }
}

fn first_text_block(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> delu_doc::model::BlockId {
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note is open").read(cx);
        let mut found = None;
        e.core.doc.for_each_block(|b| {
            if found.is_none() && b.kind.has_text() && !b.text.text.is_empty() {
                found = Some(b.id);
            }
        });
        found.expect("a text block")
    })
}

fn set_caret(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    block: delu_doc::model::BlockId,
    offset: usize,
) {
    ws.update_in(cx, |w, window, cx| {
        let ed = w.editor.clone().expect("the note is open");
        window.focus(&ed.read(cx).focus.clone(), cx);
        ed.update(cx, |e, cx| {
            e.core.sel =
                crate::editor::core::Selection::caret(crate::editor::core::Pos::new(block, offset));
            cx.notify();
        });
    });
    cx.run_until_parked();
    draw(cx, ws, (1440., 900.));
}

/// B1 probe: hold Return after the slash pick. The fresh press picks the
/// item and closes the menu; the held repeats are that press's own, not
/// the note's — exactly one edit step and no split paragraph. Held Down
/// first proves the menu's own arrows keep stepping (repeatable).
#[gpui::test]
fn held_return_after_a_slash_pick_never_reaches_the_note(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, "Alpha beta gamma.\n");
    draw(cx, &ws, (1440., 900.));
    let b = first_text_block(&ws, cx);
    set_caret(&ws, cx, b, 0);
    cx.simulate_input("/");
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    assert!(
        ws.read_with(cx, |w, cx| w
            .editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .slash
            .is_some()),
        "setup: the slash menu is open"
    );
    // Holding Down steps the menu (fresh + three repeats = four steps).
    held_key_press(
        &ws,
        cx,
        (1440., 900.),
        gpui::Keystroke {
            modifiers: gpui::Modifiers::default(),
            key: "down".into(),
            key_char: None,
        },
        3,
        true,
    );
    let selected = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .slash
            .as_ref()
            .map(|s| s.selected)
    });
    assert_eq!(selected, Some(4), "the held Down kept stepping the menu");
    let (plain0, gen0, _) = note_snapshot(&ws, cx);
    held_key_press(&ws, cx, (1440., 900.), enter_keystroke(), 3, true);
    assert!(
        ws.read_with(cx, |w, cx| w
            .editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .slash
            .is_none()),
        "the pick closed the menu"
    );
    let (plain1, gen1, _) = note_snapshot(&ws, cx);
    assert_eq!(
        plain1.lines().count(),
        plain0.lines().count(),
        "no paragraph was split by a repeat: {plain1:?} vs {plain0:?}"
    );
    assert!(
        gen1 <= gen0 + 2,
        "held repeats added no edit step beyond the pick's own (gen {gen0} -> {gen1})"
    );
    ws.read_with(cx, |w, _| {
        assert!(
            w.shell.check_at.get().is_none(),
            "no check started from the held Return"
        )
    });
}

/// B2 probe: ⌘Return in a field over a code block. The fresh press is the
/// field's (nothing happens); the held repeats must never become the
/// window's ⌘Return behind it (Check me) nor insert lines in the code.
#[gpui::test]
fn held_cmd_return_in_the_find_field_never_starts_check_me(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, "# Code\n\n```rust\nfn main() {}\n```\n");
    draw(cx, &ws, (1440., 900.));
    ws.update_in(cx, |w, window, cx| w.find_in_doc(false, window, cx));
    draw(cx, &ws, (1440., 900.));
    cx.simulate_input("main");
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    let (plain0, gen0, bytes0) = note_snapshot(&ws, cx);
    held_key_press(
        &ws,
        cx,
        (1440., 900.),
        gpui::Keystroke {
            modifiers: gpui::Modifiers {
                platform: true,
                ..Default::default()
            },
            key: "enter".into(),
            key_char: None,
        },
        3,
        true,
    );
    let (plain1, gen1, bytes1) = note_snapshot(&ws, cx);
    assert_eq!(plain1, plain0, "the held ⌘Return left the code alone");
    assert_eq!(gen1, gen0, "the held ⌘Return made no edit step");
    assert_eq!(bytes1, bytes0, "the file is byte for byte the same");
    ws.read_with(cx, |w, _| {
        assert!(
            w.shell.check_at.get().is_none(),
            "no Check me started from a press that began in a field"
        )
    });
}

/// M1 probe: a physical Return saves the comment but its key-up is lost
/// (the window switch that usually eats it). The window losing
/// activation forgets the press, so the soft keyboard's honest Return
/// afterwards — a bare "\n" commit with no key press — splits the
/// paragraph instead of being swallowed by the stale record.
#[gpui::test]
fn a_soft_return_after_a_lost_key_up_is_not_swallowed(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(
        cx,
        "# Parking\n\nCities copy the same parking quota from each other.\n",
    );
    draw(cx, &ws, (1440., 900.));
    select_words(&ws, cx, "parking quota");
    cx.simulate_keystrokes("cmd-shift-k");
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    cx.simulate_input("a kind word");
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    // The saving Return, held, with its key-up lost.
    held_key_press(&ws, cx, (1440., 900.), enter_keystroke(), 2, false);
    ws.read_with(cx, |w, _| {
        assert!(
            w.reader.editing.is_none(),
            "setup: the comment saved and its field closed"
        )
    });
    draw(cx, &ws, (1440., 900.));
    // The window loses activation (the lost key-up's usual cause); the
    // note then takes the keys again as a tap there would give them.
    ws.update_in(cx, |_, window, _| window.activate_window());
    cx.run_until_parked();
    cx.deactivate_window();
    cx.run_until_parked();
    ws.update_in(cx, |_, window, _| window.activate_window());
    cx.run_until_parked();
    let cleared =
        cx.update(|window, cx| crate::app::press_tail_blocked(cx, window, "enter", false));
    assert!(!cleared, "losing activation forgot the lost press");
    let (b, _) = text_block(&ws, cx);
    let end = body_text(&ws, cx, b).len();
    set_caret(&ws, cx, b, end.saturating_sub(5));
    let (plain0, gen0, _) = note_snapshot(&ws, cx);
    cx.simulate_input("\n");
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    let (plain1, gen1, _) = note_snapshot(&ws, cx);
    assert!(
        gen1 > gen0,
        "the soft Return took effect (no stale record swallowed it)"
    );
    assert_ne!(plain1, plain0, "the paragraph split: {plain1:?}");
}
/// The surfaces table, walked one surface per test (a gpui test has one
/// window; reopening inside one test shows the first note): every surface
/// that can take Return, one held physical press each (down, three
/// repeats, up). A press belongs to the place it began: the note's text
/// and file stay byte for byte the same, no edit step is added beyond the
/// surface's own single application, and no check starts. (Slash has its
/// probe above; reply, edit-own-note, rename, title and search-as-text
/// have their own held-press tests beside these.)
fn check_none(ws: &Entity<Workspace>, cx: &mut VisualTestContext, surface: &str) {
    ws.read_with(cx, |w, _| {
        assert!(
            w.shell.check_at.get().is_none(),
            "{surface}: no check started from the held press"
        )
    });
}

const SURFACE_TEXT: &str = "# Parking\n\nCities copy the same parking quota from each other.\n";
const SURFACE_SIZE: (f32, f32) = (1440., 900.);

#[gpui::test]
fn held_return_in_the_mention_picker_never_reaches_the_note(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, SURFACE_TEXT);
    draw(cx, &ws, SURFACE_SIZE);
    let (block, _) = text_block(&ws, cx);
    let end = body_text(&ws, cx, block).len();
    set_caret(&ws, cx, block, end);
    cx.simulate_input("@");
    cx.run_until_parked();
    draw(cx, &ws, SURFACE_SIZE);
    assert!(
        ws.read_with(cx, |w, cx| w
            .editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .mention
            .is_some()),
        "setup: the mention picker is open"
    );
    let (plain0, gen0, _) = note_snapshot(&ws, cx);
    held_key_press(&ws, cx, SURFACE_SIZE, enter_keystroke(), 3, true);
    let (plain1, gen1, _) = note_snapshot(&ws, cx);
    assert_eq!(gen1, gen0 + 1, "mention: one pick, repeats added no step");
    assert_eq!(
        plain1.lines().count(),
        plain0.lines().count(),
        "mention: no split paragraph"
    );
    check_none(&ws, cx, "mention");
}

#[gpui::test]
fn held_return_in_the_comment_field_never_reaches_the_note_from_any_surface(
    cx: &mut TestAppContext,
) {
    let (ws, cx) = open_with_text(cx, SURFACE_TEXT);
    draw(cx, &ws, SURFACE_SIZE);
    select_words(&ws, cx, "parking quota");
    cx.simulate_keystrokes("cmd-shift-k");
    cx.run_until_parked();
    draw(cx, &ws, SURFACE_SIZE);
    cx.simulate_input("a kind word");
    cx.run_until_parked();
    draw(cx, &ws, SURFACE_SIZE);
    let snap0 = note_snapshot(&ws, cx);
    held_key_press(&ws, cx, SURFACE_SIZE, enter_keystroke(), 3, true);
    ws.read_with(cx, |w, _| {
        assert!(
            w.reader.editing.is_none(),
            "comment: the save closed the field"
        )
    });
    let (plain, steps, bytes) = note_snapshot(&ws, cx);
    assert_eq!(
        (plain, steps, without_id_block(&bytes)),
        (snap0.0, snap0.1, without_id_block(&snap0.2)),
        "comment: note byte for byte (the first comment adds its id block)"
    );
    check_none(&ws, cx, "comment field");
}

#[gpui::test]
fn held_return_in_the_find_field_never_reaches_the_note_from_any_surface(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, SURFACE_TEXT);
    draw(cx, &ws, SURFACE_SIZE);
    ws.update_in(cx, |w, window, cx| w.find_in_doc(false, window, cx));
    draw(cx, &ws, SURFACE_SIZE);
    cx.simulate_input("parking");
    cx.run_until_parked();
    draw(cx, &ws, SURFACE_SIZE);
    let snap0 = note_snapshot(&ws, cx);
    held_key_press(&ws, cx, SURFACE_SIZE, enter_keystroke(), 3, true);
    assert_eq!(note_snapshot(&ws, cx), snap0, "find: note byte for byte");
    check_none(&ws, cx, "find field");
}

#[gpui::test]
fn held_return_in_the_link_popup_never_reaches_the_note_from_any_surface(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, SURFACE_TEXT);
    draw(cx, &ws, SURFACE_SIZE);
    let (block, _) = text_block(&ws, cx);
    let words = body_text(&ws, cx, block);
    let start = words.find("parking quota").expect("the words");
    let range = start..start + "parking quota".len();
    ws.update_in(cx, |w, window, cx| {
        let ed = w.editor.clone().expect("the note is open");
        ed.update(cx, |e, cx| {
            e.open_link_panel(block, range.clone(), false, window, cx)
        });
    });
    draw(cx, &ws, SURFACE_SIZE);
    cx.simulate_input("https://example.com/quota");
    cx.run_until_parked();
    draw(cx, &ws, SURFACE_SIZE);
    let (plain0, gen0, _) = note_snapshot(&ws, cx);
    held_key_press(&ws, cx, SURFACE_SIZE, enter_keystroke(), 3, true);
    let (plain1, gen1, _) = note_snapshot(&ws, cx);
    assert_eq!(gen1, gen0 + 1, "link: one application, repeats no step");
    assert_eq!(plain1, plain0, "link: the words themselves unchanged");
    check_none(&ws, cx, "link popup");
}

#[gpui::test]
fn held_return_in_the_title_never_reaches_the_note_from_any_surface(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, SURFACE_TEXT);
    draw(cx, &ws, SURFACE_SIZE);
    set_caret(&ws, cx, delu_doc::editor::core::TITLE, 7);
    let (plain0, _, bytes0) = note_snapshot(&ws, cx);
    held_key_press(&ws, cx, SURFACE_SIZE, enter_keystroke(), 3, true);
    let (plain1, _, bytes1) = note_snapshot(&ws, cx);
    assert_eq!(plain1, plain0, "title: body text alone");
    assert_eq!(bytes1, bytes0, "title: file byte for byte");
    check_none(&ws, cx, "title");
}

#[gpui::test]
fn held_return_in_the_command_panel_never_reaches_the_note_from_any_surface(
    cx: &mut TestAppContext,
) {
    let (ws, cx) = open_with_text(cx, SURFACE_TEXT);
    draw(cx, &ws, SURFACE_SIZE);
    ws.update_in(cx, |w, window, cx| w.open_search(window, cx));
    draw(cx, &ws, SURFACE_SIZE);
    draw(cx, &ws, SURFACE_SIZE);
    cx.simulate_input("Parking");
    cx.run_until_parked();
    draw(cx, &ws, SURFACE_SIZE);
    let path = ws.read_with(cx, |w, _| {
        w.store
            .file_path(&w.store.key(w.current.as_ref().expect("a note is open")))
            .expect("the note file")
    });
    let bytes0 = std::fs::read(&path).expect("the note file reads");
    held_key_press(&ws, cx, SURFACE_SIZE, enter_keystroke(), 3, true);
    assert!(
        ws.read_with(cx, |w, _| !w.search_open),
        "palette: the fresh press picked and closed"
    );
    assert_eq!(
        std::fs::read(&path).expect("the note file reads"),
        bytes0,
        "palette: the note file byte for byte"
    );
    check_none(&ws, cx, "palette");
}

#[gpui::test]
fn held_return_on_the_consent_sheet_never_reaches_the_note(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    let (ws, cx) = open_with_text(cx, SURFACE_TEXT);
    draw(cx, &ws, SURFACE_SIZE);
    ready_remote(&ws, cx);
    draw(cx, &ws, SURFACE_SIZE);
    ws.update(cx, |_, cx| crate::delu_consent::review(cx));
    draw(cx, &ws, SURFACE_SIZE);
    assert!(consent_open(&ws, cx), "setup: the consent sheet is open");
    let snap0 = note_snapshot(&ws, cx);
    held_key_press(&ws, cx, SURFACE_SIZE, enter_keystroke(), 3, true);
    assert_eq!(note_snapshot(&ws, cx), snap0, "consent: note byte for byte");
    // Return never says yes by itself: the sheet waits for one of its buttons.
    assert!(consent_open(&ws, cx), "consent: the sheet is still up");
    assert!(!crate::settings::prefs().reader.consent_once);
}

#[gpui::test]
fn held_return_on_getting_started_never_reaches_the_note(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, SURFACE_TEXT);
    draw(cx, &ws, SURFACE_SIZE);
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.getting_started_seen = false, cx);
        w.gs_open_at(5, false, cx);
    });
    draw(cx, &ws, SURFACE_SIZE);
    let snap0 = note_snapshot(&ws, cx);
    held_key_press(&ws, cx, SURFACE_SIZE, enter_keystroke(), 3, true);
    assert_eq!(
        note_snapshot(&ws, cx),
        snap0,
        "getting started: note byte for byte"
    );
    assert!(
        crate::settings::prefs().getting_started_seen,
        "getting started: the fresh press finished the flow"
    );
    check_none(&ws, cx, "getting started");
}

#[cfg(unix)]
#[gpui::test]
fn held_return_on_the_save_failed_dialog_never_reaches_the_note(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, SURFACE_TEXT);
    draw(cx, &ws, SURFACE_SIZE);
    reopen_own_comment(&ws, cx, "parking quota");
    ws.update(cx, |w, cx| {
        w.reader
            .note_field
            .update(cx, |f, cx| f.set_text("unsavable words", cx));
    });
    draw(cx, &ws, SURFACE_SIZE);
    let mut frozen = sidecar_frozen(&ws, cx);
    ws.update(cx, |w, cx| w.save_before(cx, |_, _, _| {}));
    cx.run_until_parked();
    draw(cx, &ws, SURFACE_SIZE);
    assert!(
        ws.read_with(cx, |w, _| matches!(
            w.confirm,
            Some(crate::app::Confirm::CommentSaveFailed)
        )),
        "setup: the save-failed dialog is up"
    );
    let snap0 = note_snapshot(&ws, cx);
    held_key_press(&ws, cx, SURFACE_SIZE, enter_keystroke(), 3, true);
    assert_eq!(note_snapshot(&ws, cx), snap0, "dialog: note byte for byte");
    check_none(&ws, cx, "dialog");
    frozen.thaw();
}

fn ctrl_key(key: &str) -> gpui::Keystroke {
    gpui::Keystroke {
        modifiers: gpui::Modifiers {
            control: true,
            ..gpui::Modifiers::none()
        },
        key: key.into(),
        key_char: None,
    }
}

fn alt_key(key: &str) -> gpui::Keystroke {
    gpui::Keystroke {
        modifiers: gpui::Modifiers {
            alt: true,
            ..gpui::Modifiers::none()
        },
        key: key.into(),
        key_char: None,
    }
}

fn cmd_key(key: &str) -> gpui::Keystroke {
    gpui::Keystroke {
        modifiers: gpui::Modifiers {
            platform: true,
            ..gpui::Modifiers::none()
        },
        key: key.into(),
        key_char: None,
    }
}

fn caret_at(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> (delu_doc::model::BlockId, usize) {
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note is open").read(cx);
        (e.core.sel.head.block, e.core.sel.head.offset)
    })
}

/// Held Ctrl+B, F, P, N, H and D (the Emacs chords) keep moving and
/// deleting: the place that applies a key claims the press being handled,
/// whatever key it arrived under, so a held chord repeats like a held
/// arrow. The plain arrows' claims were never in doubt; the chords were.
#[gpui::test]
fn held_emacs_chords_keep_moving_and_deleting(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(
        cx,
        "alpha beta gamma delta\n\nsecond paragraph here\n\nthird paragraph here\n",
    );
    draw(cx, &ws, SURFACE_SIZE);
    let (block, _) = text_block(&ws, cx);
    let press = |ws: &Entity<Workspace>,
                 cx: &mut VisualTestContext,
                 key: gpui::Keystroke,
                 repeats: usize| {
        set_caret(ws, cx, block, 9);
        held_key_press(ws, cx, SURFACE_SIZE, key, repeats, true);
        caret_at(ws, cx)
    };
    for (name, key, forward) in [("Ctrl+B", "b", false), ("Ctrl+F", "f", true)] {
        let one = press(&ws, cx, ctrl_key(key), 0);
        let held = press(&ws, cx, ctrl_key(key), 3);
        if forward {
            assert!(
                held.1 > one.1,
                "{name} held keeps moving right: one {one:?}, held {held:?}"
            );
        } else {
            assert!(
                held.1 < one.1,
                "{name} held keeps moving left: one {one:?}, held {held:?}"
            );
        }
    }
    let one = press(&ws, cx, ctrl_key("n"), 0);
    let held = press(&ws, cx, ctrl_key("n"), 3);
    assert_ne!(
        held.0, one.0,
        "Ctrl+N held keeps moving down: one {one:?}, held {held:?}"
    );
    let last = text_blocks(&ws, cx).last().expect("paragraphs").0;
    let press_up = |ws: &Entity<Workspace>, cx: &mut VisualTestContext, repeats: usize| {
        set_caret(ws, cx, last, 0);
        held_key_press(ws, cx, SURFACE_SIZE, ctrl_key("p"), repeats, true);
        caret_at(ws, cx)
    };
    let one = press_up(&ws, cx, 0);
    let held = press_up(&ws, cx, 3);
    assert_ne!(
        held.0, one.0,
        "Ctrl+P held keeps moving up: one {one:?}, held {held:?}"
    );
    let len = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| {
        body_text(ws, cx, block).chars().count()
    };
    let len0 = len(&ws, cx);
    set_caret(&ws, cx, block, 9);
    held_key_press(&ws, cx, SURFACE_SIZE, ctrl_key("h"), 0, true);
    let one = len(&ws, cx);
    set_caret(&ws, cx, block, 9);
    held_key_press(&ws, cx, SURFACE_SIZE, ctrl_key("h"), 3, true);
    let held = len(&ws, cx);
    assert_eq!(len0 - one, 1, "Ctrl+H once deletes one character");
    assert_eq!(
        one - held,
        4,
        "Ctrl+H held keeps deleting ({one} -> {held})"
    );
    set_caret(&ws, cx, block, 9);
    held_key_press(&ws, cx, SURFACE_SIZE, ctrl_key("d"), 0, true);
    let one = len(&ws, cx);
    set_caret(&ws, cx, block, 9);
    held_key_press(&ws, cx, SURFACE_SIZE, ctrl_key("d"), 3, true);
    let held = len(&ws, cx);
    assert_eq!(
        one - held,
        4,
        "Ctrl+D held keeps deleting forward ({one} -> {held})"
    );
}

/// Held Option and Command arrows: word moves repeat, and the line-edge
/// moves leave the note byte for byte as they were.
#[gpui::test]
fn held_option_and_command_arrows_keep_their_press(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, "alpha beta gamma delta\n\nsecond paragraph here\n");
    draw(cx, &ws, SURFACE_SIZE);
    let (block, block_len) = text_block(&ws, cx);
    let press = |ws: &Entity<Workspace>,
                 cx: &mut VisualTestContext,
                 key: gpui::Keystroke,
                 start: usize,
                 repeats: usize| {
        set_caret(ws, cx, block, start);
        held_key_press(ws, cx, SURFACE_SIZE, key, repeats, true);
        caret_at(ws, cx)
    };
    // Option+arrows are the Mac's word moves. Off macOS the keymap maps them to Ctrl and keeps
    // Alt+arrows as Back and Forward (`shortcuts::pc_binding`), which the test keymap, the
    // Mac-spelled base, does not map: there Alt+Left would run Back.
    if cfg!(target_os = "macos") {
        let one = press(&ws, cx, alt_key("left"), 16, 0);
        let held = press(&ws, cx, alt_key("left"), 16, 2);
        assert!(
            held.1 < one.1,
            "Option+Left held keeps moving by words: one {one:?}, held {held:?}"
        );
        let one = press(&ws, cx, alt_key("right"), 0, 0);
        let held = press(&ws, cx, alt_key("right"), 0, 2);
        assert!(
            held.1 > one.1,
            "Option+Right held keeps moving by words: one {one:?}, held {held:?}"
        );
    }
    let snap0 = note_snapshot(&ws, cx);
    set_caret(&ws, cx, block, 16);
    held_key_press(&ws, cx, SURFACE_SIZE, cmd_key("left"), 3, true);
    assert_eq!(
        caret_at(&ws, cx),
        (block, 0),
        "⌘← held ends at the line start"
    );
    held_key_press(&ws, cx, SURFACE_SIZE, cmd_key("right"), 3, true);
    assert_eq!(
        caret_at(&ws, cx),
        (block, block_len),
        "⌘→ held ends at the line end"
    );
    assert_eq!(
        note_snapshot(&ws, cx),
        snap0,
        "the Command arrows left the note byte for byte"
    );
}

#[gpui::test]
fn held_keys_in_the_add_menu_never_reach_the_note(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, SURFACE_TEXT);
    draw(cx, &ws, SURFACE_SIZE);
    let block = first_text_block(&ws, cx);
    set_caret(&ws, cx, block, 0);
    ws.update(cx, |w, cx| {
        let ed = w.editor.clone().expect("the note is open");
        ed.update(cx, |e, cx| {
            e.menu = Some(crate::editor::view::Menu::Add { block, selected: 0 });
            cx.notify();
        });
    });
    draw(cx, &ws, SURFACE_SIZE);
    assert!(
        ws.read_with(cx, |w, cx| matches!(
            w.editor.as_ref().expect("the note").read(cx).menu,
            Some(crate::editor::view::Menu::Add { .. })
        )),
        "setup: the add menu is open"
    );
    let snap0 = note_snapshot(&ws, cx);
    held_key_press(
        &ws,
        cx,
        SURFACE_SIZE,
        gpui::Keystroke {
            modifiers: gpui::Modifiers::default(),
            key: "down".into(),
            key_char: None,
        },
        3,
        true,
    );
    let selected = ws.read_with(cx, |w, cx| {
        match w.editor.as_ref().expect("the note").read(cx).menu {
            Some(crate::editor::view::Menu::Add { selected, .. }) => Some(selected),
            _ => None,
        }
    });
    assert_eq!(selected, Some(4), "menu: held Down kept stepping the menu");
    assert_eq!(
        note_snapshot(&ws, cx),
        snap0,
        "menu: held Down stepped the menu only"
    );
    held_key_press(&ws, cx, SURFACE_SIZE, enter_keystroke(), 3, true);
    assert!(
        ws.read_with(cx, |w, cx| !matches!(
            w.editor.as_ref().expect("the note").read(cx).menu,
            Some(crate::editor::view::Menu::Add { .. })
        )),
        "menu: the fresh press picked and closed it"
    );
    let (plain1, gen1, _) = note_snapshot(&ws, cx);
    assert!(
        plain1.lines().count() <= snap0.0.lines().count() + 1,
        "menu: the pick added at most its one block, repeats added none: {plain1:?}"
    );
    assert!(
        gen1 <= snap0.1 + 2,
        "menu: at most the pick's own edit steps, repeats added none"
    );
    check_none(&ws, cx, "menu");
}

/// Return in the reply field sends the reply once; that press's tail and
/// held repeat must not reach the note (or send twice).
#[gpui::test]
fn return_in_the_reply_field_never_reaches_the_note(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(
        cx,
        include_str!(
            "../../../../../platforms/web/delu-library/Essays/Stop making cities build parking.md"
        ),
    );
    draw(cx, &ws, (1360., 900.));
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
    draw(cx, &ws, (1360., 900.));
    let card_id = ws.read_with(cx, |w, _| {
        w.reader
            .cards
            .iter()
            .find(|c| !c.is_own())
            .map(|c| c.id.clone())
            .expect("a Delu card to reply to")
    });
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| w.reader_begin_reply(&card_id, window, cx));
    });
    draw(cx, &ws, (1360., 900.));
    cx.simulate_input("half an answer");
    cx.run_until_parked();
    draw(cx, &ws, (1360., 900.));
    assert_eq!(
        ws.read_with(cx, |w, cx| w.reader.reply_field.read(cx).text.clone()),
        "half an answer",
        "setup: the words typed into the reply field"
    );
    let (plain0, gen0, _) = note_snapshot(&ws, cx);
    full_return_press(&ws, cx, (1360., 900.));
    for _ in 0..40 {
        cx.run_until_parked();
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(100));
        if ws.read_with(cx, |w, _| !w.reader.reading()) {
            break;
        }
    }
    cx.run_until_parked();
    let (plain1, gen1, bytes1) = note_snapshot(&ws, cx);
    assert_eq!(
        plain1, plain0,
        "the reply's Return left the note text alone"
    );
    assert_eq!(gen1, gen0, "the reply's Return made no edit step");
    // (File bytes are not compared: sending the reply writes the note's
    // delu-id frontmatter line, the person's own action. The text is the
    // byte-for-byte witness here, with the generation.)
    let _ = bytes1;
    assert!(
        ws.read_with(cx, |w, _| !w.reader.drafts.contains_key(&card_id)),
        "the reply sent (its draft is gone)"
    );
    assert_eq!(
        ws.read_with(cx, |w, cx| w.reader.reply_field.read(cx).text.clone()),
        "",
        "the field cleared on send, with no tail left in it"
    );
}

/// After Cancel on the comment's dialog the comment still waits (its
/// words in the field, the failure recorded), but the note itself keeps
/// autosaving: note edits reach the file while proceed-actions stay
/// blocked on the comment.
#[cfg(unix)]
#[gpui::test]
fn after_cancelling_the_comment_dialog_the_note_still_saves(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(
        cx,
        "# Parking\n\nCities copy the same parking quota from each other and from the ferry town.\n",
    );
    draw(cx, &ws, (1440., 900.));
    reopen_own_comment(&ws, cx, "parking quota");
    ws.update(cx, |w, cx| {
        w.reader
            .note_field
            .update(cx, |f, cx| f.set_text("words that will not save", cx));
    });
    let mut frozen = sidecar_frozen(&ws, cx);
    // A flush that must not lose the comment: its own dialog, then Cancel.
    ws.update(cx, |w, cx| {
        w.save_before(cx, |_, _, _| {});
    });
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    assert!(
        ws.read_with(cx, |w, _| matches!(
            w.confirm,
            Some(crate::app::Confirm::CommentSaveFailed)
        )),
        "setup: the comment's dialog is up"
    );
    ws.update(cx, |w, cx| w.dismiss_confirm(cx));
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    ws.read_with(cx, |w, cx| {
        assert!(w.confirm.is_none(), "setup: Cancel closed the dialog");
        assert!(
            w.reader.comment_failed.is_some(),
            "the comment still waits after Cancel"
        );
        assert_eq!(
            w.reader.note_field.read(cx).text,
            "words that will not save",
            "its words stayed in the field"
        );
    });
    let (block, len) = text_block(&ws, cx);
    let note_path = ws.read_with(cx, |w, _| {
        w.store
            .file_path(&w.store.key(&w.current.clone().expect("the note is open")))
            .expect("the note file")
    });
    // Type in the note and let the autosave timer fire.
    select_text(&ws, cx, block, len, len);
    cx.update(|window, cx| {
        let ed = ws.read(cx).editor.clone().expect("the note");
        window.focus(&ed.read(cx).focus.clone(), cx);
    });
    cx.simulate_keystrokes(" appended");
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(2));
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    let on_disk = std::fs::read_to_string(&note_path).expect("read the note file");
    assert!(
        on_disk.contains("appended"),
        "the autosave after Cancel wrote the note: {on_disk:?}"
    );
    // A second edit, saved through flush before its timer could fire: the
    // note write goes through while the comment still blocks proceed.
    cx.simulate_keystrokes(" again");
    draw(cx, &ws, (1440., 900.));
    let flushed = ws.update(cx, |w, cx| w.flush(cx));
    assert!(
        !flushed,
        "flush still refuses to proceed over the waiting comment"
    );
    let on_disk = std::fs::read_to_string(&note_path).expect("read the note file");
    assert!(
        on_disk.contains("again"),
        "flush wrote the note edit anyway: {on_disk:?}"
    );
    ws.read_with(cx, |w, cx| {
        assert!(
            w.reader.comment_failed.is_some(),
            "only the comment is still waiting"
        );
        assert_eq!(
            w.reader.note_field.read(cx).text,
            "words that will not save",
            "and its words are still in the field"
        );
    });
    frozen.thaw();
}

/// A half-typed reply is never sent by itself, but it is kept: switch
/// notes with words in the reply field, come back, open the reply again
/// and the words are there. Sending them clears the draft.
#[gpui::test]
fn a_half_typed_reply_is_kept_as_a_draft_across_a_switch(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(
        cx,
        include_str!(
            "../../../../../platforms/web/delu-library/Essays/Stop making cities build parking.md"
        ),
    );
    draw(cx, &ws, (1360., 900.));
    let a_id = ws.read_with(cx, |w, _| w.current.clone().expect("note A open"));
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
    draw(cx, &ws, (1360., 900.));
    let card_id = ws.read_with(cx, |w, _| {
        w.reader
            .cards
            .iter()
            .find(|c| !c.is_own())
            .map(|c| c.id.clone())
            .expect("a Delu card to reply to")
    });
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| w.reader_begin_reply(&card_id, window, cx));
    });
    ws.update(cx, |w, cx| {
        w.reader
            .reply_field
            .update(cx, |f, cx| f.set_text("half an answer", cx));
    });
    cx.simulate_keystrokes("cmd-n");
    cx.run_until_parked();
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| w.open(&a_id, window, cx));
    });
    cx.run_until_parked();
    draw(cx, &ws, (1360., 900.));
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| w.reader_begin_reply(&card_id, window, cx));
    });
    let shown = ws.read_with(cx, |w, cx| w.reader.reply_field.read(cx).text.to_string());
    assert_eq!(
        shown, "half an answer",
        "the reply field shows its draft again on return"
    );
    // Sending the words (the mock reader answers) clears the draft.
    ws.update(cx, |w, cx| w.reader_submit_reply(cx));
    for _ in 0..40 {
        cx.run_until_parked();
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(100));
        if ws.read_with(cx, |w, _| !w.reader.reading()) {
            break;
        }
    }
    cx.run_until_parked();
    assert!(
        ws.read_with(cx, |w, _| !w.reader.drafts.contains_key(&card_id)),
        "a sent reply leaves no draft behind"
    );
}

/// The owner's shape, pinned: the first note has a genuinely detached
/// annotation (its words deleted in that note), then a non-Markdown note
/// opens (the reader's no-note branch). On main the Detached list
/// survived the switch in reader state; here the panel state belongs to
/// the open note only, and back on the first note the detached note is
/// listed there again with its sidecar unchanged.
#[gpui::test]
fn opening_a_non_markdown_note_shows_no_detached_from_the_open_note(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(
        cx,
        include_str!(
            "../../../../../platforms/web/delu-library/Essays/Stop making cities build parking.md"
        ),
    );
    draw(cx, &ws, (1360., 900.));
    let (a_id, a_path) = ws.read_with(cx, |w, _| {
        (
            w.current.clone().expect("note A open"),
            w.reader.path.clone().expect("reader on A"),
        )
    });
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
    let quote = ws.read_with(cx, |w, _| {
        w.reader
            .cards
            .first()
            .map(|c| c.quote.clone())
            .expect("a card to detach")
    });
    select_words(&ws, cx, &quote);
    cx.simulate_input("gone");
    for _ in 0..8 {
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(2));
        cx.run_until_parked();
    }
    draw(cx, &ws, (1360., 900.));
    assert!(
        ws.read_with(cx, |w, _| !w.reader.detached.is_empty()),
        "setup: A itself has a detached note"
    );
    let a_states = |ws: &gpui::Entity<Workspace>, cx: &mut gpui::VisualTestContext| {
        ws.read_with(cx, |w, _| {
            w.reader
                .bridge
                .as_ref()
                .map(|b| {
                    b.annotations(&a_path)
                        .iter()
                        .map(|a| format!("{:?}", a.state))
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default()
        })
    };
    let before = a_states(&ws, cx);
    // A non-Markdown note (an XML document), opened as from the sidebar:
    // the reader has no mirror for it.
    let b_id = ws.update(cx, |w, _cx| {
        let doc = delu_doc::model::Document::default();
        let id = w
            .store
            .with(None, |s| s.create_from(&doc))
            .expect("the XML note is created");
        w.entries.set(w.store.list());
        id
    });
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| w.open(&b_id, window, cx));
    });
    cx.run_until_parked();
    draw(cx, &ws, (1360., 900.));
    let (detached, cards) =
        ws.read_with(cx, |w, _| (w.reader.detached.len(), w.reader.cards.len()));
    assert_eq!(detached, 0, "no Detached list follows into the XML note");
    assert_eq!(cards, 0, "and no cards");
    assert_eq!(a_states(&ws, cx), before, "A's sidecar is untouched");
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| w.open(&a_id, window, cx));
    });
    cx.run_until_parked();
    draw(cx, &ws, (1360., 900.));
    assert!(
        ws.read_with(cx, |w, _| !w.reader.detached.is_empty()),
        "back on A its detached note is listed there again"
    );
}

#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn pure_split_of_an_unread_paragraph_and_a_seeded_card_paragraph_make_no_calls(
    cx: &mut TestAppContext,
) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    // (a) A never-read paragraph: no engine state, a stored card adds nothing.
    let text = format!("# Parking\n\n{LONG_A}\n\n{LONG_B}\n");
    let (ws, cx) = open_with_text(cx, &text);
    let (mock, http) = auto_read_ready_remote(&ws, cx, (1360., 900.));
    let http_before = http.seen().len();
    select_words(&ws, cx, "the rent carries the bill");
    cx.simulate_input("the rent carries the bill");
    cx.simulate_keystrokes("enter");
    pump_seconds(cx, 35);
    let (calls, gates) = (mock.calls(), gate_posts(&http, http_before));
    crate::delu_reader::env::set_power_for_test(None);
    assert_eq!(calls, 0, "the unread split read nothing");
    assert_eq!(gates, 0);

    // (b) A paragraph holding a stored card, split after the quote sentence:
    // the card stays and nothing runs. (The fresh-session seeded sidecar case
    // is `a_split_of_a_seeded_card_paragraph_makes_no_call` in bridge tests.)
    let text = format!("# Parking\n\n{LONG_A}\n");
    let (ws, cx) = open_with_text(cx, &text);
    let (mock, http) = auto_read_ready_remote(&ws, cx, (1360., 900.));
    assert_eq!(check_me_and_wait(&ws, cx, &mock), 1);
    let cards_before = card_ids(&ws, cx);
    assert!(!cards_before.is_empty(), "setup stored a card");
    let (calls_before, http_before) = (mock.calls(), http.seen().len());
    select_words(&ws, cx, "numbers at all here today now");
    cx.simulate_input("numbers at all here today now");
    cx.simulate_keystrokes("enter");
    pump_seconds(cx, 35);
    let (calls, gates, cards, detached, states_open) = (
        mock.calls(),
        gate_posts(&http, http_before),
        card_ids(&ws, cx),
        ws.read_with(cx, |w, _| w.reader.detached.len()),
        ws.read_with(cx, |w, _| {
            w.reader
                .cards
                .iter()
                .all(|c| c.state == delu_annot::State::Open)
        }),
    );
    crate::delu_reader::env::set_power_for_test(None);
    assert_eq!(calls, calls_before);
    assert_eq!(gates, 0);
    assert_eq!(cards, cards_before, "the seeded card stayed");
    assert!(states_open, "the card is still Open, not Stale");
    assert_eq!(detached, 0);
}

#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn split_inside_a_word_makes_no_gate_or_read_call(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    let text = "# Parking\n\nEveryone always agrees that parking mandates raise the cost of \
         every new apartment building in town and nobody checks the numbers at all here today now.\n";
    let (ws, cx) = open_with_text(cx, text);
    let (mock, http) = auto_read_ready_remote(&ws, cx, (1360., 900.));
    assert_eq!(check_me_and_wait(&ws, cx, &mock), 1);
    let cards_before = card_ids(&ws, cx);
    let (calls_before, http_before) = (mock.calls(), http.seen().len());
    put_caret_at_offset(
        &ws,
        cx,
        "Everyone always agrees",
        "Everyone always agrees that parking man",
    );
    cx.simulate_keystrokes("enter");
    pump_seconds(cx, 35);
    let (calls, gates, cards) = (
        mock.calls(),
        gate_posts(&http, http_before),
        card_ids(&ws, cx),
    );
    crate::delu_reader::env::set_power_for_test(None);
    assert_eq!(calls, calls_before, "man|dates read nothing");
    assert_eq!(gates, 0);
    assert_eq!(cards, cards_before, "no card dropped");
}

#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn typing_in_one_split_half_reads_only_that_half(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    let text = format!("# Parking\n\n{LONG_A}\n");
    let (ws, cx) = open_with_text(cx, &text);
    draw(cx, &ws, (1360., 900.));
    ready_remote_as(&ws, cx, crate::delu_settings::Provider::OpenCodeGo);
    draw(cx, &ws, (1360., 900.));
    let (log, http) = super::check_nav::recording_fake_bridge(&ws, cx);
    crate::delu_reader::env::set_power_for_test(Some((Some(false), Some(false))));
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.reader.consent_once = true, cx);
        w.reader.window_active = true;
    });
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| {
            let ed = w.editor.clone().expect("editor");
            window.focus(&ed.read(cx).focus.clone(), cx);
        })
    });
    // Setup: Check me reads the paragraph (one recorded call, no gate).
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    for _ in 0..80 {
        cx.run_until_parked();
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(100));
        if ws.read_with(cx, |w, _| !w.reader.reading()) {
            break;
        }
    }
    cx.run_until_parked();
    let setup_calls = log.calls().len();
    assert_eq!(setup_calls, 1, "setup read once");
    let http_before = http.seen().len();
    // Type changed words, then split: the typed words sit in the left half.
    select_words(&ws, cx, "numbers at all here today now");
    cx.simulate_input(
        "numbers at all here today now, and every mayor always says nobody will ever pay the bill for it.",
    );
    // Let the mirror sync the typed paragraph, so the split's leave resolves
    // its index (as a real pause before Enter does).
    pump_seconds(cx, 2);
    cx.simulate_keystrokes("enter");
    for _ in 0..30 {
        cx.run_until_parked();
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(100));
    }
    cx.run_until_parked();
    let calls = log.calls();
    let gates = gate_posts(&http, http_before);
    crate::delu_reader::env::set_power_for_test(None);
    assert_eq!(calls.len(), setup_calls + 1, "one read run");
    assert_eq!(
        calls.get(setup_calls).map(|c| c.blocks.len()),
        Some(1),
        "only the typed half was reviewed: {calls:?}"
    );
    assert_eq!(gates, 1, "one decision gate for the typed half");
}

#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn merging_read_paragraphs_makes_no_gate_or_read_call(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    let text = format!("# Parking\n\n{LONG_A}\n\n{LONG_B}\n");
    let (ws, cx) = open_with_text(cx, &text);
    let (mock, http) = auto_read_ready_remote(&ws, cx, (1360., 900.));
    assert_eq!(check_me_and_wait(&ws, cx, &mock), 1, "setup read both");
    let cards_before = card_ids(&ws, cx);
    let (calls_before, http_before) = (mock.calls(), http.seen().len());
    put_caret_at_offset(&ws, cx, "Everyone always says", "");
    cx.simulate_keystrokes("backspace");
    pump_seconds(cx, 35);
    let merged = !open_markdown(&ws, cx).contains("\n\nEveryone always says");
    let (calls, gates, cards, detached) = (
        mock.calls(),
        gate_posts(&http, http_before),
        card_ids(&ws, cx),
        ws.read_with(cx, |w, _| w.reader.detached.len()),
    );
    crate::delu_reader::env::set_power_for_test(None);
    assert!(merged, "backspace merged the paragraphs");
    assert_eq!(calls, calls_before, "the merge read nothing");
    assert_eq!(gates, 0);
    assert_eq!(cards, cards_before, "cards on both paragraphs stayed");
    assert_eq!(detached, 0);
}

#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn merge_then_split_makes_no_gate_or_read_call(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    let text = format!("# Parking\n\n{LONG_A}\n\n{LONG_B}\n");
    let (ws, cx) = open_with_text(cx, &text);
    let (mock, http) = auto_read_ready_remote(&ws, cx, (1360., 900.));
    assert_eq!(check_me_and_wait(&ws, cx, &mock), 1);
    let cards_before = card_ids(&ws, cx);
    let (calls_before, http_before) = (mock.calls(), http.seen().len());
    // Merge, then split at a new boundary.
    put_caret_at_offset(&ws, cx, "Everyone always says", "");
    cx.simulate_keystrokes("backspace");
    pump_seconds(cx, 5);
    put_caret_at_offset(
        &ws,
        cx,
        "Everyone always agrees",
        "Everyone always agrees that the rent",
    );
    cx.simulate_keystrokes("enter");
    pump_seconds(cx, 35);
    // Merge again, then split at the original boundary.
    put_caret_at_offset(&ws, cx, "carries the bill", "");
    cx.simulate_keystrokes("backspace");
    pump_seconds(cx, 5);
    put_caret_at_offset(&ws, cx, "Everyone always agrees", LONG_A_S1);
    cx.simulate_keystrokes("enter");
    pump_seconds(cx, 35);
    let (calls, gates, cards, detached) = (
        mock.calls(),
        gate_posts(&http, http_before),
        card_ids(&ws, cx),
        ws.read_with(cx, |w, _| w.reader.detached.len()),
    );
    crate::delu_reader::env::set_power_for_test(None);
    assert_eq!(calls, calls_before, "merge/split round trips read nothing");
    assert_eq!(gates, 0);
    assert_eq!(cards, cards_before);
    assert_eq!(detached, 0);
}

#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn undo_and_redo_of_a_split_make_no_gate_or_read_call(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    let text = format!("# Parking\n\n{LONG_A}\n");
    let (ws, cx) = open_with_text(cx, &text);
    let (mock, http) = auto_read_ready_remote(&ws, cx, (1360., 900.));
    assert_eq!(check_me_and_wait(&ws, cx, &mock), 1);
    let cards_before = card_ids(&ws, cx);
    let (calls_before, http_before) = (mock.calls(), http.seen().len());
    select_words(&ws, cx, "the rent carries the bill");
    cx.simulate_input("the rent carries the bill");
    cx.simulate_keystrokes("enter");
    pump_seconds(cx, 5);
    cx.simulate_keystrokes("cmd-z");
    pump_seconds(cx, 35);
    cx.simulate_keystrokes("cmd-shift-z");
    pump_seconds(cx, 35);
    let (calls, gates, cards, detached) = (
        mock.calls(),
        gate_posts(&http, http_before),
        card_ids(&ws, cx),
        ws.read_with(cx, |w, _| w.reader.detached.len()),
    );
    crate::delu_reader::env::set_power_for_test(None);
    assert_eq!(calls, calls_before, "split, undo and redo read nothing");
    assert_eq!(gates, 0);
    assert_eq!(cards, cards_before);
    assert_eq!(detached, 0);
}

#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn undo_and_redo_of_a_typed_edit(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    let text = format!("# Parking\n\n{LONG_A}\n");
    let (ws, cx) = open_with_text(cx, &text);
    let (mock, http) = auto_read_ready_remote(&ws, cx, (1360., 900.));
    assert_eq!(check_me_and_wait(&ws, cx, &mock), 1);
    let (calls_before, http_before) = (mock.calls(), http.seen().len());
    select_words(&ws, cx, "numbers at all here today now");
    cx.simulate_input(
        "numbers at all here today now, and every mayor always says nobody will ever pay for it in any town at all.",
    );
    // Undo before the settle: the changed words are gone again.
    cx.simulate_keystrokes("cmd-z");
    pump_seconds(cx, 35);
    let (after_undo_calls, after_undo_gates) = (mock.calls(), gate_posts(&http, http_before));
    // Redo restores them: sync, then leave the paragraph (the settle trigger).
    cx.simulate_keystrokes("cmd-shift-z");
    pump_seconds(cx, 2);
    move_caret_to_heading(&ws, cx);
    pump_clock(cx, 30);
    let (calls, gates) = (mock.calls(), gate_posts(&http, http_before));
    crate::delu_reader::env::set_power_for_test(None);
    assert_eq!(after_undo_calls, calls_before, "undo read nothing");
    assert_eq!(after_undo_gates, 0);
    assert_eq!(calls, calls_before + 1, "redo read once");
    assert_eq!(gates, 1, "redo asked the gate once");
}

#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn ime_return_split_makes_no_gate_or_read_call(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    use gpui::EntityInputHandler as _;
    let text = format!("# Parking\n\n{LONG_A}\n");
    let (ws, cx) = open_with_text(cx, &text);
    let (mock, http) = auto_read_ready_remote(&ws, cx, (390., 844.));
    let http_before = http.seen().len();
    put_caret_at_offset(
        &ws,
        cx,
        "Everyone always agrees",
        "Everyone always agrees that the rent carries the bill",
    );
    ws.update_in(cx, |w, window, cx| {
        let ed = w.editor.clone().expect("the note is open");
        ed.update(cx, |e, cx| {
            e.replace_text_in_range(None, "\n", window, cx);
        });
    });
    pump_seconds(cx, 35);
    let (calls, gates) = (mock.calls(), gate_posts(&http, http_before));
    crate::delu_reader::env::set_power_for_test(None);
    assert_eq!(calls, 0, "the IME Return split read nothing");
    assert_eq!(gates, 0);
}

#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn ime_composition_commit_reads_once(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    use gpui::EntityInputHandler as _;
    let text = format!("# Parking\n\n{LONG_A}\n");
    let (ws, cx) = open_with_text(cx, &text);
    let (mock, http) = auto_read_ready_remote(&ws, cx, (1360., 900.));
    assert_eq!(check_me_and_wait(&ws, cx, &mock), 1);
    let (calls_before, http_before) = (mock.calls(), http.seen().len());
    let (block, end) = ws.read_with(cx, |w, cx| {
        let ed = w.editor.as_ref().expect("the note is open").read(cx);
        let unit = ed
            .core
            .units()
            .into_iter()
            .find(|u| {
                ed.core
                    .text_of(u.id)
                    .is_some_and(|t| t.text.contains("Everyone always agrees"))
            })
            .expect("the paragraph");
        let text = ed
            .core
            .text_of(unit.id)
            .map(|t| t.text.clone())
            .unwrap_or_default();
        (unit.id, text.len())
    });
    let p1 = " and every mayor always";
    let p2 = " and every mayor always says nobody will ever pay for it in any town";
    let full = " and every mayor always says nobody will ever pay for it in any town at all here.";
    ws.update_in(cx, |w, window, cx| {
        let ed = w.editor.clone().expect("the note is open");
        window.focus(&ed.read(cx).focus.clone(), cx);
        ed.update(cx, |e, cx| {
            e.core.sel = delu_doc::editor::core::Selection::caret(
                delu_doc::editor::core::Pos::new(block, end),
            );
            e.replace_and_mark_text_in_range(
                Some(end..end),
                p1,
                Some(end + p1.len()..end + p1.len()),
                window,
                cx,
            );
            e.replace_and_mark_text_in_range(
                Some(end..end + p1.len()),
                p2,
                Some(end + p2.len()..end + p2.len()),
                window,
                cx,
            );
            e.replace_text_in_range(Some(end..end + p2.len()), full, window, cx);
        });
    });
    // Sync the committed text, then leave the paragraph (the settle trigger).
    pump_seconds(cx, 2);
    move_caret_to_heading(&ws, cx);
    pump_clock(cx, 30);
    let committed = open_markdown(&ws, cx).contains(full.trim());
    let (calls, gates) = (mock.calls(), gate_posts(&http, http_before));
    crate::delu_reader::env::set_power_for_test(None);
    assert!(committed, "the composition committed its phrase");
    assert_eq!(calls, calls_before + 1, "one read for the whole commit");
    assert_eq!(gates, 1, "one gate for the whole commit");
}

#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn pasting_twenty_words_reads_once(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    use gpui::EntityInputHandler as _;
    let text = format!("# Parking\n\n{LONG_A}\n");
    let (ws, cx) = open_with_text(cx, &text);
    let (mock, http) = auto_read_ready_remote(&ws, cx, (1360., 900.));
    assert_eq!(check_me_and_wait(&ws, cx, &mock), 1);
    let (calls_before, http_before) = (mock.calls(), http.seen().len());
    // Paste into the read paragraph (single line).
    put_caret_at_offset(&ws, cx, "Everyone always agrees", LONG_A);
    let paste = " and every mayor always says nobody will ever pay for it in any town at all here today now again soon.";
    ws.update_in(cx, |w, window, cx| {
        let ed = w.editor.clone().expect("the note is open");
        ed.update(cx, |e, cx| {
            e.replace_text_in_range(None, paste, window, cx);
        });
    });
    // Sync the pasted text, then leave the paragraph (the settle trigger).
    pump_seconds(cx, 2);
    move_caret_to_heading(&ws, cx);
    pump_clock(cx, 30);
    let (after_paste, after_paste_gates) = (mock.calls(), gate_posts(&http, http_before));
    crate::delu_reader::env::set_power_for_test(None);
    assert_eq!(after_paste, calls_before + 1, "the inline paste read once");
    assert_eq!(after_paste_gates, 1);

    // The newline case on a fresh note (a new paragraph, no cooldown
    // from the case above): one gate, one read.
    let text = format!("# Parking\n\n{LONG_A}\n");
    let (ws, cx) = open_with_text(cx, &text);
    let (mock, http) = auto_read_ready_remote(&ws, cx, (1360., 900.));
    let http_before = http.seen().len();
    put_caret_at_offset(&ws, cx, "Everyone always agrees", LONG_A);
    // The newline case: a pasted blank line lands as a new paragraph (the
    // editor's soft-break insert is driven here as Enter + insert, which
    // leaves the same two paragraphs).
    cx.simulate_keystrokes("enter");
    ws.update_in(cx, |w, window, cx| {
        let ed = w.editor.clone().expect("the note is open");
        ed.update(cx, |e, cx| {
            e.replace_text_in_range(None, LONG_B, window, cx);
        });
    });
    pump_seconds(cx, 2);
    assert!(
        open_markdown(&ws, cx).contains("\n\nEveryone always says"),
        "the paste made a new paragraph"
    );
    move_caret_to_heading(&ws, cx);
    pump_clock(cx, 30);
    let (calls, gates) = (mock.calls(), gate_posts(&http, http_before));
    crate::delu_reader::env::set_power_for_test(None);
    assert_eq!(calls, 1, "the new paragraph read once");
    assert_eq!(gates, 1);
}

#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn card_survives_a_split_and_a_merge(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    let text = format!("# Parking\n\n{LONG_A}\n\n{LONG_B}\n");
    let (ws, cx) = open_with_text(cx, &text);
    let (mock, http) = auto_read_ready_remote(&ws, cx, (1360., 900.));
    assert_eq!(check_me_and_wait(&ws, cx, &mock), 1);
    let before: Vec<(String, String)> = ws.read_with(cx, |w, _| {
        w.reader
            .cards
            .iter()
            .map(|c| (c.id.clone(), c.quote.clone()))
            .collect()
    });
    assert!(
        before.len() >= 2,
        "setup made a card per paragraph: {before:?}"
    );
    let (calls_before, http_before) = (mock.calls(), http.seen().len());
    let alive = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| {
        let ids: Vec<String> = ws.read_with(cx, |w, _| {
            w.reader.cards.iter().map(|c| c.id.clone()).collect()
        });
        let detached: Vec<String> = ws.read_with(cx, |w, _| {
            w.reader.detached.iter().map(|d| d.id.clone()).collect()
        });
        let open = ws.read_with(cx, |w, _| {
            w.reader
                .cards
                .iter()
                .all(|c| c.state == delu_annot::State::Open)
        });
        (ids, detached, open)
    };
    // Split the first paragraph after its quote sentence.
    put_caret_at_offset(&ws, cx, "Everyone always agrees", LONG_A_S1);
    cx.simulate_keystrokes("enter");
    pump_seconds(cx, 5);
    let (ids, detached, open) = alive(&ws, cx);
    assert_eq!(
        ids.len(),
        before.len(),
        "split after the quote kept every card"
    );
    assert!(open && detached.is_empty(), "cards Open, none detached");
    // Split inside the first paragraph's card quote.
    let rent_card = before
        .iter()
        .find(|(_, q)| q.contains("rent"))
        .expect("a card quoting the rent sentence")
        .clone();
    let quote = rent_card.1.clone();
    let target = quote.trim_start_matches('\u{2026}').trim_start().to_owned();
    let words: Vec<&str> = target.split_whitespace().collect();
    let upto = words[..words.len() / 2].join(" ");
    let needle = words[..3].join(" ");
    put_caret_at_offset(&ws, cx, &needle, &upto);
    cx.simulate_keystrokes("enter");
    pump_seconds(cx, 5);
    let (ids_after, detached, open, quote_after, marked_blocks) = {
        let (ids, detached, open) = alive(&ws, cx);
        let quote_after = ws.read_with(cx, |w, _| {
            w.reader
                .cards
                .iter()
                .find(|c| c.quote.contains("rent"))
                .map(|c| c.quote.clone())
        });
        let marked_blocks = ws.read_with(cx, |w, cx| {
            let ed = w.editor.as_ref().expect("the note is open").read(cx);
            ed.margin
                .by_block
                .values()
                .filter(|ms| ms.iter().any(|m| m.ann == rent_card.0))
                .count()
        });
        (ids, detached, open, quote_after, marked_blocks)
    };
    assert_eq!(
        ids_after.len(),
        before.len(),
        "split inside the quote kept the cards"
    );
    assert!(open && detached.is_empty());
    assert_eq!(
        quote_after.as_deref(),
        before
            .iter()
            .find(|(_, q)| q.contains("rent"))
            .map(|(_, q)| q.as_str()),
        "the quote text is unchanged"
    );
    assert_eq!(marked_blocks, 2, "the quote's marks span both halves");
    // Merge the halves back, merge the two paragraphs, then split again.
    let second_half_needle = words[words.len() / 2..]
        .iter()
        .take(3)
        .cloned()
        .collect::<Vec<_>>()
        .join(" ");
    put_caret_at_offset(&ws, cx, &second_half_needle, "");
    cx.simulate_keystrokes("backspace");
    pump_seconds(cx, 5);
    let (ids, detached, open) = alive(&ws, cx);
    assert_eq!(
        ids.len(),
        before.len(),
        "re-merging the halves kept every card"
    );
    assert!(open && detached.is_empty());
    put_caret_at_offset(&ws, cx, "Everyone always says", "");
    cx.simulate_keystrokes("backspace");
    pump_seconds(cx, 5);
    let (ids, detached, open) = alive(&ws, cx);
    assert_eq!(ids.len(), before.len(), "the merge kept every card");
    assert!(open && detached.is_empty());
    put_caret_at_offset(&ws, cx, "Everyone always agrees", LONG_A_S1);
    cx.simulate_keystrokes("enter");
    pump_seconds(cx, 5);
    let (ids, detached, open) = alive(&ws, cx);
    let (calls, gates) = (mock.calls(), gate_posts(&http, http_before));
    crate::delu_reader::env::set_power_for_test(None);
    assert_eq!(ids.len(), before.len(), "the re-split kept every card");
    assert!(open && detached.is_empty());
    assert_eq!(calls, calls_before, "no operation read anything");
    assert_eq!(gates, 0);
}

/// Beta.2 QA 1: a split inside a carded quote keeps the card Open, and its
/// underline must paint in both halves (the mark's block slice is the segment,
/// not the whole quote).
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn a_split_inside_a_quote_paints_its_underline_in_both_halves(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    let text = format!("# Parking\n\n{LONG_A}\n");
    let (ws, cx) = open_with_text(cx, &text);
    let (mock, _http) = auto_read_ready_remote(&ws, cx, (1360., 900.));
    assert_eq!(check_me_and_wait(&ws, cx, &mock), 1);
    let rent_card = ws
        .read_with(cx, |w, _| {
            w.reader
                .cards
                .iter()
                .find(|c| c.quote.contains("rent"))
                .map(|c| (c.id.clone(), c.quote.clone()))
        })
        .expect("a card quoting the rent sentence");
    let target = rent_card
        .1
        .trim_start_matches('\u{2026}')
        .trim_start()
        .to_owned();
    let words: Vec<&str> = target.split_whitespace().collect();
    let upto = words[..words.len() / 2].join(" ");
    let needle = words[..3].join(" ");
    put_caret_at_offset(&ws, cx, &needle, &upto);
    cx.simulate_keystrokes("enter");
    pump_seconds(cx, 5);
    draw(cx, &ws, (1360., 900.));
    let (states, painted_tops) = ws.read_with(cx, |w, cx| {
        let states: Vec<delu_annot::State> = w
            .reader
            .cards
            .iter()
            .filter(|c| c.id == rent_card.0)
            .map(|c| c.state)
            .collect();
        let ed = w.editor.as_ref().expect("the note is open");
        let tops: Vec<f32> = ed
            .read(cx)
            .margin
            .painted
            .borrow()
            .get(&rent_card.0)
            .map(|rs| rs.iter().map(|r| f32::from(r.top())).collect())
            .unwrap_or_default();
        (states, tops)
    });
    crate::delu_reader::env::set_power_for_test(None);
    assert_eq!(
        states,
        [delu_annot::State::Open],
        "the split keeps the card Open"
    );
    assert!(
        !painted_tops.is_empty(),
        "the split quote's underline painted somewhere"
    );
    let span = painted_tops.iter().copied().fold(f32::MIN, f32::max)
        - painted_tops.iter().copied().fold(f32::MAX, f32::min);
    assert!(
        span > 20.,
        "the underline painted in both halves (top span {span:.1}px)"
    );
}

/// Beta.2 QA 2 (design-notes §Anchoring, BRIEF §4.3): typing inside a carded
/// quote turns the card Stale and grey, it stays visible, and restoring the
/// text (backspaces here) returns it to Open.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn typing_inside_a_quote_stales_the_card_and_restoring_reopens_it(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    let text = format!("# Parking\n\n{LONG_A}\n");
    let (ws, cx) = open_with_text(cx, &text);
    let (mock, _http) = auto_read_ready_remote(&ws, cx, (1360., 900.));
    assert_eq!(check_me_and_wait(&ws, cx, &mock), 1);
    let rent_id = ws
        .read_with(cx, |w, _| {
            w.reader
                .cards
                .iter()
                .find(|c| c.quote.contains("rent"))
                .map(|c| c.id.clone())
        })
        .expect("a card quoting the rent sentence");
    let card_state = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| {
        ws.read_with(cx, |w, _| {
            w.reader
                .cards
                .iter()
                .find(|c| c.id == rent_id)
                .map(|c| c.state)
        })
    };
    // Type inside "rent" in the quoted sentence: after "re", insert "zq".
    put_caret_at_offset(
        &ws,
        cx,
        "the rent carries",
        "Everyone always agrees that the re",
    );
    cx.simulate_input("zq");
    pump_seconds(cx, 2);
    assert_eq!(
        card_state(&ws, cx),
        Some(delu_annot::State::Stale),
        "typing inside the quote stales the card, still visible"
    );
    cx.simulate_keystrokes("backspace");
    cx.simulate_keystrokes("backspace");
    pump_seconds(cx, 2);
    assert_eq!(
        card_state(&ws, cx),
        Some(delu_annot::State::Open),
        "restoring the quoted text reopens the card"
    );
    crate::delu_reader::env::set_power_for_test(None);
}

/// With no provider ready an automatic read is paused, and the status line says so instead
/// of "idle" while Enter does nothing (as it already does on battery).
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn no_provider_ready_the_status_says_automatic_reads_are_paused(cx: &mut TestAppContext) {
    let text = "# Parking\n\nCities keep copying the same parking quota from each other and \
         nobody checks the numbers, so every new cafe opens with more spaces than \
         seats and the rent carries the bill for all of us.\n";
    let (ws, cx) = open_with_text(cx, text);
    draw(cx, &ws, (1360., 900.));
    // drop the test bridge for the default no-provider choice, consent already given
    ws.update(cx, |w, cx| {
        w.reader.window_active = true;
        w.reader.choice = None;
        w.set_pref(|p| p.reader.consent_once = true, cx);
        w.reader_sync_client(cx);
    });
    crate::delu_reader::env::set_power_for_test(Some((Some(false), Some(false))));
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| {
            let ed = w.editor.clone().expect("editor");
            window.focus(&ed.read(cx).focus.clone(), cx);
        })
    });
    select_words(&ws, cx, "for all of us.");
    cx.simulate_input("for all of us, every time.");
    cx.simulate_keystrokes("enter");
    pump_clock(cx, 20);
    let held = ws.read_with(cx, |w, _| w.reader.held);
    let status = ws.read_with(cx, |w, cx| w.reader.status_text(cx, ws.entity_id()));
    crate::delu_reader::env::set_power_for_test(None);
    assert_eq!(
        held,
        crate::delu_reader::state::Hold::NoProvider,
        "the evaluate named the hold"
    );
    assert!(
        status.contains("Set up an AI and Delu can read this note."),
        "the bar says why Enter read nothing, in plain words: {status}"
    );
}

/// PO follow-up 2: the Delu button's small window (and the phone pill's toast)
/// name the state in plain words and offer the one button that moves it:
/// Set up with no AI connected, Review permission under the consent hold,
/// Check me where a press can work, and never a bare "idle".
#[gpui::test]
fn the_status_popover_names_the_state_and_the_fix(cx: &mut TestAppContext) {
    use crate::delu_reader::state::StatusAction;
    let (ws, cx) = open_with_text(cx, "# Parking\n\nSome text for the bar to read.\n");
    draw(cx, &ws, (1360., 900.));
    let pop = |ws: &Entity<Workspace>, cx: &mut TestAppContext| {
        ws.read_with(cx, |w, cx| w.reader.status_popover(cx, ws.entity_id()))
    };
    ws.update(cx, |w, _| {
        w.reader.held = crate::delu_reader::state::Hold::NoProvider;
        w.reader.wake_at = None;
    });
    let (line, act) = pop(&ws, cx);
    assert_eq!(line, "Set up an AI and Delu can read this note.");
    assert_eq!(act, Some(StatusAction::OpenAiSettings));
    ws.update(cx, |w, _| w.reader.consent_held = true);
    let (line, act) = pop(&ws, cx);
    assert_eq!(line, "Delu needs your permission before it sends anything.");
    assert_eq!(act, Some(StatusAction::ReviewConsent));
    ws.update(cx, |w, _| {
        w.reader.consent_held = false;
        w.reader.held = crate::delu_reader::state::Hold::None;
        w.reader.nothing_until = 0;
    });
    let (line, act) = pop(&ws, cx);
    assert_eq!(line, "Delu has not read this note yet.");
    assert_eq!(act, Some(StatusAction::CheckMe));
    // L1 by state, not string: a held suffix must not resurrect "idle" first.
    ws.update(cx, |w, _| {
        w.reader.held = crate::delu_reader::state::Hold::Battery
    });
    let (line, act) = pop(&ws, cx);
    assert!(
        line.starts_with("Delu has not read this note yet") && line.contains("paused on battery"),
        "the idle sentence carries its suffixes plainly: {line}"
    );
    assert_eq!(act, Some(StatusAction::CheckMe));
    // H1: on a read-only note there is no button, only the reason.
    ws.update(cx, |w, _| {
        w.reader.held = crate::delu_reader::state::Hold::None;
        w.reader.read_only = true;
    });
    let (line, act) = pop(&ws, cx);
    assert_eq!(act, None, "no press can move a read-only note: {line}");
    assert!(
        !line.starts_with("idle"),
        "the reason, not our word: {line}"
    );
    // H1: while a read runs the window says so and its button is Stop.
    ws.update(cx, |w, _| {
        w.reader.read_only = false;
        w.reader.window_active = true;
        w.reader.read_to = None;
        w.reader.wake_at = None;
        w.reader.nothing_until = 0;
        w.reader_stop_run();
    });
    cx.run_until_parked();
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    ws.read_with(cx, |w, _| {
        assert!(w.reader.reading(), "the press started a mock read");
    });
    let (line, act) = pop(&ws, cx);
    assert_eq!(act, Some(StatusAction::Stop), "{line}");
    assert!(line.to_lowercase().contains("reading"), "{line}");
    ws.update(cx, |w, _| {
        w.reader_stop_run();
    });
    cx.run_until_parked();
    let key = ws.read_with(cx, |w, _| w.reader.note_key().expect("a note").to_owned());
    // H1 residual: an Argue back reply on its way is Reading with no run.
    // Stop must stop the reply (drop its call), not do nothing.
    let (stop, stopped) = futures::channel::oneshot::channel();
    ws.update(cx, |w, _| {
        w.reader.replies.insert(
            key.clone(),
            crate::delu_reader::state::Replying {
                count: 1,
                top: None,
                calls: vec![crate::delu_reader::state::ReplyCall {
                    id: 1,
                    stop: Some(stop),
                }],
            },
        );
    });
    let (line, act) = pop(&ws, cx);
    assert_eq!(act, Some(StatusAction::Stop), "{line}");
    ws.update(cx, |w, cx| assert!(w.reader_stop_anything(cx)));
    let mut stopped = stopped;
    assert!(
        matches!(stopped.try_recv(), Ok(Some(()))),
        "the reply's call is told to stop"
    );
    assert!(!ws.read_with(cx, |w, _| w.reader.replies.contains_key(&key)));
    // The moment before a read starts: a press waiting on the server's fresh
    // look is Reading with no run either. Stop cancels the wait. The press
    // window lives in the settings page's session state, so it is opened.
    ws.update(cx, |w, cx| {
        w.open_settings(crate::settings::Page::Reader, cx)
    });
    cx.update(|_, cx| {
        let provider = crate::delu_settings::effective_provider(&crate::settings::prefs().reader);
        cx.global_mut::<crate::delu_settings::ReaderUi>()
            .press_recheck = Some(crate::delu_settings::PressRecheck {
            kind: crate::delu_reader::CheckKind::Whole,
            probe_gen: 0,
            started_ms: crate::delu_reader::clock::now_ms(),
            note_key: key.clone(),
            top: ws.read(cx).reader.top.clone(),
            provider,
            window: ws.downgrade(),
        });
    });
    let (line, act) = pop(&ws, cx);
    assert_eq!(act, Some(StatusAction::Stop), "{line}");
    ws.update(cx, |w, cx| assert!(w.reader_stop_anything(cx)));
    cx.update(|_, cx| {
        assert!(
            cx.global::<crate::delu_settings::ReaderUi>()
                .press_recheck
                .is_none(),
            "the waiting press is dropped"
        );
    });
}

/// "Put it here" on the open note, from inside a handler (the path that froze the app).
#[cfg(feature = "voice")]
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
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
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

/// At 390 every line of the sheet, and both buttons, sit wholly inside it.
#[gpui::test]
fn the_consent_sheet_at_390_keeps_every_line_whole(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (390., 844.));
    ready_remote_as(&ws, cx, crate::delu_settings::Provider::OpenCodeGo);
    draw(cx, &ws, (390., 844.));
    ws.update(cx, |_, cx| crate::delu_consent::review(cx));
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    let sheet = cx
        .debug_bounds("consent-sheet")
        .expect("the sheet is drawn");
    for name in [
        "consent-title",
        "consent-writing",
        "consent-passages",
        "consent-upstream",
        "consent-limit",
        "consent-switch-off",
        "consent-turn-on",
        "consent-not-now",
    ] {
        let line = cx.debug_bounds(name).expect(name);
        assert!(
            line.origin.x >= sheet.origin.x && line.right() <= sheet.right(),
            "{name} is inside the sheet at 390: {line:?} in {sheet:?}"
        );
    }
}

/// The consent sheet closes like every other transient surface: it stays drawn for its exit (the
/// card and its scrim fading together, the card sliding back down on a phone) and nothing of it is
/// left once `--dur-exit` is up (design/motion.md, "Phone bottom sheet").
#[gpui::test]
fn the_consent_sheet_fades_out_with_its_scrim(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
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
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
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
pub(super) fn fake_bridge(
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
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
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

    ws.update_in(cx, |w, window, cx| w.consent_confirm(window, cx));
    cx.run_until_parked();
    assert!(!consent_open(&ws, cx));
    assert!(mock.calls() > 0, "Turn on Delu releases the held Check me");
}

/// Slice 13: consent is asked once ever. Turn on Delu for one provider covers the next:
/// a switch to another keyed remote sends without the sheet, and the mock never shows it
/// even with no answer recorded.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn consent_is_asked_once_even_after_a_provider_switch(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1360., 900.));
    ready_remote(&ws, cx);
    draw(cx, &ws, (1360., 900.));
    let mock = fake_bridge(&ws, cx);
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    assert!(consent_open(&ws, cx), "the first live check asks");
    assert_eq!(mock.calls(), 0, "the hold sent nothing");
    ws.update_in(cx, |w, window, cx| w.consent_confirm(window, cx));
    cx.run_until_parked();
    assert!(!consent_open(&ws, cx));
    assert!(mock.calls() > 0, "Turn on Delu releases the held Check me");

    // Another remote provider with a key saved: the once-ever answer covers it, so the
    // next Check me sends with no sheet. The switch rebuilds the real client on the next
    // draw, so put the counting fake back over that choice first.
    cx.update(|_, app| {
        crate::delu_settings::save_test_key(
            app,
            crate::delu_settings::Provider::Google,
            "sk-test-000000000000",
        );
    });
    ws.update(cx, |w, cx| {
        w.set_pref(
            |p| {
                p.reader.provider = crate::delu_settings::Provider::Google;
                p.reader.model.clear();
            },
            cx,
        );
    });
    draw(cx, &ws, (1360., 900.));
    assert!(
        !ws.update(cx, |_, cx| crate::delu_consent::live_held(cx)),
        "switching provider does not re-hold"
    );
    let http = delu_ports::ReplayHttp::new();
    let shared: std::sync::Arc<dyn delu_ai::LlmClient + Send + Sync> = mock.clone();
    let client = crate::delu_egress::Egress::with_fake_llm_http(shared, http, true);
    let hold = client.test_hold();
    hold.set(false);
    let built = crate::delu_egress::Built {
        client: delu_reader::SharedLlm::new(client),
        model: delu_ai::ModelRef {
            provider: delu_ai::ProviderKind::Anthropic,
            model: "claude-haiku-5-5".into(),
        },
        test_double: false,
        refusal: None,
        hold: hold.clone(),
    };
    ws.update(cx, |w, _| {
        let bridge = w.reader.bridge.as_mut().expect("the note has a bridge");
        bridge.set_client(&built);
        w.reader.test_double = false;
        w.reader.refusal = None;
        w.reader.llm = Some((built.client.clone(), built.model.clone()));
        w.reader.hold = Some(hold);
    });
    let before = mock.calls();
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    cx.run_until_parked();
    assert!(!consent_open(&ws, cx), "switching provider never re-asks");
    assert!(
        mock.calls() > before,
        "the second Check me sends without the sheet"
    );

    // The mock never asks, even with no answer recorded.
    ws.update(cx, |w, cx| {
        w.set_pref(
            |p| {
                p.reader.provider = crate::delu_settings::Provider::NotConnected;
                p.reader.consent_once = false;
            },
            cx,
        );
    });
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    assert!(!consent_open(&ws, cx), "the mock never shows the sheet");
}

/// `Not now` is no consent: the held Check me is dropped, nothing is sent, and automatic work never
/// reopens the sheet on its own.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn not_now_sends_nothing_and_the_hold_stays(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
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
    // The decline is saved (privacy-ux §0): a later key save does not ask again either
    // (beta.2 QA F2), but Review still opens the sheet.
    assert!(
        crate::settings::prefs().reader.consent_declined,
        "Not now is saved as the answer"
    );
    ws.update(cx, |w, cx| {
        crate::delu_consent::key_saved(w, cx, crate::settings::prefs().reader.provider)
    });
    assert!(
        !consent_open(&ws, cx),
        "a later key save does not reopen the sheet"
    );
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
#[cfg(feature = "voice")]
#[gpui::test]
fn a_jev_route_waits_for_consent(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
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
    ws.update_in(cx, |w, window, cx| w.consent_confirm(window, cx));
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

/// A yes to an older sheet (version 0, which did not name the pairs) does
/// not cover relation checks: the pass asks again before anything is
/// sent, answering stamps the current version, and ordinary reads meanwhile
/// stay consented (no sheet for them).
#[gpui::test]
fn a_stale_consent_yes_is_asked_again_before_pairs_are_sent(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1360., 900.));
    ready_remote(&ws, cx);
    draw(cx, &ws, (1360., 900.));
    let mock = fake_bridge(&ws, cx);
    ws.update(cx, |w, cx| {
        w.set_pref(
            |p| {
                p.reader.consent_once = true;
                p.reader.consent_version = 0;
                p.reader.consent_declined = false;
            },
            cx,
        );
    });
    draw(cx, &ws, (1360., 900.));
    assert!(
        !consent_open(&ws, cx),
        "reads stay consented on the old yes: no sheet opens for them"
    );
    ws.update(cx, |w, cx| {
        let asked_by = cx.entity_id();
        w.graph
            .update(cx, |g, cx| g.start_library_pass(asked_by, cx))
    });
    assert!(
        consent_open(&ws, cx),
        "the stale yes is asked again before pairs are sent"
    );
    assert_eq!(
        consent_pending(&ws, cx),
        Some(crate::delu_consent::Action::Relations(ws.entity_id()))
    );
    assert_eq!(mock.calls(), 0, "no pair was sent on the stale yes");
    ws.update_in(cx, |w, window, cx| w.consent_confirm(window, cx));
    cx.run_until_parked();
    assert_eq!(
        crate::settings::prefs().reader.consent_version,
        crate::delu_settings::CURRENT_CONSENT_VERSION,
        "answering the current sheet stamps its version"
    );
    assert!(!consent_open(&ws, cx), "the sheet shut on the answer");
}

/// Review L4: where the panel stands paused for the yes, it says so in
/// plain words with its button beside it, and the button opens the sheet.
#[gpui::test]
fn the_held_panel_line_offers_choose_where_it_stands(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1360., 900.));
    ready_remote(&ws, cx);
    draw(cx, &ws, (1360., 900.));
    let _mock = fake_bridge(&ws, cx);
    ws.update(cx, |w, cx| {
        w.set_pref(
            |p| {
                p.reader.consent_once = true;
                p.reader.consent_version = 0;
                p.reader.consent_declined = false;
            },
            cx,
        );
    });
    draw(cx, &ws, (1360., 900.));
    ws.update(cx, |w, cx| {
        let asked_by = cx.entity_id();
        w.graph
            .update(cx, |g, cx| g.start_library_pass(asked_by, cx))
    });
    assert!(consent_open(&ws, cx), "the stale yes asks again");
    ws.update(cx, |w, cx| w.consent_dismiss(cx));
    // The note panel, once the build is ready, carries the held line:
    // open the Graph page (as the panel fixtures do), wait for ready,
    // then close back to the note with connections on.
    ws.update(cx, |w, cx| {
        w.gx_open(crate::delu_graph::ui::Mode::Graph, cx)
    });
    for _ in 0..24 {
        draw(cx, &ws, (1360., 900.));
        cx.run_until_parked();
        let ready = ws.read_with(cx, |w, cx| {
            w.graph.read(cx).status().phase == crate::delu_graph::model::Phase::Ready
        });
        if ready {
            break;
        }
    }
    ws.update_in(cx, |w, window, cx| w.gx_close(window, cx));
    ws.update(cx, |w, cx| {
        w.gx.note_connections = true;
        cx.notify();
    });
    draw(cx, &ws, (1360., 900.));
    draw(cx, &ws, (1360., 900.));
    assert!(
        cx.debug_bounds("gx-foot-choose").is_some(),
        "the held line carries its Choose button where it stands"
    );
    if let Some(tree) = cx.update(|window, _| window.debug_a11y_tree_json()) {
        assert!(
            tree.contains(crate::delu_reader::state::say::PERMISSION),
            "plain words, no held: {tree}"
        );
    }
    let choose = cx
        .debug_bounds("gx-foot-choose")
        .expect("the Choose button");
    cx.simulate_click(choose.center(), gpui::Modifiers::none());
    draw(cx, &ws, (1360., 900.));
    assert!(consent_open(&ws, cx), "Choose opens the consent sheet");
    assert_eq!(
        consent_pending(&ws, cx),
        Some(crate::delu_consent::Action::Relations(ws.entity_id()))
    );
}

/// The graph model started again over the same library, as at the next launch.
fn restart_graph(cx: &mut VisualTestContext, ws: &Entity<Workspace>) {
    ws.update(cx, |w, cx| {
        w.graph_sub = None;
        w.graph = cx.new(|_| crate::delu_graph::GraphModel::new());
    });
    cx.run_until_parked();
    ws.update(cx, |w, cx| w.graph_open(cx));
    draw(cx, ws, (1280., 900.));
}

/// Earlier comparison results in the open library: Delu's own, or synced from another device.
fn leave_results(cx: &mut VisualTestContext, ws: &Entity<Workspace>) {
    let root = ws.read_with(cx, |w, cx| {
        w.graph.read(cx).library().expect("a library").to_path_buf()
    });
    std::fs::create_dir_all(root.join(".delu/graph")).expect("folder");
    std::fs::write(root.join(".delu/graph/relations.jsonl"), "{}\n").expect("a result");
}

/// A remote provider with its key saved and no yes yet, sending only to fakes.
fn keyed_without_a_yes(
    cx: &mut VisualTestContext,
    ws: &Entity<Workspace>,
) -> (std::sync::Arc<delu_ai::MockLlm>, delu_ports::ReplayHttp) {
    draw(cx, ws, (1360., 900.));
    ready_remote(ws, cx);
    draw(cx, ws, (1360., 900.));
    fake_bridge_http(ws, cx)
}

/// The yes on the sheet, after checking that nothing left before it.
fn yes_after_silence(
    cx: &mut VisualTestContext,
    ws: &Entity<Workspace>,
    (mock, http): &(std::sync::Arc<delu_ai::MockLlm>, delu_ports::ReplayHttp),
) {
    assert_eq!(mock.calls(), 0, "nothing is sent before the yes");
    assert!(http.seen().is_empty(), "nothing is sent before the yes");
    ws.update(cx, |_, cx| crate::delu_consent::review(cx));
    assert!(consent_open(ws, cx));
    ws.update_in(cx, |w, window, cx| w.consent_confirm(window, cx));
    cx.run_until_parked();
    assert!(crate::settings::prefs().reader.consent_once);
}

/// The yes turns comparing on for someone who never chose, and writes that down: what Delu
/// then finds is not read at the next start as a sign they had switched comparing off.
#[gpui::test]
fn comparing_stays_on_after_a_start_that_finds_results(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    let (ws, cx) = open_with_note(cx);
    let fakes = keyed_without_a_yes(cx, &ws);
    yes_after_silence(cx, &ws, &fakes);
    leave_results(cx, &ws);
    restart_graph(cx, &ws);
    let g = crate::settings::prefs().graph;
    assert!(g.ai_relations_decided && g.ai_relations_on(), "still on");
}

/// Switched off by hand, it stays off through a restart, a new key and a second yes.
#[gpui::test]
fn comparing_switched_off_stays_off_through_a_new_key(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    let (ws, cx) = open_with_note(cx);
    let fakes = keyed_without_a_yes(cx, &ws);
    yes_after_silence(cx, &ws, &fakes);
    leave_results(cx, &ws);
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.graph.set_ai_relations(false), cx)
    });
    restart_graph(cx, &ws);
    assert!(!crate::settings::prefs().graph.ai_relations_on());
    // The key goes (the yes goes with it) and a new one is saved.
    ws.update(cx, |w, cx| w.set_pref(|p| p.reader.forget(), cx));
    let fakes = keyed_without_a_yes(cx, &ws);
    yes_after_silence(cx, &ws, &fakes);
    restart_graph(cx, &ws);
    let g = crate::settings::prefs().graph;
    assert!(g.ai_relations_decided && !g.ai_relations_on(), "still off");
}

/// A yes from before the choice had a marker, with nothing compared yet: the start records
/// comparing as on, before there are results to mistake.
#[gpui::test]
fn an_earlier_yes_with_nothing_compared_records_comparing_as_on(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    ws.update(cx, |w, cx| w.set_pref(|p| p.reader.consent_once = true, cx));
    restart_graph(cx, &ws);
    let g = crate::settings::prefs().graph;
    assert!(g.ai_relations_decided && g.ai_relations_on());
}

/// Review H2: a stored off with no choice marker beside an earlier yes, in a library holding
/// earlier comparison results, is a person who switched comparisons off before the marker
/// existed: they stay off, marker written.
#[gpui::test]
fn relations_choice_migrates_from_library_traces(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    leave_results(cx, &ws);
    ws.update(cx, |w, cx| {
        w.set_pref(
            |p| {
                p.graph = serde_json::from_str(r#"{"ai_relations":false}"#).expect("old settings");
                p.reader.consent_once = true;
            },
            cx,
        );
    });
    restart_graph(cx, &ws);
    let g = crate::settings::prefs().graph;
    assert!(
        g.ai_relations_decided && !g.ai_relations_on(),
        "traces on disk: the pre-marker off was a choice, marker written"
    );
}

/// A new person whose synced library already holds results never switched anything off:
/// nothing is written before the yes, and after it comparing is on.
#[gpui::test]
fn synced_results_do_not_switch_comparing_off_for_a_new_person(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    let (ws, cx) = open_with_note(cx);
    leave_results(cx, &ws);
    let fakes = keyed_without_a_yes(cx, &ws);
    restart_graph(cx, &ws);
    let g = crate::settings::prefs().graph;
    assert!(!g.ai_relations_decided, "no choice to migrate");
    yes_after_silence(cx, &ws, &fakes);
    restart_graph(cx, &ws);
    let g = crate::settings::prefs().graph;
    assert!(g.ai_relations_decided && g.ai_relations_on(), "on");
}

/// Review H2, other side: no traces in the library means never chosen,
/// so relations are on and no marker is written for them.
#[gpui::test]
fn relations_choice_without_traces_stays_never_chosen(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1280., 900.));
    draw(cx, &ws, (1280., 900.));
    let g = crate::settings::prefs().graph;
    assert!(
        !g.ai_relations_decided && g.ai_relations_on(),
        "no traces: never chosen, on by default"
    );
}

#[cfg(feature = "voice")]
#[gpui::test]
fn relation_and_voice_paths_wait_for_the_sheet(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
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
    ws.update_in(cx, |w, window, cx| w.consent_confirm(window, cx));
    cx.run_until_parked();
    assert_eq!(mock.calls(), 1, "Turn on Delu runs the held title once");
}

#[gpui::test]
async fn each_window_has_its_own_sheet_and_pending_request(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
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
fn the_sheet_confirms_once_for_whichever_provider_follows(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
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
    ws.update_in(cx, |w, window, cx| w.consent_confirm(window, cx));
    assert!(
        ws.read_with(cx, |_, _| crate::settings::prefs().reader.is_confirmed()),
        "the once-ever answer covers the provider the sheet named and the one behind it"
    );
}

/// Every automatic path after one `Not now`: each is called in turn and both the LLM double and
/// the fake HTTP transport stay untouched. The table is the list of automatic triggers in
/// `delu_consent.rs`; an explicit Check me or Argue back is covered by the tests above.
#[cfg(not(target_family = "wasm"))]
#[cfg(feature = "voice")]
#[gpui::test]
fn every_automatic_path_after_not_now_sends_nothing(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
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

#[cfg(feature = "voice")]
#[gpui::test]
fn a_filed_voice_read_waits_and_does_not_rearm_after_not_now(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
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
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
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
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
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
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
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

/// A held bar keeps the permission sentence where a plain status line would fold into its counter.
/// QA 50 P2-1: at 1440 the Connections pill took the room, so the hold vanished from the top bar.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn the_held_chip_stays_in_the_top_bar_where_a_status_would_fold(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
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

/// With no AI, Argue back leads to Set up: there is nobody to answer in a reply field. On the
/// margin's button and on the narrower card's reply pill.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn argue_back_with_no_ai_leads_to_set_up(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, &long_note());
    draw(cx, &ws, (1440., 900.));
    let id = a_card(&ws, cx);
    for (w, h) in [(1440., 900.), (820., 1100.)] {
        ws.update_in(cx, |w, window, cx| {
            w.show_view(View::Doc, cx);
            w.reader.refusal = Some("Set up an AI".into());
            w.reader_select(None, window, cx);
            w.reader_select(Some(id.clone()), window, cx);
        });
        draw(cx, &ws, (w, h));
        draw(cx, &ws, (w, h));
        let opener = cx
            .debug_bounds("note-argue")
            .or_else(|| cx.debug_bounds("reply-pill"))
            .unwrap_or_else(|| panic!("{w}: Argue back is drawn"));
        cx.simulate_click(opener.center(), gpui::Modifiers::none());
        draw(cx, &ws, (w, h));
        ws.read_with(cx, |w, _| {
            assert_eq!(w.view, View::Settings);
            assert_eq!(w.settings_page, crate::settings::Page::Reader);
            assert_eq!(w.reader.replying, None, "no reply field was opened");
        });
    }
}

/// QA 50 P2-2: a pointer on Argue back opened nothing: the card's own click toggled it shut and
/// took the caret back to the note. It opens the reply field, that field keeps the card open, and
/// a held reply opens the sheet; Turn on Delu sends it once.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn argue_back_opens_with_a_pointer_and_a_held_reply_opens_the_sheet(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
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
        ws.update_in(cx, |w, window, cx| w.consent_confirm(window, cx));
        cx.run_until_parked();
        assert_eq!(mock.calls(), before + 1, "{w}: Turn on Delu sends it once");
        // a fresh sheet for the next width; the card is opened again after its resize
        cx.update(|_, app| app.set_global(crate::delu_consent::ConsentUi::default()));
    }
}

/// F8 (android sweep): on the phone, Argue back focused the reply field without asking for
/// the IME back, so the field showed a caret with no keyboard and typing reached nothing
/// (the sibling note-field opener at glue.rs requests it; B4 rule). The request must fire
/// inside the opening tap, at phone width.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn argue_back_asks_for_the_keyboard_on_the_phone(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_text(cx, &long_note());
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    let id = a_card(&ws, cx);
    ready_remote(&ws, cx);
    let _mock = fake_bridge(&ws, cx);
    ws.update_in(cx, |w, window, cx| {
        w.reader_select(None, window, cx);
        w.reader_select(Some(id.clone()), window, cx);
    });
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    let asks = ws.read_with(cx, |w, _| w.mobile.keyboard_requests);
    // The pill->begin_reply wiring is covered at 1440/820 above; here the opener itself:
    // it must ask for the IME back inside the gesture (B4), or the phone field sits
    // focused with no keyboard (F8, device-verified).
    ws.update_in(cx, |w, window, cx| w.reader_begin_reply(&id, window, cx));
    draw(cx, &ws, (390., 844.));
    assert_eq!(
        ws.read_with(cx, |w, _| w.reader.replying.clone()),
        Some(id.clone()),
        "390: the reply field opens"
    );
    assert!(reply_focused(&ws, cx), "390: the reply field has the caret");
    ws.read_with(cx, |w, _| {
        assert_eq!(
            w.mobile.keyboard_requests,
            asks + 1,
            "390: Argue back asks for the IME back"
        );
    });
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

// ---- The writing surface's small effects

/// QA 50 P2-3: on a phone the open margin sheet and the consent sheet were both drawn, the
/// margin's over Turn on Delu and Not now. Only the consent sheet is drawn, and its buttons work.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn the_consent_sheet_is_the_only_sheet_on_a_phone_and_its_buttons_work(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    let (ws, cx) = open_with_text(cx, &long_note());
    draw(cx, &ws, (390., 844.));
    let id = a_card(&ws, cx);
    ready_remote(&ws, cx);
    draw(cx, &ws, (390., 844.));
    ws.update_in(cx, |w, window, cx| {
        w.reader_select(Some(id.clone()), window, cx)
    });
    draw(cx, &ws, (390., 844.));
    assert!(
        cx.debug_bounds("touch-sheet").is_some(),
        "the margin sheet is up"
    );
    ws.update(cx, |_, cx| crate::delu_consent::review(cx));
    draw(cx, &ws, (390., 844.));
    // a deferred layer takes the window's size from the frame before; the second draw is the one
    // that lays the sheet out for this window (a person sees the settled frame too)
    draw(cx, &ws, (390., 844.));
    assert!(
        cx.debug_bounds("consent-sheet").is_some(),
        "the consent sheet is up"
    );
    assert!(
        cx.debug_bounds("touch-sheet").is_none(),
        "the margin sheet is not drawn under it"
    );
    // The sheet's own place in the frame, and a pointer on it, are the browser's to confirm (the
    // test window lays a deferred layer against the page it draws, not the 390 x 844 viewport);
    // here both buttons are drawn in order, and the choice closes the sheet and hands the window
    // back to the margin.
    let b = cx
        .debug_bounds("consent-turn-on")
        .expect("Turn on Delu is drawn");
    let n = cx
        .debug_bounds("consent-not-now")
        .expect("Not now is drawn");
    assert!(
        b.bottom() <= n.origin.y,
        "Not now sits under Turn on Delu: {b:?} {n:?}"
    );
    ws.update_in(cx, |w, window, cx| w.consent_confirm(window, cx));
    draw(cx, &ws, (390., 844.));
    assert!(!consent_open(&ws, cx), "the choice closed the sheet");
    assert!(
        !ws.read_with(cx, |w, _| w.reader.consent_held),
        "Turn on Delu confirmed the provider"
    );
    assert!(
        cx.debug_bounds("touch-sheet").is_some(),
        "the margin sheet is back after the choice"
    );
}

/// A phone's safe area can arrive after the sheet's first frame (a browser bar collapsing, a home
/// indicator appearing). The sheet must reflow to it, and its hitboxes must move with the paint: a
/// tap at the old painted center then lands on Not now, below, never on the primary; the new
/// painted center confirms.
#[gpui::test]
fn a_phone_consent_sheet_refits_when_the_safe_area_arrives(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    // The paint offsets come from the arrival animation, which a test's clock does not advance:
    // pin it settled so the bounds are the final frame's.
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(300)));
    let (ws, cx) = open_with_text(cx, &long_note());
    draw(cx, &ws, (390., 844.));
    ready_remote(&ws, cx);
    draw(cx, &ws, (390., 844.));
    ws.update(cx, |_, cx| crate::delu_consent::review(cx));
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    let before = cx
        .debug_bounds("consent-turn-on")
        .expect("Turn on Delu is drawn");
    let before_not_now = cx
        .debug_bounds("consent-not-now")
        .expect("Not now is drawn");
    crate::delu_mobile::set_safe(crate::delu_mobile::Insets {
        bottom: 58.,
        ..Default::default()
    });
    // gpui_web's safe-area observer calls window.refresh() when the probe's box changes.
    ws.update(cx, |_, cx| cx.notify());
    draw(cx, &ws, (390., 844.));
    let after = cx
        .debug_bounds("consent-turn-on")
        .expect("Turn on Delu is still drawn");
    let after_not_now = cx
        .debug_bounds("consent-not-now")
        .expect("Not now is still drawn");
    // The foot is the sheet's own 10, or the inset and the 8 above it (design-notes 11.10).
    assert_eq!(
        before.origin.y - after.origin.y,
        px(56.),
        "the sheet moved up by the new safe inset: {before:?} -> {after:?}"
    );
    assert_eq!(
        before_not_now.origin.y - after_not_now.origin.y,
        px(56.),
        "both buttons move together: {before_not_now:?} -> {after_not_now:?}"
    );
    assert!(
        before.center().y > after.bottom()
            && after_not_now.origin.y <= before.center().y
            && before.center().y <= after_not_now.bottom(),
        "the old painted center is on Not now, not the primary: new {after:?} {after_not_now:?}, old center {:?}",
        before.center()
    );
    // The pointer path uses the same geometry as the paint: the new center confirms, once.
    // The sheet moved, so it waits again before it takes the press.
    super::read_the_sheet();
    cx.simulate_click(after.center(), gpui::Modifiers::none());
    draw(cx, &ws, (390., 844.));
    assert!(
        !consent_open(&ws, cx),
        "a click at the painted center closed the sheet"
    );
    assert!(
        !ws.read_with(cx, |w, _| w.reader.consent_held),
        "it was Turn on Delu that confirmed"
    );
    crate::delu_mobile::clear_safe();
    crate::design::motion::freeze(None);
}

/// The phone's Check me presses on touch down, runs on release, dims while the mock is out, and
/// leaves the count on the chip when a read lands nothing.
#[gpui::test]
fn phone_check_presses_on_touch_down_reads_and_keeps_the_count(cx: &mut TestAppContext) {
    use std::time::Duration;
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_text(cx, "# Parking\n\nIt rained.\n");
    // The phone in a hand: the note is on screen and the window is the active one.
    ws.update(cx, |w, _| w.reader.window_active = true);
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    let before = cx
        .debug_bounds("bb-check")
        .expect("the phone's Check me pill is drawn");
    let at = before.center();
    // touch down: the press shows on this frame, and nothing has run yet
    assert!(
        finger(cx, gpui::TouchPhase::Started, at, at),
        "the touch layer claims a touch that starts on Check me"
    );
    draw(cx, &ws, (390., 844.));
    let pressed = cx
        .debug_bounds("bb-check")
        .expect("the pill is still drawn");
    assert!(
        (f32::from(pressed.origin.y) - f32::from(before.origin.y) - 1.).abs() < 0.01,
        "the design's press: 1 px down on touch down ({before:?} -> {pressed:?})"
    );
    ws.read_with(cx, |w, _| {
        assert!(
            w.shell.check_at.get().is_none(),
            "the check waits for the finger to lift"
        )
    });
    // release on the pill: the check runs, and the mock's answer is still on its way
    finger(cx, gpui::TouchPhase::Ended, at, at);
    draw(cx, &ws, (390., 844.));
    ws.read_with(cx, |w, _| {
        assert!(w.shell.check_at.get().is_some(), "the release ran Check me");
        assert!(
            w.reader.reading(),
            "the mock read is out, so the pill dims and says reading"
        );
    });
    // the mock's whole pace budget is 1.5 s; a step at a time until the run lands
    for _ in 0..6 {
        cx.executor().advance_clock(Duration::from_millis(400));
        cx.run_until_parked();
    }
    draw(cx, &ws, (390., 844.));
    ws.read_with(cx, |w, _| {
        assert!(!w.reader.reading(), "the read is done");
    });
    // the top bar has the count chip while the keyboard is up
    crate::delu_mobile::set_keyboard(320.);
    draw(cx, &ws, (390., 844.));
    assert!(cx.debug_bounds("phone-count").is_some(), "the count chip");
    assert!(
        cx.debug_bounds("phone-count-label").is_none(),
        "the count chip is the face alone at zero, not a word and no number (follow-up B1)"
    );
    assert!(
        cx.debug_bounds("phone-count-notice").is_none(),
        "no notice surface takes its place"
    );
    crate::delu_mobile::set_keyboard(0.);
}

/// The end notice is for a check that landed nothing. A streamed reply's notes arrive before the
/// stream ends, so counting them as "already there" made a check that landed two fresh notes end
/// by saying "nothing to add" (the owner's live run on the phone, 8 Dec 2026).
#[gpui::test]
fn a_streamed_check_that_lands_notes_does_not_say_nothing_to_add(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_text(
        cx,
        "# Parking\n\nEveryone hates sitting in traffic, and nobody has ever defended a parking lot in a town square. The evidence is all around us.\n",
    );
    draw(cx, &ws, (390., 844.));
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    // The mock's whole pace budget: the reply streams a note and then ends.
    for _ in 0..12 {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(300));
        cx.run_until_parked();
    }
    draw(cx, &ws, (390., 844.));
    ws.read_with(cx, |w, cx| {
        assert!(!w.reader.reading(), "the read is done");
        assert!(!w.reader.cards.is_empty(), "the check landed a note");
        assert!(
            !w.reader
                .status_text(cx, ws.entity_id())
                .contains("nothing to add"),
            "notes are the end of the check, not a phrase"
        );
    });
    crate::delu_mobile::set_keyboard(320.);
    draw(cx, &ws, (390., 844.));
    assert!(
        cx.debug_bounds("phone-count-label").is_some(),
        "above zero the chip says the comment count again (follow-up B1)"
    );
    crate::delu_mobile::set_keyboard(0.);
}

/// A finger that slides off Check me is not a tap: the pill comes back up and no read starts.
#[gpui::test]
fn phone_check_is_not_pressed_or_run_when_the_finger_slides_off(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_text(cx, "# Parking\n\nIt rained.\n");
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    let before = cx.debug_bounds("bb-check").expect("Check me is drawn");
    let at = before.center();
    assert!(finger(cx, gpui::TouchPhase::Started, at, at));
    let away = gpui::point(at.x + px(40.), at.y);
    finger(cx, gpui::TouchPhase::Moved, at, away);
    draw(cx, &ws, (390., 844.));
    let up = cx.debug_bounds("bb-check").expect("still drawn");
    assert_eq!(
        up.origin.y, before.origin.y,
        "the pill is back at rest while the finger is off it"
    );
    finger(cx, gpui::TouchPhase::Ended, at, away);
    draw(cx, &ws, (390., 844.));
    ws.read_with(cx, |w, _| {
        assert!(
            w.shell.check_at.get().is_none(),
            "no check from a slide-off"
        );
        assert!(!w.reader.reading());
    });
}

/// The keyboard toolbar's Delu mark is the check while the keyboard is up (the dock is under it).
/// Check me takes the keyboard down for the read (owner, 11 Dec 2026: the margin needs the
/// room), so the key goes with the toolbar; once the keyboard is down the dock's own check
/// key is back, and a second tap there stops the read, as the design's Check me does.
#[gpui::test]
fn phone_check_key_thinks_while_it_reads_and_a_second_tap_stops_it(cx: &mut TestAppContext) {
    use delu_doc::editor::core::{Pos, Selection};
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    crate::delu_mobile::set_keyboard(320.);
    let (ws, cx) = open_with_text(cx, "# Parking\n\nIt rained.\n");
    draw(cx, &ws, (390., 844.));
    ws.update_in(cx, |w, window, cx| {
        let ed = w.editor.clone().expect("the note is open");
        let focus = ed.read(cx).focus.clone();
        window.focus(&focus, cx);
        ed.update(cx, |e, cx| {
            let block = e.core.units().last().expect("the body").id;
            let end = e.core.text_of(block).map_or(0, |t| t.len());
            e.core.sel = Selection::caret(Pos::new(block, end));
            e.changed(window, cx);
        });
    });
    draw(cx, &ws, (390., 844.));
    let before = cx
        .debug_bounds("tb-check")
        .expect("the toolbar's Delu key is drawn");
    let at = before.center();
    assert!(
        finger(cx, gpui::TouchPhase::Started, at, at),
        "the touch layer claims a touch that starts on the Delu key"
    );
    draw(cx, &ws, (390., 844.));
    let pressed = cx.debug_bounds("tb-check").expect("the key is still drawn");
    assert!(
        (f32::from(pressed.origin.y) - f32::from(before.origin.y) - 1.).abs() < 0.01,
        "1 px down on touch down ({before:?} -> {pressed:?})"
    );
    finger(cx, gpui::TouchPhase::Ended, at, at);
    draw(cx, &ws, (390., 844.));
    ws.read_with(cx, |w, _| assert!(w.reader.reading()));
    assert!(
        cx.debug_bounds("kb-toolbar").is_none(),
        "Check me took the keyboard down: the toolbar (and its key) went with it"
    );
    // The IME is down now: the dock returns, its check key where the tap lands.
    crate::delu_mobile::set_keyboard(0.);
    cx.update(|window, _| window.refresh());
    draw(cx, &ws, (390., 844.));
    let again = cx
        .debug_bounds("bb-check")
        .expect("the dock's check key is back once the keyboard is down")
        .center();
    assert!(finger(cx, gpui::TouchPhase::Started, again, again));
    finger(cx, gpui::TouchPhase::Ended, again, again);
    draw(cx, &ws, (390., 844.));
    ws.read_with(cx, |w, _| {
        assert!(!w.reader.reading(), "the second tap stopped it");
        assert_eq!(w.reader.error(), Some("stopped"));
    });
    // The IME comes back: the dismissed toolbar returns with its key.
    crate::delu_mobile::set_keyboard(320.);
    cx.update(|window, _| window.refresh());
    draw(cx, &ws, (390., 844.));
    // hiding the keyboard takes the key away: its last box must not run a check from the text
    // under it (the layer clears the box when the toolbar is not drawn)
    let old = cx
        .debug_bounds("tb-check")
        .expect("the key is drawn")
        .center();
    crate::delu_mobile::set_keyboard(0.);
    cx.update(|window, _| window.refresh());
    draw(cx, &ws, (390., 844.));
    assert!(
        cx.debug_bounds("tb-check").is_none(),
        "the key is gone with the keyboard"
    );
    assert!(
        !finger(cx, gpui::TouchPhase::Started, old, old),
        "a touch on the text under the key is not the check's"
    );
    finger(cx, gpui::TouchPhase::Ended, old, old);
    draw(cx, &ws, (390., 844.));
    ws.read_with(cx, |w, _| {
        // the first tap's hop stamp is beside the point; a second check would be Reading again
        assert!(!w.reader.reading(), "no check runs from the key's last box");
        assert_eq!(w.reader.error(), Some("stopped"));
    });
}

/// Android's soft keyboard sends Return as a text commit (`commitText("\n")`), not a key event:
/// Gboard's Return reached the editor as `inserted="\n"` and `type_text` dropped the newline, so
/// nothing happened on the phone. The commit now runs the shared `enter` command the desktop
/// keymap binds, so the title, a list item and a code block answer as they do to a desktop Enter.
#[gpui::test]
fn phone_return_from_the_ime_runs_the_shared_enter_command(cx: &mut TestAppContext) {
    use crate::model::BlockKind;
    use delu_doc::editor::core::{Pos, Selection, TITLE};
    use gpui::EntityInputHandler as _;
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_text(
        cx,
        "# Parking\n\nRent lands on the tenants.\n\n- [ ] Buy milk.\n\n```rust\n  let x = 1;\n```\n",
    );
    draw(cx, &ws, (390., 844.));
    // The title: Return moves into the body, as the desktop key does, and keeps the title's text.
    // The first block holds text, so nothing is added.
    let before = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note is open").read(cx);
        e.core.doc.clone()
    });
    ws.update_in(cx, |w, window, cx| {
        let ed = w.editor.clone().expect("the note is open");
        let focus = ed.read(cx).focus.clone();
        window.focus(&focus, cx);
        ed.update(cx, |e, cx| {
            let end = e.core.doc.title.text.len();
            e.core.sel = Selection::caret(Pos::new(TITLE, end));
            e.replace_text_in_range(None, "\n", window, cx);
        });
    });
    draw(cx, &ws, (390., 844.));
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note is open").read(cx);
        assert_eq!(e.core.doc.title.text, "Parking", "the title keeps its text");
        assert_ne!(
            e.core.sel.head.block, TITLE,
            "Return in the title moves into the body"
        );
        assert_eq!(
            e.core.sel.head.block,
            e.core.units()[1].id,
            "the first block"
        );
        assert!(e.core.doc == before, "the note is unchanged");
        assert_eq!(e.core.sel.head.offset, 0, "the caret starts the block");
    });
    // A paragraph: Return makes the next paragraph and inserts no newline character.
    let body = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note is open").read(cx);
        e.core
            .units()
            .into_iter()
            .find(|u| {
                e.core
                    .text_of(u.id)
                    .is_some_and(|t| t.text == "Rent lands on the tenants.")
            })
            .map(|u| u.id)
            .expect("the paragraph")
    });
    ws.update_in(cx, |w, window, cx| {
        let ed = w.editor.clone().expect("the note is open");
        ed.update(cx, |e, cx| {
            let end = e.core.text_of(body).map_or(0, |t| t.len());
            e.core.sel = Selection::caret(Pos::new(body, end));
            e.replace_text_in_range(None, "\n", window, cx);
        });
    });
    draw(cx, &ws, (390., 844.));
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note is open").read(cx);
        let here = e
            .core
            .text_of(body)
            .map(|t| t.text.clone())
            .unwrap_or_default();
        assert_eq!(
            here, "Rent lands on the tenants.",
            "the paragraph keeps its text: no newline character was inserted"
        );
        assert_ne!(e.core.sel.head.block, body, "the caret is in a new block");
        assert_eq!(
            e.core
                .text_of(e.core.sel.head.block)
                .map(|t| t.text.clone())
                .unwrap_or_default(),
            "",
            "the new paragraph is empty"
        );
    });
    // A list item: Return splits it into the next item of the same kind, empty and undone.
    let todo = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note is open").read(cx);
        e.core
            .units()
            .into_iter()
            .find(|u| matches!(e.core.kind_of(u.id), Some(BlockKind::Todo { .. })))
            .map(|u| u.id)
            .expect("the list item")
    });
    ws.update_in(cx, |w, window, cx| {
        let ed = w.editor.clone().expect("the note is open");
        ed.update(cx, |e, cx| {
            let end = e.core.text_of(todo).map_or(0, |t| t.len());
            e.core.sel = Selection::caret(Pos::new(todo, end));
            e.replace_text_in_range(None, "\n", window, cx);
        });
    });
    draw(cx, &ws, (390., 844.));
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note is open").read(cx);
        assert_eq!(
            e.core
                .text_of(todo)
                .map(|t| t.text.clone())
                .unwrap_or_default(),
            "Buy milk.",
            "the list item keeps its words"
        );
        assert_ne!(e.core.sel.head.block, todo, "the caret is in the next item");
        assert!(
            matches!(
                e.core.kind_of(e.core.sel.head.block),
                Some(BlockKind::Todo { done: false })
            ),
            "the next item is a to-do, as the desktop Enter makes it"
        );
        assert_eq!(
            e.core
                .text_of(e.core.sel.head.block)
                .map(|t| t.text.clone())
                .unwrap_or_default(),
            "",
            "the next item is empty"
        );
    });
    // A code block: Return stays in the block and carries the line's indentation, as desktop does.
    let code = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note is open").read(cx);
        e.core
            .units()
            .into_iter()
            .find(|u| matches!(e.core.kind_of(u.id), Some(BlockKind::Code { .. })))
            .map(|u| u.id)
            .expect("the code block")
    });
    let (before, at) = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note is open").read(cx);
        let text = e
            .core
            .text_of(code)
            .map(|t| t.text.clone())
            .expect("the code's text");
        let at = text.find("x = 1;").expect("the code line") + "x = 1;".len();
        (text, at)
    });
    let blocks_before = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note is open")
            .read(cx)
            .core
            .units()
            .len()
    });
    ws.update_in(cx, |w, window, cx| {
        let ed = w.editor.clone().expect("the note is open");
        ed.update(cx, |e, cx| {
            e.core.sel = Selection::caret(Pos::new(code, at));
            e.replace_text_in_range(None, "\n", window, cx);
        });
    });
    draw(cx, &ws, (390., 844.));
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note is open").read(cx);
        let after = e
            .core
            .text_of(code)
            .map(|t| t.text.clone())
            .expect("the code's text");
        let line_start = before[..at].rfind('\n').map_or(0, |i| i + 1);
        let indent: String = before[line_start..at]
            .chars()
            .take_while(|c| *c == ' ' || *c == '\t')
            .collect();
        assert!(
            after[at..].starts_with(&format!("\n{indent}")),
            "the code's new line keeps the indent: {after:?}"
        );
        assert_eq!(
            e.core.sel.head.block, code,
            "the caret stays in the code block: the break is inside it"
        );
        assert_eq!(e.core.units().len(), blocks_before, "no block was added");
    });
}

// ---- QA 53: what Turn on Delu sends, and Back closing the guide (Web QA 53, 5 Dec 2026)

/// QA 53 step 5: after Turn on Delu, three proxy POSTs where one held action was expected. Two of
/// them are the automatic read that was due before the choice: its Jev decision (a provider call),
/// then the read. The held reply is one send, once. This counts all three on a typical note.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn confirming_sends_the_held_reply_once_and_the_read_that_was_due(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    const TEXT: &str = "# Parking\n\n\
Cities keep copying the same parking quota from each other and nobody checks the numbers, so \
every new café opens with more spaces than seats and the rent carries the bill for all of us.\n\
\n\
A second paragraph also has enough words for the reader's engine to consider it as a paragraph \
worth reading on its own, which keeps the note typical rather than special; it says nothing much, \
and that is the point of a typical note.\n";
    let (ws, cx) = open_with_text(cx, TEXT);
    draw(cx, &ws, (1360., 900.));
    let id = a_card(&ws, cx);
    ready_remote_as(&ws, cx, crate::delu_settings::Provider::OpenCodeGo);
    draw(cx, &ws, (1360., 900.));
    let (mock, http) = fake_bridge_http(&ws, cx);
    // the QA's window was focused; the test platform reports its window inactive
    ws.update(cx, |w, _| w.reader.window_active = true);

    // Replace most of a sentence and leave the paragraph while held: the engine settles it at once
    // (the caret moved on), which is the automatic read the sheet is holding when the reply goes.
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| {
            let ed = w.editor.clone().expect("editor");
            window.focus(&ed.read(cx).focus.clone(), cx);
        })
    });
    select_words(
        &ws,
        cx,
        "it says nothing much, and that is the point of a typical note",
    );
    cx.simulate_input(
        "the point of a typical note is that it says very little about anything at all",
    );
    draw(cx, &ws, (1360., 900.));
    select_words(&ws, cx, "Cities keep copying the same parking quota");
    // the paragraph left waits for the typing pause
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(400));
    for _ in 0..6 {
        draw(cx, &ws, (1360., 900.));
    }
    assert!(
        consent_open(&ws, cx),
        "the due read opened the sheet while held"
    );
    assert_eq!(
        consent_pending(&ws, cx),
        Some(crate::delu_consent::Action::AutoRead)
    );

    // Argue back while that read is due: the sheet holds the reply instead (the person's send).
    ws.update(cx, |w, cx| w.reader_reply(&id, "my own words", cx));
    assert_eq!(
        consent_pending(&ws, cx),
        Some(crate::delu_consent::Action::Reply {
            id: id.clone(),
            body: "my own words".to_owned(),
        })
    );
    let (calls_before, http_before) = (mock.calls(), http.seen().len());

    ws.update_in(cx, |w, window, cx| w.consent_confirm(window, cx));
    for _ in 0..12 {
        cx.run_until_parked();
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(250));
    }
    cx.run_until_parked();

    let seen = http.seen();
    assert_eq!(
        seen.len() - http_before,
        1,
        "one decision call for the read: {seen:?}"
    );
    assert!(
        seen.last().is_some_and(|r| r.url.contains("/systemone")),
        "the decision endpoint, and no other host: {seen:?}"
    );
    assert_eq!(
        mock.calls() - calls_before,
        2,
        "the held reply and the read, once each: no duplicate"
    );
    assert_eq!(
        (mock.calls() - calls_before) + (seen.len() - http_before),
        3,
        "the three sends of QA 53: the held reply, the decision for the due read, then the read"
    );
    ws.read_with(cx, |w, _| {
        let card = w
            .reader
            .cards
            .iter()
            .find(|c| c.id == id)
            .expect("the card the reply answered");
        assert_eq!(
            card.thread.iter().filter(|l| l.mine).count(),
            1,
            "the author's words join the thread once"
        );
    });
}

/// QA 53 finding 2: browser Back closes the top overlay first, as Esc and Android Back do. The
/// read-only guide is part of that order at every width (owner decision): the layer closes and the
/// Settings page under it stays, so Back does not step the route behind the guide.
#[gpui::test]
fn the_guide_closes_first_on_the_apps_back_order(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    for (w, h) in [(1440., 900.), (390., 844.)] {
        ws.update(cx, |w, cx| {
            // A note sheet left over from before Settings must not become a Settings layer.
            w.gx.note_connections = true;
            w.open_settings(Page::General, cx);
        });
        draw(cx, &ws, (w, h));
        assert!(
            !ws.read_with(cx, |w, _| w.nav_layer_open()),
            "{w}: the Settings page alone is no layer"
        );
        ws.update_in(cx, |w, window, cx| w.open_network_guide(window, cx));
        draw(cx, &ws, (w, h));
        assert!(
            ws.read_with(cx, |w, _| w.nav_layer_open()),
            "{w}: the guide is the layer Back closes"
        );
        ws.update_in(cx, |w, window, cx| w.nav_close_layer(window, cx));
        draw(cx, &ws, (w, h));
        assert!(
            ws.read_with(cx, |w, _| w.guide.is_none()),
            "{w}: Back closed the guide"
        );
        assert_eq!(
            ws.read_with(cx, |w, _| w.view),
            View::Settings,
            "{w}: and left the page under it"
        );
        assert_eq!(
            ws.read_with(cx, |w, _| w.settings_page),
            Page::General,
            "{w}: the page did not step behind the guide"
        );
        assert!(
            !ws.read_with(cx, |w, _| w.nav_layer_open()),
            "{w}: the layer is gone"
        );
        ws.update(cx, |w, _| w.gx.note_connections = false);
    }
}

// ---- QA 54 F1: nothing leaves the hold without Turn on Delu (Web QA 54, 5 Dec 2026)

/// QA 54 F1: after stray clicks on a shifted layout the Delu page showed another provider, a
/// cadence and a limit, and the top bar read idle instead of held. Every Delu control and the
/// Delu palette commands are exercised while held: none confirms consent, changes the stored
/// cadence, or sends. A provider switch is the one legitimate change: a local or keyless provider
/// has nothing to send, so the hold does not apply (the state QA 54 saw); switching back to the
/// keyed remote holds again, and only the sheet's Turn on Delu confirms.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn nothing_leaves_the_hold_without_turn_on_delu(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    use crate::delu_settings::Provider;

    // and a note in the old format, the only kind that takes notes under it
    let old = super::creation::old_note("Plan", delu_doc::model::Block::text("Words."));
    let (ws, cx) = open_files(
        cx,
        &[("Parking".into(), long_note()), ("Plan.xml".into(), old)],
    );
    let note_id = |cx: &mut VisualTestContext, rel: &str| {
        ws.read_with(cx, |w, _| {
            let e = w.entries.iter().find(|e| e.meta.rel == rel);
            e.map(|e| e.id.clone()).expect("the note is listed")
        })
    };
    let (parking, plan) = (note_id(cx, "Parking.md"), note_id(cx, "Plan.xml"));
    ws.update_in(cx, |w, window, cx| w.open(&parking, window, cx));
    draw(cx, &ws, (1360., 1700.));
    ready_remote(&ws, cx);
    // a second remote with a key: picking it must hold too, not drop the sheet
    cx.update(|_, app| {
        crate::delu_settings::save_test_key(app, Provider::OpenAi, "sk-test-000000000000");
    });
    draw(cx, &ws, (1360., 1700.));
    let (mock, http) = fake_bridge_http(&ws, cx);
    ws.update(cx, |w, cx| {
        w.open_settings(crate::settings::Page::Reader, cx)
    });
    for _ in 0..2 {
        draw(cx, &ws, (1360., 1700.));
    }

    let held = |cx: &mut VisualTestContext| ws.read_with(cx, |w, _| w.reader.consent_held);
    let sends = |_cx: &mut VisualTestContext| (mock.calls(), http.seen().len());
    let stored = || crate::settings::prefs().reader.cadence;
    let assert_still_held = |cx: &mut VisualTestContext, at: &str| {
        assert!(held(cx), "{at}: the hold is still on");
        let status = ws.read_with(cx, |w, cx| w.reader.status_text(cx, ws.entity_id()));
        assert!(
            status.contains(crate::delu_reader::state::say::PERMISSION),
            "{at}: the bar says the hold, not idle ({status})"
        );
        let (calls, http_seen) = sends(cx);
        assert_eq!((calls, http_seen), (0, 0), "{at}: nothing was sent");
    };
    let click = |cx: &mut VisualTestContext, name: &'static str, at: &str| {
        let b = cx
            .debug_bounds(name)
            .unwrap_or_else(|| panic!("{at}: {name} is drawn"));
        cx.simulate_click(b.center(), gpui::Modifiers::none());
        // Tall: the provider list and the rows push When and More below a 900 fold.
        draw(cx, &ws, (1360., 1700.));
    };

    let cadence_before = stored();
    // (whatever the saved cadence is, no control below may write it while held)

    // Settings cadence: each segment is the sheet's trigger, never a silent write.
    for (name, at) in [
        ("reader-cadence-paragraph", "settings Paragraph"),
        ("reader-cadence-five", "settings Every 5 minutes"),
        ("reader-cadence-ask", "settings Only when I ask"),
    ] {
        click(cx, name, at);
        assert!(consent_open(&ws, cx), "{at}: the sheet opens");
        assert_eq!(
            consent_pending(&ws, cx),
            None,
            "{at}: Review, nothing queued"
        );
        assert_eq!(
            stored(),
            cadence_before,
            "{at}: the stored cadence did not move"
        );
        assert_still_held(cx, at);
        ws.update(cx, |w, cx| w.consent_dismiss(cx));
        draw(cx, &ws, (1360., 1700.));
        assert_still_held(cx, at);
    }

    // The sheet's Not now writes nothing and leaves the hold.
    ws.update(cx, |_, cx| crate::delu_consent::review(cx));
    draw(cx, &ws, (1360., 1700.));
    super::read_the_sheet();
    click(cx, "consent-not-now", "sheet Not now");
    assert_eq!(stored(), cadence_before, "Not now keeps the stored cadence");
    assert_still_held(cx, "sheet Not now");
    // The caps and battery rows live behind More now.
    draw(cx, &ws, (1360., 1700.));
    click(
        cx,
        "reader-advanced",
        "Advanced disclosure on the Delu page",
    );

    // Limits, kinds, battery, the privacy block's Review and guide: settings, never consent.
    for (name, at) in [
        ("reader-less", "at most -"),
        ("reader-more", "at most +"),
        ("reader-battery", "battery switch"),
    ] {
        click(cx, name, at);
        assert_still_held(cx, at);
    }
    // The one hold line at the top carries Review: it opens the sheet, never confirms.
    click(cx, "reader-status-review", "status Review");
    assert!(consent_open(&ws, cx), "Review opens the sheet");
    assert_still_held(cx, "status Review");
    ws.update(cx, |w, cx| w.consent_dismiss(cx));
    draw(cx, &ws, (1360., 1700.));
    assert_still_held(cx, "status Review, dismissed");

    // Every listed provider row: a keyed remote keeps the hold; a local or keyless one has
    // nothing to send, so the hold does not apply (the QA 54 state); returning to the keyed
    // remote re-holds. The rows are the ones this build lists (`listed`, as the settings page
    // renders them: the dev fake server and the proxies are hidden here), and `click` panics
    // on a missing row, so a row that moves or renames fails here instead of passing with
    // zero checks (A16-02).
    let listed: Vec<Provider> = Provider::listed(crate::delu_settings::dev_options(
        &crate::settings::prefs().reader,
    ))
    .collect();
    let mut clicked = 0usize;
    // A row click only looks: the provider in use (and its hold) stands
    // whatever row is looked at, connected or not.
    let active = crate::settings::prefs().reader.provider;
    for p in listed.iter().copied() {
        let at = format!("provider {}", p.name());
        click(cx, p.name(), &at);
        clicked += 1;
        draw(cx, &ws, (1360., 1700.));
        assert_eq!(mock.calls(), 0, "{at}: nothing sent");
        assert!(http.seen().is_empty(), "{at}: nothing sent");
        assert!(held(cx), "{at}: the keyed remote in use still holds");
        if consent_open(&ws, cx) {
            ws.update(cx, |w, cx| w.consent_dismiss(cx));
            draw(cx, &ws, (1360., 1700.));
        }
        assert_eq!(
            crate::settings::prefs().reader.provider,
            active,
            "{at}: looking switched nothing"
        );
    }
    assert_eq!(
        clicked,
        listed.len(),
        "every listed provider row was exercised"
    );
    // back to the keyed remote (OpenAI, still listed): held again, with its sheet if a
    // key save opened it. The originally keyed Anthropic is hidden for now, so the
    // saved-hidden row rule no longer shows it once another provider is picked.
    let b = cx
        .debug_bounds(Provider::OpenAi.name())
        .expect("OpenAI row");
    cx.simulate_click(b.center(), gpui::Modifiers::none());
    draw(cx, &ws, (1360., 1700.));
    assert!(held(cx), "the keyed remote holds again");
    if consent_open(&ws, cx) {
        ws.update(cx, |w, cx| w.consent_dismiss(cx));
        draw(cx, &ws, (1360., 1700.));
    }
    let _ = fake_bridge_http(&ws, cx);

    // The Delu palette commands: Check me (both wordings) opens the sheet, never sends; nothing
    // else touches the hold.
    for cmd in crate::delu_palette::COMMANDS {
        let at = format!("palette {}", cmd.title);
        // Print note (slice 8) opens the system print panel over WebKit, which the test
        // platform cannot host (the process aborts); printing the user's own note never
        // touches the hold, so this loop skips it.
        if cmd.act == crate::delu_palette::Act::Print {
            continue;
        }
        // Keep window on top is offered where the platform keeps a window on top (macOS and
        // Windows); the palette lists no command it does not offer (`on_top::SUPPORTED`).
        if cmd.act == crate::delu_palette::Act::OnTop && !crate::on_top::SUPPORTED {
            continue;
        }
        ws.update(cx, |w, cx| w.show_view(crate::app::View::Doc, cx));
        // What acts on a note is run on one: New note has none until its first letter, and Delete
        // takes one away. New child note is offered on a note in the old format only.
        let on = ws.read_with(cx, |w, _| {
            if cmd.act == crate::delu_palette::Act::Child {
                return Some(plan.clone());
            }
            let kept = [&parking, &plan]
                .into_iter()
                .find(|id| w.entries.iter().any(|e| e.id == **id));
            let needs = cmd.ctx() != crate::delu_palette::CmdCtx::Always && w.current.is_none();
            needs.then(|| kept.expect("a note is left").clone())
        });
        if let Some(id) = on {
            ws.update_in(cx, |w, window, cx| w.open(&id, window, cx));
        }
        draw(cx, &ws, (1360., 1700.));
        let ran = cx.update(|window, cx| {
            ws.update(cx, |w, cx| {
                w.open_search(window, cx);
                w.search.update(cx, |f, cx| f.set_text(cmd.title, cx));
                let ix = w
                    .palette_rows(cx)
                    .iter()
                    .position(|r| matches!(r, crate::delu_palette::Row::Command(c) if crate::delu_palette::COMMANDS[*c].title == cmd.title));
                let Some(ix) = ix else { return false };
                w.run_palette_row(ix, window, cx);
                true
            })
        });
        draw(cx, &ws, (1360., 1700.));
        assert!(ran, "{at}: the command is in the palette");
        if consent_open(&ws, cx) {
            assert_still_held(cx, &at);
            ws.update(cx, |w, cx| w.consent_dismiss(cx));
            draw(cx, &ws, (1360., 1700.));
        } else {
            assert_still_held(cx, &at);
        }
    }

    assert!(held(cx), "after everything, the hold is still on");
    assert_eq!(
        stored(),
        cadence_before,
        "and the stored cadence never moved"
    );
    assert_eq!(
        (mock.calls(), http.seen().len()),
        (0, 0),
        "nothing was sent"
    );
}

/// The sheet asks for one yes and changes no setting: the saved cadence stays as it was.
#[gpui::test]
fn the_consent_sheet_leaves_the_saved_cadence_alone(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    use crate::delu_settings::Cadence;

    let (ws, cx) = open_with_text(cx, &long_note());
    draw(cx, &ws, (1360., 900.));
    ready_remote(&ws, cx);
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.reader.cadence = Cadence::OnAsk, cx)
    });
    draw(cx, &ws, (1360., 900.));
    ws.update(cx, |_, cx| crate::delu_consent::review(cx));
    draw(cx, &ws, (1360., 900.));
    assert!(
        ws.read_with(cx, |w, cx| w
            .reader
            .status_text(cx, ws.entity_id())
            .contains(crate::delu_reader::state::say::PERMISSION)),
        "the bar still describes the hold"
    );
    ws.update_in(cx, |w, window, cx| w.consent_confirm(window, cx));
    draw(cx, &ws, (1360., 900.));
    assert_eq!(crate::settings::prefs().reader.cadence, Cadence::OnAsk);
    assert!(!ws.read_with(cx, |w, _| w.reader.consent_held));
}

/// A toast never stands on the sheet: a press where the two meet is the sheet's, so the toast
/// does not take the keys.
#[gpui::test]
fn a_toast_stays_under_the_consent_sheet(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    // The sheet slides in on the wall clock; where it stands is what is measured here.
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_text(cx, &long_note());
    draw(cx, &ws, (390., 844.));
    ready_remote(&ws, cx);
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.reader.consent_declined = false, cx)
    });
    ws.update(cx, |_, cx| crate::delu_consent::review(cx));
    draw(cx, &ws, (360., 420.));
    draw(cx, &ws, (360., 420.));
    ws.update(cx, |w, cx| w.show_toast("Delu now uses a provider.", cx));
    draw(cx, &ws, (360., 420.));
    draw(cx, &ws, (360., 420.));
    let toast = cx.debug_bounds("toaster").expect("the toast is drawn");
    let sheet = cx.debug_bounds("consent-sheet").expect("the sheet is up");
    let both = toast.intersect(&sheet);
    assert!(
        both.size.width > px(0.) && both.size.height > px(0.),
        "the two meet here: {toast:?} {sheet:?}"
    );
    let before = cx.update(|window, cx| window.focused(cx));
    cx.simulate_click(both.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    assert_eq!(cx.update(|window, cx| window.focused(cx)), before);
    ws.update(cx, |w, cx| w.consent_dismiss(cx));
    crate::design::motion::set_test_level(None);
}

#[gpui::test]
fn the_consent_sheet_shows_more_below_on_a_short_phone(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    let (ws, cx) = open_with_text(cx, &long_note());
    draw(cx, &ws, (390., 844.));
    ready_remote(&ws, cx);
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.reader.consent_declined = false, cx)
    });
    ws.update(cx, |_, cx| crate::delu_consent::review(cx));
    draw(cx, &ws, (360., 420.));
    draw(cx, &ws, (360., 420.));
    assert!(
        cx.debug_bounds("consent-more-below").is_some(),
        "the more-below chevron is drawn while the body overflows"
    );
    assert!(
        cx.debug_bounds("consent-switch-off").is_some(),
        "the last line is drawn (below the fold, reachable by scroll)"
    );
    assert!(
        cx.debug_bounds("consent-turn-on").is_some(),
        "the pinned footer stays reachable"
    );
    ws.update(cx, |w, cx| w.consent_dismiss(cx));
}

/// A manual check that flags nothing shows no toast and leaves no phrase on the note: no
/// per-note phrase map and no timer. (Automatic reads stay silent, BRIEF 5.4.)
#[gpui::test]
fn a_manual_check_that_flags_nothing_says_so_and_leaves_no_phrase(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, "# Parking\n\nIt rained.\n");
    ws.update(cx, |w, _| w.reader.window_active = true);
    draw(cx, &ws, (390., 844.));
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    for _ in 0..6 {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(400));
        cx.run_until_parked();
    }
    draw(cx, &ws, (390., 844.));
    let titles = cx.update(|_, cx| crate::design::toast::titles(cx));
    assert!(
        !titles.iter().any(|t| t == "Nothing to add"),
        "nothing to add shows nothing: {titles:?}"
    );
    assert!(
        ws.read_with(cx, |w, cx| w
            .reader
            .status_text(cx, ws.entity_id())
            .contains("nothing to ask")),
        "the bar carries the nothing-new"
    );
    assert_eq!(
        ws.read_with(cx, |w, cx| w.reader.bar_status(cx, ws.entity_id()).word),
        "nothing new"
    );
    assert!(
        !ws.read_with(cx, |w, cx| w
            .reader
            .status_text(cx, ws.entity_id())
            .contains("nothing to add")),
        "a check that landed nothing left no phrase behind"
    );
    // The person asked, so the answer waits for them: it stays until the note changes.
    let word = |cx: &mut VisualTestContext| {
        ws.read_with(cx, |w, cx| w.reader.bar_status(cx, ws.entity_id()).word)
    };
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(60));
    cx.run_until_parked();
    assert_eq!(word(cx), "nothing new", "a minute later");
    ws.update_in(cx, |w, window, cx| {
        let ed = w.editor.clone().expect("editor");
        ed.update(cx, |e, _| e.core.insert_text(" Then it stopped."));
        w.reader_changed(window, cx);
        w.reader_sync_due(cx);
    });
    assert_eq!(ws.read_with(cx, |w, _| w.reader.nothing_until), 0);
    assert_ne!(word(cx), "nothing new", "the note changed");
}

/// Comments on the note change nothing: "nothing to add" is a normal result and shows nothing
/// (DESIGN.md). The status words say the check ended.
#[gpui::test]
fn a_check_that_lands_nothing_beside_a_comment_shows_no_toast(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, "# Parking\n\nIt rained.\n");
    ws.update(cx, |w, _| w.reader.window_active = true);
    draw(cx, &ws, (1440., 900.));
    own_comment_on(&ws, cx, "rained");
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    for _ in 0..6 {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(400));
        cx.run_until_parked();
    }
    draw(cx, &ws, (1440., 900.));
    let titles = cx.update(|_, cx| crate::design::toast::titles(cx));
    assert!(
        !titles.iter().any(|t| t == "Nothing to add"),
        "no toast: {titles:?}"
    );
    assert_eq!(
        ws.read_with(cx, |w, cx| w.reader.bar_status(cx, ws.entity_id()).word),
        "nothing new",
        "the bar says the check ended"
    );
}

/// The spec's fresh-install case: no provider connected makes no Delu read and shows the
/// connect state. The opener installs a test bridge, so drop it by syncing the real built
/// choice for the default no-provider prefs, then Check me.
#[gpui::test]
fn a_fresh_workspace_with_no_provider_makes_no_read(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(
        cx,
        "# Parking\n\nEveryone always loves this idea and nobody disagrees.\n",
    );
    ws.update(cx, |w, cx| {
        w.reader.window_active = true;
        w.reader.choice = None;
        w.reader_sync_client(cx);
    });
    draw(cx, &ws, (1280., 900.));
    let refusal = ws.read_with(cx, |w, _| w.reader.refusal.clone());
    assert_eq!(refusal.as_deref(), Some("Delu needs an AI."));
    assert!(!ws.read_with(cx, |w, _| w.reader.test_double));
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    for _ in 0..6 {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(400));
        cx.run_until_parked();
    }
    assert!(
        ws.read_with(cx, |w, _| w.reader.cards.is_empty()),
        "no provider connected, no Delu cards"
    );
    let titles = cx.update(|_, cx| crate::design::toast::titles(cx));
    assert!(
        titles.iter().any(|t| t == "Delu needs an AI."),
        "Check me shows the connect state: {titles:?}"
    );
}

/// Argue back with no provider connected: the refusal toast shows at once (as Check me
/// does), the send never starts, and no author reply is stored against it.
#[gpui::test]
fn argue_back_with_no_provider_toasts_the_refusal(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(
        cx,
        "# Parking\n\nEveryone always loves this idea and nobody disagrees with it at all.\n",
    );
    ws.update(cx, |w, _| w.reader.window_active = true);
    draw(cx, &ws, (1360., 900.));
    let id = super::a_card(&ws, cx);
    ws.update(cx, |w, cx| {
        w.reader.choice = None;
        w.reader_sync_client(cx);
    });
    let sent = ws.update(cx, |w, cx| w.reader_reply(&id, "Seats come first", cx));
    assert!(!sent, "the reply cannot start without a provider");
    let titles = cx.update(|_, cx| crate::design::toast::titles(cx));
    assert!(
        titles.iter().any(|t| t == "Delu needs an AI."),
        "Argue back shows the refusal: {titles:?}"
    );
    assert!(
        ws.read_with(cx, |w, _| w
            .reader
            .cards
            .first()
            .is_some_and(|c| c.thread.is_empty())),
        "nothing was stored against the unsent reply"
    );
}

/// The first ⌘Q with a half-typed own comment open saves the comment and
/// quits at once: the platform's close step (`simulate_close`, what a real
/// terminate or Dock quit runs through the window's should-close handler)
/// agrees on that first press, with no save-failed dialog held back.
#[gpui::test]
fn first_cmd_q_keeps_a_half_typed_comment_as_a_draft_and_quits(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(
        cx,
        "# Parking\n\nCities copy the same parking quota from each other and from the ferry town.\n",
    );
    draw(cx, &ws, (1440., 900.));
    let a_path = ws.read_with(cx, |w, _| w.reader.path.clone().expect("reader path"));
    // The note itself is unsaved too (an edit just made, nothing flushed).
    select_words(&ws, cx, "ferry town");
    cx.simulate_input("harbour town");
    select_words(&ws, cx, "parking quota");
    cx.simulate_keystrokes("cmd-shift-k");
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    assert!(
        ws.read_with(cx, |w, _| w.reader.editing.is_some()),
        "setup: box open"
    );
    ws.update(cx, |w, cx| {
        w.reader
            .note_field
            .update(cx, |f, cx| f.set_text("half typed words", cx));
    });
    cx.simulate_keystrokes("cmd-q");
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    let (bodies, confirm, unsaved) = ws.read_with(cx, |w, _| {
        let bodies: Vec<String> = w
            .reader
            .bridge
            .as_ref()
            .map(|b| {
                b.annotations(&a_path)
                    .iter()
                    .filter(|a| a.kind == delu_annot::Kind::Comment)
                    .map(|a| a.body.clone())
                    .collect()
            })
            .unwrap_or_default();
        (bodies, w.confirm.is_some(), w.unsaved)
    });
    assert!(
        bodies.is_empty(),
        "no comment is made without Done: {bodies:?}"
    );
    assert_eq!(
        drafted(&ws, cx),
        vec!["half typed words".to_owned()],
        "the half-typed comment is kept as its draft by the first ⌘Q"
    );
    assert!(!confirm, "no save-failed dialog holds the quit back");
    assert!(!unsaved, "the note's own edit was saved by the first ⌘Q");
    assert!(
        cx.simulate_close(),
        "the window agrees to close at the first ⌘Q, not the second"
    );
}

/// ⌘W with the comment box open closes the window at the first press, the
/// half-typed comment saved in its note.
#[gpui::test]
fn first_cmd_w_keeps_a_half_typed_comment_as_a_draft_and_closes(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(
        cx,
        "# Parking\n\nCities copy the same parking quota from each other and from the ferry town.\n",
    );
    draw(cx, &ws, (1440., 900.));
    let a_path = ws.read_with(cx, |w, _| w.reader.path.clone().expect("reader path"));
    let windows_before = cx.windows().len();
    select_words(&ws, cx, "parking quota");
    cx.simulate_keystrokes("cmd-shift-k");
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    assert!(
        ws.read_with(cx, |w, _| w.reader.editing.is_some()),
        "setup: box open"
    );
    ws.update(cx, |w, cx| {
        w.reader
            .note_field
            .update(cx, |f, cx| f.set_text("half typed words", cx));
    });
    cx.simulate_keystrokes("cmd-w");
    cx.run_until_parked();
    let bodies: Vec<String> = ws.read_with(cx, |w, _| {
        w.reader
            .bridge
            .as_ref()
            .map(|b| {
                b.annotations(&a_path)
                    .iter()
                    .filter(|a| a.kind == delu_annot::Kind::Comment)
                    .map(|a| a.body.clone())
                    .collect()
            })
            .unwrap_or_default()
    });
    assert!(
        bodies.is_empty(),
        "no comment is made without Done: {bodies:?}"
    );
    assert_eq!(
        drafted(&ws, cx),
        vec!["half typed words".to_owned()],
        "kept as its draft by the first ⌘W"
    );
    assert_eq!(
        cx.windows().len(),
        windows_before - 1,
        "the window closed at the first ⌘W"
    );
}

/// A half-typed edit of an existing own comment: ⌘Q saves the new words
/// and quits at the first press.
#[gpui::test]
fn first_cmd_q_saves_a_half_typed_edit_and_quits(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(
        cx,
        "# Parking\n\nCities copy the same parking quota from each other and from the ferry town.\n",
    );
    draw(cx, &ws, (1440., 900.));
    let a_path = ws.read_with(cx, |w, _| w.reader.path.clone().expect("reader path"));
    select_words(&ws, cx, "parking quota");
    cx.simulate_keystrokes("cmd-shift-k");
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    ws.update(cx, |w, cx| {
        w.reader
            .note_field
            .update(cx, |f, cx| f.set_text("first words", cx));
    });
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    let id = ws.read_with(cx, |w, _| {
        w.reader
            .cards
            .first()
            .map(|c| c.id.clone())
            .expect("the own card")
    });
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| w.reader_edit_note(&id, window, cx));
    });
    ws.update(cx, |w, cx| {
        w.reader
            .note_field
            .update(cx, |f, cx| f.set_text("edited words", cx));
    });
    cx.simulate_keystrokes("cmd-q");
    cx.run_until_parked();
    let bodies: Vec<String> = ws.read_with(cx, |w, _| {
        w.reader
            .bridge
            .as_ref()
            .map(|b| {
                b.annotations(&a_path)
                    .iter()
                    .filter(|a| a.kind == delu_annot::Kind::Comment)
                    .map(|a| a.body.clone())
                    .collect()
            })
            .unwrap_or_default()
    });
    assert_eq!(
        bodies,
        vec!["edited words".to_owned()],
        "the half-typed edit was saved by the first ⌘Q"
    );
    assert!(
        cx.simulate_close(),
        "and the window agrees to close at that press"
    );
}

/// A half-typed reply at ⌘Q stays unsent: quitting never sends a reply by
/// itself, and the quit still lands at the first press.
#[gpui::test]
fn first_cmd_q_with_a_half_typed_reply_sends_nothing_and_quits(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, &long_note());
    draw(cx, &ws, (1440., 900.));
    let id = super::a_card(&ws, cx);
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| w.reader_begin_reply(&id, window, cx));
    });
    ws.update(cx, |w, cx| {
        w.reader
            .reply_field
            .update(cx, |f, cx| f.set_text("argue words", cx));
    });
    cx.simulate_keystrokes("cmd-q");
    cx.run_until_parked();
    for _ in 0..20 {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(100));
        cx.run_until_parked();
        if !ws.read_with(cx, |w, _| w.reader.reading()) {
            break;
        }
    }
    let thread = ws.read_with(cx, |w, _| {
        w.reader
            .cards
            .iter()
            .find(|c| c.id == id)
            .map(|c| c.thread.len())
    });
    assert_eq!(
        thread,
        Some(0),
        "the half-typed reply was not sent by quitting"
    );
    assert!(
        cx.simulate_close(),
        "the window agrees to close at the first ⌘Q"
    );
}

/// PO-FINDINGS item 59: on the same note, ⌘⇧K must not replace a
/// half-typed edit of a comment. Beginning another note (or the same one
/// again) with words in the field saves those words in their own note
/// first.
#[gpui::test]
fn cmd_shift_k_keeps_a_half_typed_edit(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(
        cx,
        "# Parking\n\nCities copy the same parking quota from each other and from the ferry town.\n",
    );
    draw(cx, &ws, (1440., 900.));
    let a_path = ws.read_with(cx, |w, _| w.reader.path.clone().expect("reader path"));
    select_words(&ws, cx, "parking quota");
    cx.simulate_keystrokes("cmd-shift-k");
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    ws.update(cx, |w, cx| {
        w.reader
            .note_field
            .update(cx, |f, cx| f.set_text("first words", cx));
    });
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    let id = ws.read_with(cx, |w, _| {
        w.reader
            .cards
            .first()
            .map(|c| c.id.clone())
            .expect("the own card")
    });
    let bodies = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| {
        ws.read_with(cx, |w, _| {
            w.reader
                .bridge
                .as_ref()
                .map(|b| {
                    b.annotations(&a_path)
                        .iter()
                        .filter(|a| a.kind == delu_annot::Kind::Comment)
                        .map(|a| a.body.clone())
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default()
        })
    };
    // Half-type an edit, then ⌘⇧K on another selection (a fresh note there):
    // the edit's words survive in the first note.
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| w.reader_edit_note(&id, window, cx));
    });
    ws.update(cx, |w, cx| {
        w.reader
            .note_field
            .update(cx, |f, cx| f.set_text("half typed edit", cx));
    });
    // back in the editor, a new selection elsewhere, ⌘⇧K for a new note there
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| {
            if let Some(ed) = w.editor.clone() {
                let f = ed.read(cx).focus.clone();
                window.focus(&f, cx);
            }
        });
    });
    select_words(&ws, cx, "ferry town");
    cx.simulate_keystrokes("cmd-shift-k");
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    assert!(
        bodies(&ws, cx).iter().any(|b| b == "half typed edit"),
        "the half-typed edit was saved before ⌘⇧K replaced the field: {:?}",
        bodies(&ws, cx)
    );
    // And beginning the same note's edit again while its half-typed words
    // are in the field keeps those words in the field (the ⌘⇧K-on-its-mark
    // route goes through the same door).
    let kept_id = ws.read_with(cx, |w, _| {
        w.reader
            .cards
            .iter()
            .find(|c| c.body == "half typed edit")
            .map(|c| c.id.clone())
            .expect("the kept card")
    });
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| w.reader_edit_note(&kept_id, window, cx));
    });
    ws.update(cx, |w, cx| {
        w.reader
            .note_field
            .update(cx, |f, cx| f.set_text("half typed again", cx));
    });
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| w.reader_edit_note(&kept_id, window, cx));
    });
    let field = ws.read_with(cx, |w, cx| w.reader.note_field.read(cx).text.to_string());
    assert_eq!(
        field, "half typed again",
        "re-editing the same note keeps the words being typed"
    );
}

/// PO-FINDINGS 47/49/58/70: one word ("comments") and one number everywhere.
/// The count the bar, the pill and the card positions show includes your
/// own comments beside Delu's, so opening your own comment never changes
/// the total under the other cards.
#[gpui::test]
fn the_bar_counts_your_own_comments_with_delus(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, &long_note());
    draw(cx, &ws, (1440., 900.));
    own_comment_on(&ws, cx, "parking quota");
    let own_id = ws.read_with(cx, |w, _| {
        w.reader
            .cards
            .iter()
            .find(|c| c.is_own())
            .map(|c| c.id.clone())
            .expect("the own card")
    });
    // Not a_card: its wait is already satisfied by your own card. Press
    // Check me and wait for one of Delu's own cards to land.
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    for _ in 0..60 {
        cx.run_until_parked();
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(100));
        if ws.read_with(cx, |w, _| {
            !w.reader.reading() && w.reader.live().count() >= 1
        }) {
            break;
        }
    }
    draw(cx, &ws, (1440., 900.));
    let (total, delu_only) = ws.read_with(cx, |w, _| {
        (w.reader.comment_count(), w.reader.live().count())
    });
    assert!(delu_only >= 1, "the mock read landed Delu cards");
    assert_eq!(
        total,
        delu_only + 1,
        "your own comment counts beside Delu's"
    );
    let status = ws.read_with(cx, |w, cx| w.reader.status_text(cx, ws.entity_id()));
    assert!(
        status.contains(&format!("{total} comment")),
        "the bar's status counts the same set: {status}"
    );
    // Opening your own comment does not change the total.
    ws.update(cx, |w, _| w.reader.selected = Some(own_id));
    assert_eq!(
        ws.read_with(cx, |w, _| w.reader.comment_count()),
        total,
        "opening your own comment keeps the one count"
    );
    assert_eq!(
        crate::delu_mobile::bottom_bar::pill_text(total, "will read", 0),
        format!("{total} comments \u{b7} will read")
    );
}

/// BRIEF §4.3 for the author's own words: a comment whose quoted words are
/// gone is never silently dropped. It leaves the margin cards and stands
/// in the Detached list (with its words, for Re-attach or Delete).
pub(super) fn own_comment_on(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    quote: &str,
) -> String {
    select_words(ws, cx, quote);
    cx.simulate_keystrokes("cmd-shift-k");
    cx.run_until_parked();
    draw(cx, ws, (1440., 900.));
    ws.update(cx, |w, cx| {
        w.reader
            .note_field
            .update(cx, |f, cx| f.set_text("my own words", cx));
    });
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    draw(cx, ws, (1440., 900.));
    ws.read_with(cx, |w, _| {
        w.reader
            .cards
            .first()
            .map(|c| c.id.clone())
            .expect("the own card")
    })
}

/// The words of every unsent text the window holds (replies and comments not yet sent).
pub(super) fn drafted(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<String> {
    ws.read_with(cx, |w, _| w.reader.drafts.values().cloned().collect())
}

/// A comment of yours made and sent (Done), then opened again for rewriting (the keys on its words):
/// the field holds a note that exists, so keeping what is typed in it is a write into the
/// sidecar, and can fail. (A comment not yet sent is a draft and writes nothing there.)
#[cfg(unix)]
pub(super) fn reopen_own_comment(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    quote: &str,
) -> String {
    let id = own_comment_on(ws, cx, quote);
    select_words(ws, cx, quote);
    cx.simulate_keystrokes("cmd-shift-k");
    cx.run_until_parked();
    draw(cx, ws, (1440., 900.));
    id
}

pub(super) fn pump_sync(cx: &mut VisualTestContext) {
    for _ in 0..8 {
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(2));
        cx.run_until_parked();
    }
}

#[gpui::test]
fn an_own_comment_on_a_deleted_word_stands_in_the_detached_list(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(
        cx,
        "# Parking\n\nCities copy the same parking quota from each other and from the ferry town.\n",
    );
    draw(cx, &ws, (1440., 900.));
    let id = own_comment_on(&ws, cx, "quota");
    select_words(&ws, cx, "quota");
    cx.simulate_keystrokes("backspace");
    pump_sync(cx);
    draw(cx, &ws, (1440., 900.));
    let (in_cards, detached) = ws.read_with(cx, |w, _| {
        (
            w.reader.cards.iter().any(|c| c.id == id),
            w.reader
                .detached
                .iter()
                .map(|d| (d.id.clone(), d.body.clone()))
                .collect::<Vec<_>>(),
        )
    });
    assert!(!in_cards, "the comment is off the words it quoted");
    assert!(
        detached
            .iter()
            .any(|(d, b)| *d == id && b == "my own words"),
        "its words stand in the Detached list for Re-attach or Delete: {detached:?}"
    );
}

#[gpui::test]
fn an_own_comment_on_a_deleted_paragraph_stands_in_the_detached_list(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(
        cx,
        "# Parking\n\nCities copy the same parking quota from each other.\n\nA second paragraph stays.\n",
    );
    draw(cx, &ws, (1440., 900.));
    let id = own_comment_on(&ws, cx, "parking quota");
    select_words(
        &ws,
        cx,
        "Cities copy the same parking quota from each other.",
    );
    cx.simulate_keystrokes("backspace");
    pump_sync(cx);
    draw(cx, &ws, (1440., 900.));
    assert!(
        ws.read_with(cx, |w, _| w.reader.detached.iter().any(|d| d.id == id)),
        "a comment whose paragraph is gone stands in the Detached list"
    );
    assert!(
        ws.read_with(cx, |w, _| !w.reader.cards.iter().any(|c| c.id == id)),
        "and not as a margin card over nothing"
    );
}

/// BRIEF §4.3, the middle state: the paragraph changed but the quote is
/// still found there. The card stays, grey, saying the text changed.
#[gpui::test]
fn an_own_comment_with_a_word_deleted_inside_its_quote_stays_as_a_stale_card(
    cx: &mut TestAppContext,
) {
    let (ws, cx) = open_with_text(
        cx,
        "# Parking\n\nCities copy the same parking quota from each other and from the ferry town where the river bends.\n",
    );
    draw(cx, &ws, (1440., 900.));
    let id = own_comment_on(
        &ws,
        cx,
        "parking quota from each other and from the ferry town",
    );
    select_words(&ws, cx, "quota");
    cx.simulate_keystrokes("backspace");
    pump_sync(cx);
    draw(cx, &ws, (1440., 900.));
    let state = ws.read_with(cx, |w, _| {
        w.reader.cards.iter().find(|c| c.id == id).map(|c| c.state)
    });
    assert_eq!(
        state,
        Some(delu_annot::State::Stale),
        "the changed paragraph keeps its card, stale and visible (detached: {:?})",
        ws.read_with(cx, |w, _| w
            .reader
            .detached
            .iter()
            .map(|d| d.id.clone())
            .collect::<Vec<_>>())
    );
}

/// A file task still running at ⌘Q gets its bounded chance to land, then
/// the quit proceeds at that same press's retry — never a refusal toast
/// and a second press. The platform close check after the agreement
/// honours it even while the task has started again.
#[gpui::test]
fn quit_waits_bounded_for_a_file_task_then_quits(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(
        cx,
        "# Parking\n\nCities copy the same parking quota from each other and from the ferry town.\n",
    );
    draw(cx, &ws, (1440., 900.));
    let a_path = ws.read_with(cx, |w, _| w.reader.path.clone().expect("reader path"));
    select_words(&ws, cx, "parking quota");
    cx.simulate_keystrokes("cmd-shift-k");
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    ws.update(cx, |w, cx| {
        w.reader
            .note_field
            .update(cx, |f, cx| f.set_text("half typed words", cx));
    });
    // A file task is running; it lands a moment later (its guard drops
    // when the work finishes, as an import's does).
    let guard = ws
        .read_with(cx, |w, _| w.store.begin_file_task())
        .expect("the task starts");
    assert!(
        ws.read_with(cx, |w, _| w.store.file_task_busy()),
        "setup: busy"
    );
    let ex = cx.background_executor.clone();
    let _landing = ex.clone().spawn(async move {
        ex.timer(std::time::Duration::from_millis(300)).await;
        drop(guard);
    });
    cx.simulate_keystrokes("cmd-q");
    // The quit retries when the task lands (or at its bound); run the
    // executor past both without another press.
    for _ in 0..60 {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(100));
        cx.run_until_parked();
        if !ws.read_with(cx, |w, _| w.store.file_task_busy()) {
            break;
        }
    }
    cx.run_until_parked();
    let bodies: Vec<String> = ws.read_with(cx, |w, _| {
        w.reader
            .bridge
            .as_ref()
            .map(|b| {
                b.annotations(&a_path)
                    .iter()
                    .filter(|a| a.kind == delu_annot::Kind::Comment)
                    .map(|a| a.body.clone())
                    .collect()
            })
            .unwrap_or_default()
    });
    assert!(
        bodies.is_empty(),
        "no comment is made without Done: {bodies:?}"
    );
    assert_eq!(
        drafted(&ws, cx),
        vec!["half typed words".to_owned()],
        "kept once the task landed, no second press"
    );
    assert!(
        cx.simulate_close(),
        "the window agrees to close after the bounded wait"
    );
    // And the agreement holds even if a new file task has since started:
    // the platform check does not re-decide the settled press.
    let _again = ws
        .read_with(cx, |w, _| w.store.begin_file_task())
        .expect("another task");
    assert!(
        cx.simulate_close(),
        "the agreed close is not re-decided against a new task"
    );
}

/// On the phone shape (the glyph gutter, no margin column) the Detached
/// list is the comments sheet's last group: nothing floats over the
/// writing, and the group is drawn inside the sheet (390 px).
#[gpui::test]
fn the_detached_list_is_the_phone_sheets_last_group(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(
        cx,
        "# Parking\n\nCities copy the same parking quota from each other and from the ferry town.\n",
    );
    let lost = own_comment_on(&ws, cx, "quota");
    own_comment_on(&ws, cx, "ferry town");
    let live = ws.read_with(cx, |w, _| {
        w.reader
            .cards
            .iter()
            .find(|c| c.quote.contains("ferry town"))
            .map(|c| c.id.clone())
            .expect("the living card")
    });
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    select_words(&ws, cx, "quota");
    cx.simulate_keystrokes("backspace");
    pump_sync(cx);
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    assert!(
        ws.read_with(cx, |w, _| w.reader.detached.iter().any(|d| d.id == lost)),
        "setup: the comment is detached in state"
    );
    assert!(
        cx.debug_bounds("detached-list").is_none(),
        "no floating Detached box over the writing on the gutter shape"
    );
    // Open the comments sheet on the living card: the Detached group is
    // its last group, drawn inside it.
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| w.reader_select(Some(live), window, cx));
    });
    for _ in 0..6 {
        draw(cx, &ws, (390., 844.));
    }
    let sheet = cx
        .debug_bounds("touch-sheet")
        .expect("the comments sheet is up");
    let group = cx
        .debug_bounds("detached-list")
        .expect("the Detached group is drawn in the sheet");
    assert!(
        group.top() >= sheet.top() && group.bottom() <= sheet.bottom() + px(0.5),
        "the group sits inside the sheet: {group:?} in {sheet:?}"
    );
}

/// The picked detached entry is the same box as the unpicked one: picking
/// it (border and fill) must not shift its content right or drop its
/// buttons onto the bottom edge, and the R/D key hints ride only on the
/// picked entry's buttons.
#[gpui::test]
fn a_picked_detached_entry_keeps_the_unpicked_box(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(
        cx,
        "# Parking\n\nCities copy the same parking quota from each other and from the ferry town.\n",
    );
    let lost = own_comment_on(&ws, cx, "quota");
    draw(cx, &ws, (1440., 900.));
    draw(cx, &ws, (1440., 900.));
    select_words(&ws, cx, "quota");
    cx.simulate_keystrokes("backspace");
    pump_sync(cx);
    draw(cx, &ws, (1440., 900.));
    draw(cx, &ws, (1440., 900.));
    let before = cx
        .debug_bounds("detached-reattach")
        .expect("the detached entry's button is drawn");
    let group_before = cx.debug_bounds("detached-list").expect("its list is drawn");
    assert!(
        group_before.bottom() - before.bottom() >= px(14.),
        "unpicked: the buttons clear the bottom edge: {before:?} in {group_before:?}"
    );
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| w.reader_select(Some(lost), window, cx));
    });
    draw(cx, &ws, (1440., 900.));
    draw(cx, &ws, (1440., 900.));
    let after = cx
        .debug_bounds("detached-reattach")
        .expect("the picked entry's button is drawn");
    let group_after = cx.debug_bounds("detached-list").expect("its list is drawn");
    assert_eq!(
        after.left(),
        before.left(),
        "picked: the content keeps the unpicked left edge (was 7 px right)"
    );
    assert!(
        group_after.bottom() - after.bottom() >= px(14.),
        "picked: the buttons clear the bottom edge: {after:?} in {group_after:?}"
    );
    assert!(
        after.right() > before.right(),
        "picked: the R/D key hints widen the buttons only on the picked entry"
    );
}

/// With nothing living left to open the sheet on, the notes pill opens
/// the Detached list alone as the sheet, and its × shuts it.
#[gpui::test]
fn the_notes_pill_opens_the_detached_sheet_alone_on_a_phone(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(
        cx,
        "# Parking\n\nCities copy the same parking quota from each other and from the ferry town.\n",
    );
    let lost = own_comment_on(&ws, cx, "quota");
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    select_words(&ws, cx, "quota");
    cx.simulate_keystrokes("backspace");
    pump_sync(cx);
    draw(cx, &ws, (390., 844.));
    assert!(
        ws.read_with(cx, |w, _| {
            w.reader.detached.iter().any(|d| d.id == lost) && w.reader.cards.is_empty()
        }),
        "setup: only the detached note is left"
    );
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| w.reader_toggle_notes(window, cx));
    });
    for _ in 0..6 {
        draw(cx, &ws, (390., 844.));
    }
    let sheet = cx
        .debug_bounds("touch-sheet")
        .expect("the detached sheet is up");
    let group = cx.debug_bounds("detached-list").expect("its list is drawn");
    assert!(
        group.top() >= sheet.top() && group.bottom() <= sheet.bottom() + px(0.5),
        "the list sits inside the sheet: {group:?} in {sheet:?}"
    );
    cx.update(|window, cx| ws.update(cx, |w, cx| w.reader_close_detached_sheet(window, cx)));
    assert!(
        ws.read_with(cx, |w, _| !w.reader.sheet_alone),
        "and its × shuts it"
    );
}

/// Setup: a phone note whose only comment detached, the Detached-only
/// sheet open from the pill. Returns the lost comment's id.
fn phone_detached_sheet_open(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> String {
    let lost = own_comment_on(ws, cx, "quota");
    draw(cx, ws, (390., 844.));
    draw(cx, ws, (390., 844.));
    select_words(ws, cx, "quota");
    cx.simulate_keystrokes("backspace");
    pump_sync(cx);
    draw(cx, ws, (390., 844.));
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| w.reader_toggle_notes(window, cx));
    });
    for _ in 0..4 {
        draw(cx, ws, (390., 844.));
    }
    assert!(
        ws.read_with(cx, |w, _| w.reader.sheet_alone
            && w.reader.selected.is_none()),
        "setup: the detached-only sheet is open"
    );
    lost
}

fn text_focused(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> bool {
    cx.update(|window, cx| {
        let ed = ws.read(cx).editor.clone().expect("editor");
        ed.read(cx).focus.is_focused(window)
    })
}

/// Round 2: the Detached-only phone sheet is a layer like the card sheet:
/// Android Back, Esc and its own × all close it (Back must not leave the
/// note). It shows no chips, so the text has the keys while it is up and after.
#[gpui::test]
fn back_esc_and_close_close_the_detached_sheet_with_the_keys_in_the_text(cx: &mut TestAppContext) {
    // The sheet slides in on the wall clock; its × is pressed where it stands.
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_text(
        cx,
        "# Parking\n\nCities copy the same parking quota from each other and from the ferry town.\n",
    );
    phone_detached_sheet_open(&ws, cx);
    assert!(
        ws.read_with(cx, |w, _| w.nav_layer_open()),
        "the detached sheet is a Back layer"
    );
    assert!(text_focused(&ws, cx), "opening leaves the keys in the text");
    // Android system Back closes it in place.
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| w.android_back(window, cx));
    });
    cx.run_until_parked();
    draw(cx, &ws, (390., 844.));
    assert!(
        ws.read_with(cx, |w, _| !w.reader.sheet_alone && w.view == View::Doc),
        "Back closed the sheet and stayed on the note"
    );
    assert!(text_focused(&ws, cx), "and the text still has the keys");
    // Esc closes it too (reopen first).
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| w.reader_toggle_notes(window, cx));
    });
    for _ in 0..4 {
        draw(cx, &ws, (390., 844.));
    }
    assert!(
        ws.read_with(cx, |w, _| w.reader.sheet_alone),
        "setup: reopened"
    );
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    draw(cx, &ws, (390., 844.));
    assert!(
        ws.read_with(cx, |w, _| !w.reader.sheet_alone),
        "Esc closed the sheet"
    );
    assert!(text_focused(&ws, cx), "and the text still has the keys");
    // The × button closes it (reopen first).
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| w.reader_toggle_notes(window, cx));
    });
    for _ in 0..4 {
        draw(cx, &ws, (390., 844.));
    }
    assert!(
        ws.read_with(cx, |w, _| w.reader.sheet_alone),
        "setup: reopened again"
    );
    let close = cx.debug_bounds("sheet-close").expect("the × is drawn");
    cx.simulate_click(close.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    draw(cx, &ws, (390., 844.));
    assert!(
        ws.read_with(cx, |w, _| !w.reader.sheet_alone),
        "the × closed the sheet"
    );
    assert!(text_focused(&ws, cx), "and the text still has the keys");
    crate::design::motion::set_test_level(None);
}

/// PO-FINDINGS 80: R on a detached comment with nothing selected says
/// "Select new words in the note first" inside the entry itself, never
/// a bare "failed" in the header — and the line is still not failed
/// after D deletes the entry.
#[gpui::test]
fn reattach_without_a_selection_says_so_in_the_entry_not_failed(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(
        cx,
        "# Parking\n\nCities copy the same parking quota from each other and from the ferry town.\n",
    );
    own_comment_on(&ws, cx, "quota");
    select_words(&ws, cx, "quota");
    cx.simulate_keystrokes("backspace");
    pump_sync(cx);
    draw(cx, &ws, (1440., 900.));
    let entry = ws
        .read_with(cx, |w, _| w.reader.detached.first().map(|d| d.id.clone()))
        .expect("the detached entry");
    let ids = ws.read_with(cx, |w, _| w.reader.detached[0].all_ids());
    ws.update(cx, |w, _| {
        w.reader.detached_open = true;
        w.reader.selected = Some(entry.clone());
    });
    draw(cx, &ws, (1440., 900.));
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| w.reader_reattach_all(&ids, window, cx));
    });
    cx.run_until_parked();
    assert_eq!(
        ws.read_with(cx, |w, _| w.reader.detached_hint_id.clone()),
        Some(entry.clone()),
        "the hint belongs to the entry that was pressed"
    );
    assert_ne!(
        ws.read_with(cx, |w, cx| w.reader.bar_status(cx, ws.entity_id()).word),
        "failed",
        "no selection is never a failure in the header"
    );
    draw(cx, &ws, (1440., 900.));
    assert!(
        cx.debug_bounds("detached-entry-hint").is_some(),
        "the sentence stands in the entry"
    );
    // D afterwards: still not failed, and the hint's entry is gone.
    ws.update(cx, |w, cx| w.reader_delete_all(&ids, cx));
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    assert_ne!(
        ws.read_with(cx, |w, cx| w.reader.bar_status(cx, ws.entity_id()).word),
        "failed",
        "deleting the entry leaves no failed line behind"
    );
    assert!(
        ws.read_with(cx, |w, _| w.reader.detached.is_empty()),
        "the entry is deleted"
    );
}

/// On a phone the sheet covers the writing, so selecting words for
/// Re-attach cannot happen under it: tapping Re-attach with nothing
/// selected lets the sheet go ("Select the words it belongs to"), and
/// the selection bar's Attach here finishes the attach once the words
/// are chosen.
#[gpui::test]
fn reattach_on_a_phone_lets_the_sheet_go_and_attach_here_finishes(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(
        cx,
        "# Parking\n\nCities copy the same parking quota from each other and from the ferry town.\n",
    );
    let a_path = ws.read_with(cx, |w, _| w.reader.path.clone().expect("reader path"));
    phone_detached_sheet_open(&ws, cx);
    let ids = ws.read_with(cx, |w, _| w.reader.detached[0].all_ids());
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| w.reader_reattach_all(&ids, window, cx));
    });
    cx.run_until_parked();
    draw(cx, &ws, (390., 844.));
    assert!(
        ws.read_with(cx, |w, _| !w.reader.sheet_alone),
        "the sheet let go of the screen with nothing selected"
    );
    assert_eq!(
        ws.read_with(cx, |w, _| w.reader.reattach_pending.clone()),
        ids,
        "the entry is armed for Attach here"
    );
    let slots = crate::delu_mobile::selection::bar_slots(false, false, true, false);
    assert_eq!(
        slots.first(),
        Some(&crate::delu_mobile::selection::BarSlot::Item(
            crate::delu_mobile::selection::BarItem::AttachHere
        )),
        "the selection bar offers Attach here first while armed"
    );
    select_words(&ws, cx, "ferry town");
    let attached = ws.update(cx, |w, cx| w.reader_attach_pending(cx));
    assert!(attached, "Attach here attached to the selection");
    cx.run_until_parked();
    draw(cx, &ws, (390., 844.));
    assert!(
        ws.read_with(cx, |w, _| w.reader.detached.is_empty()
            && w.reader.reattach_pending.is_empty()),
        "the note is home and nothing stays armed"
    );
    let quote = ws.read_with(cx, |w, _| {
        w.reader
            .bridge
            .as_ref()
            .expect("the bridge")
            .annotations(&a_path)
            .iter()
            .find(|a| a.id.to_string() == ids[0])
            .map(|a| a.anchor.exact.clone())
    });
    assert_eq!(
        quote.as_deref(),
        Some("ferry town"),
        "anchored on the chosen words"
    );
}

/// On touch, Re-attach and Delete are full 44 px targets.
#[gpui::test]
fn the_detached_buttons_are_44_tall_on_touch(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_text(
        cx,
        "# Parking\n\nCities copy the same parking quota from each other and from the ferry town.\n",
    );
    phone_detached_sheet_open(&ws, cx);
    draw(cx, &ws, (390., 844.));
    for sel in ["detached-reattach", "detached-delete"] {
        let b = cx
            .debug_bounds(sel)
            .unwrap_or_else(|| panic!("{sel} is drawn"));
        assert!(
            b.size.height >= px(44.) - px(0.5),
            "{sel} is a 44 px target on touch: {b:?}"
        );
    }
    cx.update(|_window, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// PO-FINDINGS 63: at phone width the detached buttons are 44 px targets
/// even when the pointer is not coarse (the web build on a phone-sized
/// window reports a mouse): the phone layout, not the pointer, decides.
#[gpui::test]
fn the_detached_buttons_are_44_tall_at_phone_width_without_touch(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, false));
    let (ws, cx) = open_with_text(
        cx,
        "# Parking\n\nCities copy the same parking quota from each other and from the ferry town.\n",
    );
    phone_detached_sheet_open(&ws, cx);
    draw(cx, &ws, (390., 844.));
    for sel in ["detached-reattach", "detached-delete"] {
        let b = cx
            .debug_bounds(sel)
            .unwrap_or_else(|| panic!("{sel} is drawn"));
        assert!(
            b.size.height >= px(44.) - px(0.5),
            "{sel} is a 44 px target at phone width: {b:?}"
        );
    }
}

/// Makes the open note's comment sidecar unwritable (a full disk or a
/// read-only folder, transiently), as the navigation tests freeze a note
/// folder. The returned guard remembers the permissions and puts them back
/// on drop or `thaw` (a panic ends the test, not the freeze).
#[cfg(unix)]
fn sidecar_frozen(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> PermGuard {
    let ann_dir = ws.read_with(cx, |w, _| {
        let id = w.current.clone().expect("a note is open");
        let note = w
            .store
            .file_path(&w.store.key(&id))
            .expect("the note's path");
        note.parent()
            .expect("the note's folder")
            .join(".delu")
            .join("annotations")
    });
    let mut guard = PermGuard::new();
    if ann_dir.is_dir() {
        for e in std::fs::read_dir(&ann_dir).expect("the sidecar dir lists") {
            guard.freeze(&e.expect("a sidecar entry").path(), 0o444);
        }
        guard.freeze(&ann_dir, 0o555);
    }
    guard
}

/// A half-typed own comment whose sidecar write fails (disk full, folder
/// gone, no permission) is kept whole: the words stay in the box, the app
/// stays open behind the comment's own save-failed dialog (a comment is
/// what could not be saved, not the note), and Try again really writes
/// them. The first ⌘Q must not quit over lost words.
#[cfg(unix)]
#[gpui::test]
fn a_failed_comment_save_at_cmd_q_keeps_the_words_and_retries(cx: &mut TestAppContext) {
    let log = crate::leak_check::watch_log(&["Parking.md", "half typed words", "ferry town"]);
    let (ws, cx) = open_with_text(
        cx,
        "# Parking\n\nCities copy the same parking quota from each other and from the ferry town.\n",
    );
    draw(cx, &ws, (1440., 900.));
    let a_path = ws.read_with(cx, |w, _| w.reader.path.clone().expect("reader path"));
    reopen_own_comment(&ws, cx, "parking quota");
    assert!(
        ws.read_with(cx, |w, _| w.reader.editing.is_some()),
        "setup: box open"
    );
    ws.update(cx, |w, cx| {
        w.reader
            .note_field
            .update(cx, |f, cx| f.set_text("half typed words", cx));
    });
    let mut frozen = sidecar_frozen(&ws, cx);
    cx.simulate_keystrokes("cmd-q");
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    let (editing, field, dialog, body) = ws.read_with(cx, |w, cx| {
        let body = w
            .reader
            .bridge
            .as_ref()
            .map(|b| {
                b.annotations(&a_path)
                    .iter()
                    .map(|a| a.body.clone())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        (
            w.reader.editing.is_some(),
            w.reader.note_field.read(cx).text.to_string(),
            matches!(w.confirm, Some(crate::app::Confirm::CommentSaveFailed)),
            body,
        )
    });
    assert!(editing, "the box is still open with its note");
    assert_eq!(
        field, "half typed words",
        "the words are still in the field"
    );
    assert!(
        dialog,
        "the comment's own dialog answers the failed write, not the note's"
    );
    assert!(log.wrote("Delu local keeping failed"));
    assert!(
        !body.iter().any(|b| b == "half typed words"),
        "nothing was written: {body:?}"
    );
    // (No simulate_close here: asking the platform check would re-decide
    // the press and replace the retry action stored for the dialog.)
    // The disk frees up; Try again really tries again.
    frozen.thaw();
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| w.resolve_comment_failed(true, window, cx));
    });
    cx.run_until_parked();
    let body: Vec<String> = ws.read_with(cx, |w, _| {
        w.reader
            .bridge
            .as_ref()
            .map(|b| {
                b.annotations(&a_path)
                    .iter()
                    .map(|a| a.body.clone())
                    .collect()
            })
            .unwrap_or_default()
    });
    assert!(
        body.iter().any(|b| b == "half typed words"),
        "Try again wrote the words: {body:?}"
    );
    assert!(cx.simulate_close(), "and now the quit lands");
}

/// Giving up from that dialog is the author's by-choice discard: the quit
/// proceeds and the words are gone because the author said so ("Leave
/// without this comment").
#[cfg(unix)]
#[gpui::test]
fn giving_up_a_failed_comment_save_quits_anyway(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(
        cx,
        "# Parking\n\nCities copy the same parking quota from each other and from the ferry town.\n",
    );
    draw(cx, &ws, (1440., 900.));
    reopen_own_comment(&ws, cx, "parking quota");
    ws.update(cx, |w, cx| {
        w.reader
            .note_field
            .update(cx, |f, cx| f.set_text("half typed words", cx));
    });
    let mut frozen = sidecar_frozen(&ws, cx);
    cx.simulate_keystrokes("cmd-q");
    cx.run_until_parked();
    assert!(
        ws.read_with(cx, |w, _| matches!(
            w.confirm,
            Some(crate::app::Confirm::CommentSaveFailed)
        )),
        "setup: the comment's dialog is up"
    );
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| w.resolve_comment_failed(false, window, cx));
    });
    cx.run_until_parked();
    frozen.thaw();
    assert!(
        ws.read_with(cx, |w, _| w.reader.editing.is_none()),
        "the given-up words left with the author's say-so"
    );
    assert!(cx.simulate_close(), "Quit anyway from the dialog quits");
}

/// ⌘W with an unwritable sidecar: the window stays, the words stay, the
/// dialog answers; nothing is dropped on a failed write.
#[cfg(unix)]
#[gpui::test]
fn a_failed_comment_save_at_cmd_w_keeps_the_window_and_the_words(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(
        cx,
        "# Parking\n\nCities copy the same parking quota from each other and from the ferry town.\n",
    );
    draw(cx, &ws, (1440., 900.));
    let windows_before = cx.windows().len();
    reopen_own_comment(&ws, cx, "parking quota");
    ws.update(cx, |w, cx| {
        w.reader
            .note_field
            .update(cx, |f, cx| f.set_text("half typed words", cx));
    });
    let mut frozen = sidecar_frozen(&ws, cx);
    cx.simulate_keystrokes("cmd-w");
    cx.run_until_parked();
    frozen.thaw();
    assert_eq!(cx.windows().len(), windows_before, "the window stayed open");
    let field = ws.read_with(cx, |w, cx| w.reader.note_field.read(cx).text.to_string());
    assert_eq!(field, "half typed words", "the words are still there");
    assert!(
        ws.read_with(cx, |w, _| w.reader.editing.is_some()),
        "and the box is still the note being written"
    );
}

/// ⌘N (a switch to a new note) with an unwritable sidecar: the note does
/// not change under the half-typed words.
#[cfg(unix)]
#[gpui::test]
fn a_failed_comment_save_at_cmd_n_stays_on_the_note(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(
        cx,
        "# Parking\n\nCities copy the same parking quota from each other and from the ferry town.\n",
    );
    draw(cx, &ws, (1440., 900.));
    let here = ws.read_with(cx, |w, _| w.current.clone());
    reopen_own_comment(&ws, cx, "parking quota");
    ws.update(cx, |w, cx| {
        w.reader
            .note_field
            .update(cx, |f, cx| f.set_text("half typed words", cx));
    });
    let mut frozen = sidecar_frozen(&ws, cx);
    cx.simulate_keystrokes("cmd-n");
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    frozen.thaw();
    assert_eq!(
        ws.read_with(cx, |w, _| w.current.clone()),
        here,
        "still on the same note"
    );
    assert!(
        ws.read_with(cx, |w, _| w.reader.editing.is_some()),
        "its half-typed note is still open"
    );
}

/// ⌘⇧K on another note's words (its edit door, `reader_edit_note`):
/// when keeping the previous note's words fails, the field is not
/// replaced — the edit being written stays in the box.
#[cfg(unix)]
#[gpui::test]
fn cmd_shift_k_with_a_failed_save_keeps_the_edit_being_written(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(
        cx,
        "# Parking\n\nCities copy the same parking quota from each other and from the ferry town.\n",
    );
    draw(cx, &ws, (1440., 900.));
    let a_path = ws.read_with(cx, |w, _| w.reader.path.clone().expect("reader path"));
    let id = own_comment_on(&ws, cx, "parking quota");
    own_comment_on(&ws, cx, "ferry town");
    let other = ws.read_with(cx, |w, _| {
        w.reader
            .bridge
            .as_ref()
            .expect("the bridge")
            .annotations(&a_path)
            .iter()
            .find(|a| a.anchor.exact.contains("ferry town"))
            .map(|a| a.id.to_string())
            .expect("the ferry town note")
    });
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| w.reader_edit_note(&id, window, cx));
    });
    ws.update(cx, |w, cx| {
        w.reader
            .note_field
            .update(cx, |f, cx| f.set_text("half typed edit", cx));
    });
    let mut frozen = sidecar_frozen(&ws, cx);
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| w.reader_edit_note(&other, window, cx));
    });
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    frozen.thaw();
    let (editing, field, body) = ws.read_with(cx, |w, cx| {
        (
            w.reader.editing.clone(),
            w.reader.note_field.read(cx).text.to_string(),
            w.reader.bridge.as_ref().and_then(|b| {
                b.annotations(&a_path)
                    .iter()
                    .find(|a| a.id.to_string() == id)
                    .map(|a| a.body.clone())
            }),
        )
    });
    assert_eq!(
        editing.as_deref(),
        Some(id.as_str()),
        "still editing the same note"
    );
    assert_eq!(field, "half typed edit", "its words were not replaced");
    assert_eq!(
        body.as_deref(),
        Some("my own words"),
        "and nothing overwrote the stored note"
    );
}

/// A reply whose send cannot write (the sidecar is frozen) keeps its
/// words in the reply field and stays unsent.
#[cfg(unix)]
#[gpui::test]
fn a_reply_that_cannot_write_stays_in_its_field(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, &long_note());
    draw(cx, &ws, (1440., 900.));
    let id = super::a_card(&ws, cx);
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| w.reader_begin_reply(&id, window, cx));
    });
    ws.update(cx, |w, cx| {
        w.reader
            .reply_field
            .update(cx, |f, cx| f.set_text("argue words", cx));
    });
    let mut frozen = sidecar_frozen(&ws, cx);
    ws.update(cx, |w, cx| w.reader_submit_reply(cx));
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    let (card_failed, trouble) = ws.read_with(cx, |w, _| {
        (
            w.reader.card_failed.clone(),
            w.reader.error().map(str::to_owned),
        )
    });
    assert_eq!(
        card_failed,
        Some((id.clone(), true)),
        "the card carries the failure, with the field's retry hint"
    );
    assert_eq!(trouble, None, "and the Delu bar says nothing about it");
    assert!(
        cx.debug_bounds("card-save-failed").is_some(),
        "the line is drawn in the card"
    );
    frozen.thaw();
    let (replying, field, thread) = ws.read_with(cx, |w, cx| {
        (
            w.reader.replying.clone(),
            w.reader.reply_field.read(cx).text.to_string(),
            w.reader
                .cards
                .iter()
                .find(|c| c.id == id)
                .map(|c| c.thread.len()),
        )
    });
    assert_eq!(
        replying.as_deref(),
        Some(id.as_str()),
        "the reply box is still open"
    );
    assert_eq!(field, "argue words", "its words are still in the field");
    assert_eq!(thread, Some(0), "and nothing was stored against it");
}

/// Fair point that cannot be stored: the card says "Not saved." (no retry
/// hint — the button is the retry), the bar says nothing, and once the
/// folder writes again the same press lands and the line goes.
#[cfg(unix)]
#[gpui::test]
fn a_card_action_that_cannot_write_says_not_saved_in_its_card(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, &long_note());
    draw(cx, &ws, (1440., 900.));
    let id = super::a_card(&ws, cx);
    ws.update_in(cx, |w, window, cx| {
        w.reader_select(Some(id.clone()), window, cx)
    });
    draw(cx, &ws, (1440., 900.));
    let mut frozen = sidecar_frozen(&ws, cx);
    ws.update(cx, |w, cx| {
        w.reader_act(&id, crate::delu_reader::bridge::Action::Accept, cx)
    });
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    let (card_failed, trouble) = ws.read_with(cx, |w, _| {
        (
            w.reader.card_failed.clone(),
            w.reader.error().map(str::to_owned),
        )
    });
    assert_eq!(
        card_failed,
        Some((id.clone(), false)),
        "the card carries the failure"
    );
    assert_eq!(trouble, None, "and the Delu bar says nothing about it");
    assert!(
        cx.debug_bounds("card-save-failed").is_some(),
        "the line is drawn in the card"
    );
    frozen.thaw();
    ws.update(cx, |w, cx| {
        w.reader_act(&id, crate::delu_reader::bridge::Action::Accept, cx)
    });
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        ws.read_with(cx, |w, _| w.reader.card_failed.clone()),
        None,
        "the landed action clears the line"
    );
    assert!(
        cx.debug_bounds("card-save-failed").is_none(),
        "success says nothing"
    );
}

/// The comments are on screen but cannot take a change (their sync cannot
/// land: the sidecar is frozen and the commented words changed, so the
/// re-anchor write fails): one plain line where the comments are, saying
/// the changes are not saved, with Try again — not a toast, not the
/// failed-read face, and never "could not be opened" while cards show.
/// Try again recovers once the sidecar writes again.
#[cfg(unix)]
#[gpui::test]
fn unsaved_comment_changes_say_so_in_the_margin(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(
        cx,
        "# Parking\n\nCities copy the same parking quota from each other.\n",
    );
    draw(cx, &ws, (1440., 900.));
    assert!(
        cx.debug_bounds("comments-save-failed").is_none(),
        "setup: no line while the sidecar opens"
    );
    // A saved comment, then its sidecar frozen and the commented words
    // edited: the sync's re-anchor cannot land, so the comments cannot
    // be opened for this note until it can.
    select_words(&ws, cx, "parking quota");
    cx.simulate_keystrokes("cmd-shift-k");
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    cx.simulate_input("a kind word");
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    full_return_press(&ws, cx, (1440., 900.));
    let mut guard = sidecar_frozen(&ws, cx);
    let (block, _) = text_block(&ws, cx);
    let words = body_text(&ws, cx, block);
    let at = words.find("parking quota").expect("the words") + "parking quota".len();
    set_caret(&ws, cx, block, at);
    cx.simulate_input("s");
    pump_sync(cx);
    draw(cx, &ws, (1440., 900.));
    let (failed, trouble) = ws.read_with(cx, |w, _| {
        (
            w.reader.comments_trouble,
            w.reader.error().map(str::to_owned),
        )
    });
    assert_eq!(
        failed,
        CommentsTrouble::NotSaved,
        "the save failure is recorded"
    );
    assert_eq!(trouble, None, "the Delu bar says nothing about it");
    let line = cx
        .debug_bounds("comments-save-failed")
        .expect("one plain line stands where the comments are");
    assert!(
        line.origin.y > px(0.),
        "the line keeps the first card's top space, not the header's"
    );
    assert!(
        cx.debug_bounds("comments-open-failed").is_none(),
        "and it does not say the comments could not be opened"
    );
    guard.thaw();
    let retry = cx
        .debug_bounds("comments-save-failed-retry")
        .expect("Try again is drawn");
    cx.simulate_click(retry.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        ws.read_with(cx, |w, _| w.reader.comments_trouble),
        CommentsTrouble::None,
        "Try again landed the changes"
    );
    assert!(
        cx.debug_bounds("comments-save-failed").is_none(),
        "and the line went"
    );
}

/// The same on a phone: the notes pill opens the comments sheet onto the
/// one plain line (there are no cards to open it on).
#[cfg(unix)]
#[gpui::test]
fn comments_that_cannot_open_say_so_on_a_phone(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(
        cx,
        "# Parking\n\nCities copy the same parking quota from each other.\n",
    );
    draw(cx, &ws, (390., 844.));
    select_words(&ws, cx, "parking quota");
    cx.simulate_keystrokes("cmd-shift-k");
    cx.run_until_parked();
    draw(cx, &ws, (390., 844.));
    cx.simulate_input("a kind word");
    cx.run_until_parked();
    draw(cx, &ws, (390., 844.));
    full_return_press(&ws, cx, (390., 844.));
    let mut guard = sidecar_frozen(&ws, cx);
    let (block, _) = text_block(&ws, cx);
    let words = body_text(&ws, cx, block);
    let at = words.find("parking quota").expect("the words") + "parking quota".len();
    set_caret(&ws, cx, block, at);
    cx.simulate_input("s");
    pump_sync(cx);
    draw(cx, &ws, (390., 844.));
    assert_eq!(
        ws.read_with(cx, |w, _| w.reader.comments_trouble),
        CommentsTrouble::NotSaved,
        "setup: the save failure is recorded"
    );
    ws.update_in(cx, |w, window, cx| w.reader_toggle_notes(window, cx));
    cx.run_until_parked();
    draw(cx, &ws, (390., 844.));
    assert!(
        cx.debug_bounds("comments-save-failed").is_some(),
        "the sheet's one line says the changes are not saved"
    );
    guard.thaw();
}

/// Folded to the gutter (900 px: no sheet and no column line), the comments'
/// failure shows on the marker above the glyphs, in the worried Delu mark the
/// app's other failed states use; the line itself stays in the sheet.
#[gpui::test]
fn a_failed_comment_save_shows_on_the_gutter_marker(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(
        cx,
        "# Parking\n\nCities copy the same parking quota from each other.\n",
    );
    draw(cx, &ws, (900., 900.));
    assert!(
        cx.debug_bounds("comments-trouble").is_none(),
        "no marker while the comments are well"
    );
    ws.update(cx, |w, cx| {
        w.reader.comments_trouble = CommentsTrouble::NotSaved;
        if let Some(m) = w.reader.margin.clone() {
            m.update(cx, |_, cx| cx.notify());
        }
        cx.notify();
    });
    draw(cx, &ws, (900., 900.));
    assert!(
        cx.debug_bounds("comments-trouble").is_some(),
        "the marker carries the failed save"
    );
    assert!(
        cx.debug_bounds("comments-save-failed").is_none(),
        "the line itself is not drawn in the gutter"
    );
}

/// A stored comment's card on `block`, as the reader's sync leaves it (the
/// gutter's placement needs exact tiles, not the model's guess at anchors).
fn a_comment_card_on(ws: &Entity<Workspace>, cx: &mut VisualTestContext, id: &str, block: u64) {
    use delu_annot::{Anchor, Annotation, Author, Kind};
    let a = Annotation::new(
        id,
        "gutter-note",
        Kind::Comment,
        Author::User,
        Anchor {
            exact: "words".into(),
            prefix: String::new(),
            suffix: String::new(),
            start: 0,
            end: 5,
            block_hash: None,
        },
        0,
    );
    let mut c = crate::delu_reader::state::Card::from_annotation(&a, &|_| None);
    c.block = Some(block);
    ws.update(cx, |w, cx| {
        w.reader.cards.push(c);
        if let Some(m) = w.reader.margin.clone() {
            m.update(cx, |_, cx| cx.notify());
        }
        cx.notify();
    });
}

/// Drops every comment and its trouble line.
fn clear_comments(ws: &Entity<Workspace>, cx: &mut VisualTestContext) {
    ws.update(cx, |w, cx| {
        w.reader.cards.clear();
        w.reader.comments_trouble = CommentsTrouble::None;
        if let Some(m) = w.reader.margin.clone() {
            m.update(cx, |_, cx| cx.notify());
        }
        cx.notify();
    });
}

/// The comments' failure, as a failed open or save records it.
fn comment_trouble(ws: &Entity<Workspace>, cx: &mut VisualTestContext, trouble: CommentsTrouble) {
    ws.update(cx, |w, cx| {
        w.reader.comments_trouble = trouble;
        if let Some(m) = w.reader.margin.clone() {
            m.update(cx, |_, cx| cx.notify());
        }
        cx.notify();
    });
}

/// The painted top of a block's row, in window coordinates.
fn block_top(ws: &Entity<Workspace>, cx: &mut VisualTestContext, block: u64) -> f32 {
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        f32::from(
            e.block_bounds
                .borrow()
                .get(&crate::model::BlockId(block))
                .copied()
                .expect("the block was laid out")
                .top(),
        )
    })
}

/// Each comment's tile top against its block's top, for the tiles drawn.
fn tile_offsets(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    comments: &[(String, u64)],
) -> Vec<(String, Option<f32>)> {
    comments
        .iter()
        .map(|(id, block)| {
            let name = format!("glyph-tile-{id}");
            let tile = cx
                .update(|window, _| window.debug_bounds(&name))
                .map(|b| f32::from(b.top()));
            (id.clone(), tile.map(|t| t - block_top(ws, cx, *block)))
        })
        .collect()
}

/// The scroll that brings the first line's tile to `at` px from the pane's top.
fn scroll_first_line_to(ws: &Entity<Workspace>, cx: &mut VisualTestContext, first: u64, at: f32) {
    let delta = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        let top = e
            .block_bounds
            .borrow()
            .get(&crate::model::BlockId(first))
            .map(|b| f32::from(b.top()))
            .expect("the first line is laid out");
        top - at - f32::from(e.page.scroll_top_px())
    });
    ws.update(cx, |w, cx| {
        let ed = w.editor.clone().expect("the note");
        ed.update(cx, |e, cx| {
            e.page.scroll_by(px(delta));
            cx.notify();
        });
    });
}

/// Back to the page's top.
fn scroll_to_top(ws: &Entity<Workspace>, cx: &mut VisualTestContext) {
    ws.update(cx, |w, cx| {
        let ed = w.editor.clone().expect("the note");
        ed.update(cx, |e, cx| {
            e.page.scroll_to(gpui::ListOffset {
                item_ix: 0,
                offset_in_item: px(0.),
            });
            cx.notify();
        });
    });
}

/// The comments' failure marker is chrome over the glyph gutter, never a row of it: a
/// tile keeps its paragraph's top at 700, 900 and 1020, at the page's top and scrolled
/// (even when it lies under the marker), with one comment, five close together or one
/// on the first line. Only the stacking rule may move a tile, and it is tested below.
#[gpui::test]
fn the_gutter_marker_takes_no_room_from_the_tiles(cx: &mut TestAppContext) {
    // long enough that any paragraph can be scrolled to the top
    let mut text = String::from("# Parking\n");
    for i in 0..30 {
        text.push_str(&format!("\nParagraph {i} about parking quotas and rent.\n"));
    }
    let (ws, cx) = open_with_text(cx, &text);
    let blocks: Vec<u64> = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        e.core
            .units()
            .into_iter()
            .filter(|u| u.text)
            .map(|u| u.id.0)
            .collect()
    });
    // block 3 is the third paragraph: the one a scroll brings to the top
    let cases: [(&str, usize, &[&str]); 3] = [
        ("one comment", 3, &["one"]),
        (
            "five comments",
            3,
            &["five-0", "five-1", "five-2", "five-3", "five-4"],
        ),
        ("first line", 1, &["first"]),
    ];
    for &(w, h) in &[(700., 900.), (900., 900.), (1020., 900.)] {
        for (name, block_ix, ids) in cases {
            for scrolled in [false, true] {
                clear_comments(&ws, cx);
                draw(cx, &ws, (w, h));
                if scrolled {
                    // the first line's tile lies under the marker: top + 26 > marker top
                    scroll_first_line_to(&ws, cx, blocks[block_ix], 44.);
                } else {
                    scroll_to_top(&ws, cx);
                }
                draw(cx, &ws, (w, h));
                let comments: Vec<(String, u64)> = ids
                    .iter()
                    .map(|id| (id.to_string(), blocks[block_ix]))
                    .collect();
                for (id, block) in &comments {
                    a_comment_card_on(&ws, cx, id, *block);
                }
                draw(cx, &ws, (w, h));
                let plain = tile_offsets(&ws, cx, &comments);
                assert!(
                    plain.iter().any(|(_, o)| o.is_some()),
                    "{w} {name}: the tiles are drawn"
                );
                comment_trouble(&ws, cx, CommentsTrouble::NotSaved);
                draw(cx, &ws, (w, h));
                let marker = cx
                    .debug_bounds("comments-trouble")
                    .unwrap_or_else(|| panic!("{w} {name}: the marker is drawn"));
                let trouble = tile_offsets(&ws, cx, &comments);
                assert_eq!(
                    plain, trouble,
                    "{w} {name} scrolled={scrolled}: the marker moved a tile"
                );
                if scrolled {
                    let first = cx
                        .update(|window, _| window.debug_bounds(&format!("glyph-tile-{}", ids[0])))
                        .unwrap_or_else(|| panic!("{w} {name}: the first tile is drawn"));
                    assert!(
                        first.top() < marker.bottom() && first.bottom() > marker.top(),
                        "{w} {name}: the first tile lies under the marker: {first:?} {marker:?}"
                    );
                }
                comment_trouble(&ws, cx, CommentsTrouble::None);
            }
        }
    }
}

/// The other failure: nothing could be loaded (the bridge would not open).
/// The line says the comments could not be opened, never that a change was
/// not saved, and Try again clears it once the open succeeds.
#[gpui::test]
fn comments_that_cannot_open_say_so_in_the_margin(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(
        cx,
        "# Parking\n\nCities copy the same parking quota from each other.\n",
    );
    draw(cx, &ws, (1440., 900.));
    // The state the Bridge::open sites record: nothing was loaded.
    ws.update(cx, |w, cx| {
        w.reader.comments_trouble = CommentsTrouble::NotOpened;
        if let Some(m) = w.reader.margin.clone() {
            m.update(cx, |_, cx| cx.notify());
        }
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    assert!(
        cx.debug_bounds("comments-open-failed").is_some(),
        "the line says the comments could not be opened"
    );
    assert!(
        cx.debug_bounds("comments-save-failed").is_none(),
        "and it does not say a change was not saved"
    );
    let retry = cx
        .debug_bounds("comments-open-failed-retry")
        .expect("Try again is drawn");
    cx.simulate_click(retry.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        ws.read_with(cx, |w, _| w.reader.comments_trouble),
        CommentsTrouble::None,
        "the successful open cleared the line"
    );
    assert!(
        cx.debug_bounds("comments-open-failed").is_none(),
        "and the line went"
    );
}

/// The author's highlight with their comment on the same words, both
/// lost: one Detached entry, the comment under the quote, acting on both.
#[gpui::test]
fn a_highlight_and_its_comment_detach_as_one_entry(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(
        cx,
        "# Parking\n\nCities copy the same parking quota from each other and from the ferry town.\n",
    );
    draw(cx, &ws, (1440., 900.));
    select_words(&ws, cx, "parking quota");
    cx.simulate_keystrokes("cmd-shift-y");
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    select_words(&ws, cx, "parking quota");
    cx.simulate_keystrokes("cmd-shift-k");
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    ws.update(cx, |w, cx| {
        w.reader
            .note_field
            .update(cx, |f, cx| f.set_text("my own words", cx));
    });
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    let (hl, cm) = ws.read_with(cx, |w, _| {
        assert_eq!(
            w.reader.highlights.len(),
            1,
            "setup: the highlight is there"
        );
        assert_eq!(w.reader.cards.len(), 1, "setup: the comment card is there");
        (
            w.reader.highlights[0].id.clone(),
            w.reader.cards[0].id.clone(),
        )
    });
    select_words(&ws, cx, "parking quota");
    cx.simulate_keystrokes("backspace");
    pump_sync(cx);
    draw(cx, &ws, (1440., 900.));
    let detached = ws.read_with(cx, |w, _| w.reader.detached.clone());
    assert_eq!(detached.len(), 1, "one entry for the pair: {detached:?}");
    let item = &detached[0];
    assert_eq!(item.quote, "parking quota");
    assert_eq!(
        item.body, "my own words",
        "the comment stands under the quote"
    );
    assert!(
        item.all_ids().contains(&hl) && item.all_ids().contains(&cm),
        "the entry carries both notes: {:?}",
        item.all_ids()
    );
    // Re-attach acts on both: select living words and re-attach the entry.
    select_words(&ws, cx, "ferry town");
    let ids = item.all_ids().to_vec();
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| w.reader_reattach_all(&ids, window, cx));
    });
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    assert!(
        ws.read_with(cx, |w, _| w.reader.detached.is_empty()),
        "both notes left the Detached list together"
    );
}

/// The author's highlight is their own too: delete its words and it
/// stands in the Detached list, never gone without a way back.
#[gpui::test]
fn an_own_highlight_on_deleted_words_stands_in_the_detached_list(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(
        cx,
        "# Parking\n\nCities copy the same parking quota from each other and from the ferry town.\n",
    );
    draw(cx, &ws, (1440., 900.));
    select_words(&ws, cx, "ferry town");
    cx.simulate_keystrokes("cmd-shift-y");
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    assert!(
        ws.read_with(cx, |w, _| !w.reader.highlights.is_empty()),
        "setup: the highlight is on the words"
    );
    select_words(&ws, cx, "ferry town");
    cx.simulate_keystrokes("backspace");
    pump_sync(cx);
    draw(cx, &ws, (1440., 900.));
    assert!(
        ws.read_with(cx, |w, _| !w.reader.detached.is_empty()),
        "the deleted highlight stands in the Detached list"
    );
}
/// On this computer at 1440, light and dark, in every probe state: found (with sizes
/// in the picker data), not found, found with no models, a custom server, and probing.
/// The web build cannot reach a loopback server, so this native render is the picture:
/// each state draws its status line, Try again where it belongs, and no fake Test.
#[gpui::test]
fn on_this_computer_states_draw_at_1440(cx: &mut TestAppContext) {
    use crate::delu_settings::{LocalKind, Provider};

    let (ws, cx) = open_with_text(cx, &long_note());
    draw(cx, &ws, (1440., 900.));
    ws.update(cx, |w, cx| {
        w.open_settings(crate::settings::Page::Reader, cx)
    });
    draw(cx, &ws, (1440., 900.));
    let was_dark = crate::theme::dark();

    let info = |id: &str, size: Option<u64>| delu_llm::LocalModelInfo {
        id: id.to_owned(),
        size_bytes: size,
        context_length: None,
        chat: None,
    };
    let states: Vec<(
        &str,
        Option<delu_llm::DiscoveredLocalServer>,
        LocalKind,
        &str,
        bool,
    )> = vec![
        (
            "found",
            Some(delu_llm::DiscoveredLocalServer {
                kind: delu_llm::LocalServerKind::Ollama,
                root: delu_llm::OLLAMA_ROOT.into(),
                models: vec![
                    info("llama3.1:8b", Some(4_661_222_400)),
                    info("qwen2.5:7b", None),
                ],
                online: Vec::new(),
            }),
            LocalKind::Ollama,
            "llama3.1:8b",
            false,
        ),
        ("not found", None, LocalKind::Custom, "", false),
        (
            "no models",
            Some(delu_llm::DiscoveredLocalServer {
                kind: delu_llm::LocalServerKind::LmStudio,
                root: delu_llm::LMSTUDIO_ROOT.into(),
                models: vec![],
                online: Vec::new(),
            }),
            LocalKind::LmStudio,
            "",
            true,
        ),
        (
            "custom",
            Some(delu_llm::DiscoveredLocalServer {
                kind: delu_llm::LocalServerKind::Custom,
                root: "http://127.0.0.1:8080/v1".into(),
                models: vec![info("local-model", Some(2_000_000_000))],
                online: Vec::new(),
            }),
            LocalKind::Custom,
            "local-model",
            false,
        ),
    ];
    for (name, found, kind, model, no_models) in states {
        for dark in [false, true] {
            crate::theme::set_dark(dark);
            let found_now = found.clone();
            let kind_now = kind;
            let model_now = model.to_owned();
            ws.update(cx, |w, cx| {
                w.set_pref(
                    |p| {
                        p.reader.provider = Provider::OnThisComputer;
                        p.reader.local_kind = kind_now;
                        p.reader.local_address = if kind_now == LocalKind::Custom {
                            "http://127.0.0.1:8080/v1".into()
                        } else {
                            String::new()
                        };
                        p.reader.model = model_now;
                    },
                    cx,
                );
            });
            // Try again draws only with nothing settled to show: not found, or a
            // found server with no models yet. A found server with models hides it.
            let settled = found_now.as_ref().is_some_and(|f| !f.models.is_empty());
            cx.update(|_, app| {
                crate::delu_settings::seed_local_probe(app, found_now);
            });
            draw(cx, &ws, (1440., 900.));
            let status = cx
                .debug_bounds("reader-local-status")
                .unwrap_or_else(|| panic!("{name} dark={dark}: the probe status draws"));
            assert!(status.size.width > px(0.), "{name}: status has room");
            assert_eq!(
                cx.debug_bounds("reader-local-retry").is_some(),
                !settled,
                "{name} dark={dark}: Try again only when nothing is settled"
            );
            // The custom address sits behind its toggle: the field and Use draw
            // only while a custom address is in use (or the section was opened).
            assert!(
                cx.debug_bounds("reader-local-custom-toggle").is_some(),
                "{name} dark={dark}: the custom toggle draws"
            );
            assert_eq!(
                cx.debug_bounds("reader-local-use").is_some(),
                kind_now == LocalKind::Custom,
                "{name} dark={dark}: the custom field draws only for a custom address"
            );
            assert!(
                cx.debug_bounds("reader-test").is_none(),
                "{name}: no fake Test button anywhere"
            );
            // No models line of its own: the status line carries it, and the model
            // field stays hidden until a server with models answers.
            assert!(
                cx.debug_bounds("reader-local-no-models").is_none(),
                "{name} dark={dark}: no separate no-models line"
            );
            // One choice draws plain text (review B2), more draw the menu:
            // the menu trigger appears only when the choices pass one.
            let multi = found.as_ref().is_some_and(|f| {
                let mut ids: Vec<&str> = f.models.iter().map(|m| m.id.as_str()).collect();
                if !model.is_empty() && !ids.contains(&model) {
                    ids.push(model);
                }
                ids.len() > 1
            });
            assert_eq!(
                cx.debug_bounds("reader-model").is_some(),
                settled && !no_models && multi,
                "{name} dark={dark}: the model menu draws only with more than one choice to pick"
            );
        }
    }
    // Probing: status draws, Try again does not.
    crate::theme::set_dark(false);
    cx.update(|_, app| crate::delu_settings::seed_local_probing(app));
    draw(cx, &ws, (1440., 900.));
    assert!(cx.debug_bounds("reader-local-status").is_some());
    assert!(
        cx.debug_bounds("reader-local-retry").is_none(),
        "no Try again while looking"
    );
    crate::theme::set_dark(was_dark);
}

/// First open with nothing saved: the default kind is Custom with an empty
/// address, which must read as discovery's states (looking, not found, found),
/// never as a refused saved address. The custom field stays closed until an
/// address is actually saved.
#[gpui::test]
fn first_open_local_states(cx: &mut TestAppContext) {
    use crate::delu_settings::{LocalKind, Provider};

    let (ws, cx) = open_with_text(cx, &long_note());
    draw(cx, &ws, (1440., 900.));
    ws.update(cx, |w, cx| {
        w.open_settings(crate::settings::Page::Reader, cx)
    });
    // Fresh saved choice per state: On this computer chosen, default kind, no address typed.
    let found = |kind: delu_llm::LocalServerKind| delu_llm::DiscoveredLocalServer {
        kind,
        root: match kind {
            delu_llm::LocalServerKind::Ollama => delu_llm::OLLAMA_ROOT.into(),
            _ => delu_llm::LMSTUDIO_ROOT.into(),
        },
        models: vec![delu_llm::LocalModelInfo {
            id: "some-model".into(),
            size_bytes: None,
            context_length: None,
            chat: None,
        }],
        online: Vec::new(),
    };
    for (name, seed) in [
        ("nothing running", None),
        (
            "Ollama running",
            Some(found(delu_llm::LocalServerKind::Ollama)),
        ),
        (
            "LM Studio running",
            Some(found(delu_llm::LocalServerKind::LmStudio)),
        ),
        // Both running: discovery answers Ollama first (its order is pinned in
        // delu-llm); the page shows that one found state.
        (
            "both running",
            Some(found(delu_llm::LocalServerKind::Ollama)),
        ),
    ] {
        ws.update(cx, |w, cx| {
            w.set_pref(
                |p| {
                    p.reader.provider = Provider::OnThisComputer;
                    p.reader.local_kind = LocalKind::Custom;
                    p.reader.local_address = String::new();
                    p.reader.model = String::new();
                },
                cx,
            );
        });
        cx.update(|_, app| crate::delu_settings::seed_local_probe(app, seed.clone()));
        draw(cx, &ws, (1440., 900.));
        assert!(
            cx.debug_bounds("reader-local-status").is_some(),
            "{name}: the status line draws (never a refusal for a fresh save)"
        );
        assert!(
            cx.debug_bounds("reader-local-custom-toggle").is_some(),
            "{name}: the toggle draws"
        );
        assert!(
            cx.debug_bounds("reader-local-use").is_none(),
            "{name}: no saved address, so the custom field stays closed"
        );
        assert_eq!(
            cx.debug_bounds("reader-model").is_some(),
            seed.as_ref().is_some_and(|f| f.models.len() > 1),
            "{name}: the model menu draws only once something with more than one model is found"
        );
    }
}

/// Stopped later: a server found at open, then gone (a failed read un-finds
/// it): the panel drops to the not-found state, model field hidden again.
#[gpui::test]
fn stopped_later_shows_not_found(cx: &mut TestAppContext) {
    use crate::delu_settings::{LocalKind, Provider};

    let (ws, cx) = open_with_text(cx, &long_note());
    draw(cx, &ws, (1440., 900.));
    ws.update(cx, |w, cx| {
        w.open_settings(crate::settings::Page::Reader, cx)
    });
    ws.update(cx, |w, cx| {
        w.set_pref(
            |p| {
                p.reader.provider = Provider::OnThisComputer;
                p.reader.local_kind = LocalKind::Ollama;
                p.reader.local_address = String::new();
                p.reader.model = "some-model".into();
            },
            cx,
        );
    });
    cx.update(|_, app| {
        crate::delu_settings::seed_local_probe(
            app,
            Some(delu_llm::DiscoveredLocalServer {
                kind: delu_llm::LocalServerKind::Ollama,
                root: delu_llm::OLLAMA_ROOT.into(),
                models: vec![delu_llm::LocalModelInfo {
                    id: "some-model".into(),
                    size_bytes: None,
                    context_length: None,
                    chat: None,
                }],
                online: Vec::new(),
            }),
        );
    });
    draw(cx, &ws, (1440., 900.));
    assert!(
        cx.debug_bounds("reader-model-static").is_some()
            && cx.debug_bounds("reader-model").is_none(),
        "found with one choice: the model name draws as plain text, no menu"
    );
    // The server stops; a failed read un-finds it (glue calls the same
    // transition through `ReaderUi::note_unreachable`).
    cx.update(|_, app| {
        app.global_mut::<crate::delu_settings::ReaderUi>()
            .note_unreachable();
    });
    draw(cx, &ws, (1440., 900.));
    assert!(cx.debug_bounds("reader-local-status").is_some());
    assert!(
        cx.debug_bounds("reader-model").is_none(),
        "stopped later: not found again, model menu hidden (the sentence still names the saved model)"
    );
    assert!(
        cx.debug_bounds("reader-local-retry").is_some(),
        "stopped later: Try again draws"
    );
}

// ---------------------------------------------------- servers on this computer

/// Fake servers by port: each answer is picked by port, path ending and a word of the
/// request body; a port that is not listed refuses the connection.
struct Ports(Vec<(u16, &'static str, &'static str, &'static str)>);

impl delu_ports::HttpClient for Ports {
    fn send(
        &self,
        request: delu_ports::HttpRequest,
    ) -> delu_ports::PortFuture<'_, Result<delu_ports::HttpResponse, delu_ports::PortError>> {
        let on = |port: u16| request.url.contains(&format!(":{port}/"));
        let body = String::from_utf8_lossy(&request.body).into_owned();
        let answer = self.0.iter().find(|(port, path, word, _)| {
            on(*port) && request.url.ends_with(path) && body.contains(word)
        });
        let reply = match answer {
            Some((.., json)) => Ok(delu_ports::HttpResponse {
                status: 200,
                headers: Vec::new(),
                body: json.as_bytes().to_vec(),
            }),
            None if self.0.iter().any(|(port, ..)| on(*port)) => Ok(delu_ports::HttpResponse {
                status: 404,
                headers: Vec::new(),
                body: b"{}".to_vec(),
            }),
            None => Err(delu_ports::PortError::Io("connection refused".into())),
        };
        Box::pin(std::future::ready(reply))
    }
}

const OLLAMA_TAGS: &str = r#"{"models":[{"name":"qwen3:4b","size":2500000000}]}"#;
const CHATS: &str = r#"{"capabilities":["completion"]}"#;
const LLAMA_LIST: &str =
    r#"{"object":"list","data":[{"id":"m.gguf","object":"model","owned_by":"llamacpp"}]}"#;

/// Settings open on the Delu AI page with "On this computer" in use, nothing chosen yet,
/// and `ports` as this computer.
fn open_local_page(
    cx: &mut TestAppContext,
    ports: Ports,
) -> (Entity<Workspace>, &mut VisualTestContext) {
    let (ws, cx) = open_with_text(cx, "# Parking\n\nEveryone always agrees about parking.\n");
    draw(cx, &ws, (1360., 900.));
    ws.update(cx, |w, cx| {
        w.set_pref(
            |p| {
                p.reader.provider = crate::delu_settings::Provider::OnThisComputer;
                // a model on this computer is asked about once too (consent sheet): answered
                p.reader.consent_once = true;
            },
            cx,
        );
        w.open_settings(Page::Reader, cx);
    });
    draw(cx, &ws, (1360., 900.));
    let http: crate::delu_egress::HttpArc = std::sync::Arc::new(ports);
    cx.update(|_, app| crate::delu_settings::set_local_http_for_test(app, Some(http)));
    look(cx, &ws);
    (ws, cx)
}

fn look(cx: &mut VisualTestContext, ws: &Entity<Workspace>) {
    settle(cx);
    ws.update(cx, |w, cx| w.reader_probe_local_now(cx));
    settle(cx);
    draw(cx, ws, (1360., 900.));
}

fn saved_server() -> (crate::delu_settings::LocalKind, String, String) {
    let prefs = crate::settings::prefs().reader;
    (
        prefs.local_kind,
        prefs.local_address.clone(),
        prefs
            .remembered_model(crate::delu_settings::Provider::OnThisComputer)
            .to_owned(),
    )
}

/// H1: with two servers running both are listed, and the chosen one keeps its address:
/// saved, named, sent to, and not swapped back by the next look.
#[gpui::test]
fn two_local_servers_are_listed_and_the_chosen_one_is_kept(cx: &mut TestAppContext) {
    use crate::delu_settings::LocalKind;
    let (ws, cx) = open_local_page(
        cx,
        Ports(vec![
            (11434, "/api/tags", "", OLLAMA_TAGS),
            (11434, "/api/show", "", CHATS),
            (9931, "/v1/models", "", LLAMA_LIST),
        ]),
    );
    assert_eq!(
        saved_server(),
        (LocalKind::Ollama, String::new(), "qwen3:4b".to_owned())
    );
    crate::app::render_tests::getting_started::click(cx, "reader-local-server-1");
    look(cx, &ws);
    let address = "http://127.0.0.1:9931/v1".to_owned();
    assert_eq!(
        saved_server(),
        (LocalKind::Custom, address.clone(), "m.gguf".to_owned())
    );
    let prefs = crate::settings::prefs().reader;
    assert_eq!(
        crate::delu_settings::sentence_provider_name(prefs.provider, &prefs, None),
        "llama.cpp"
    );
    let sent_to = cx.update(|_, app| crate::delu_settings::reader_choice(app).local_kind);
    assert_eq!(
        sent_to,
        Some(delu_ai::ProviderKind::OpenAiCompatible { base_url: address })
    );
}

/// An app Delupad does not recognise is listed and waits for the person: nothing is saved
/// or put to use until they choose it.
#[gpui::test]
fn an_unrecognised_server_waits_to_be_chosen(cx: &mut TestAppContext) {
    use crate::delu_settings::{LocalKind, LocalProbe};
    let (ws, cx) = open_local_page(
        cx,
        Ports(vec![(
            8000,
            "/v1/models",
            "",
            r#"{"object":"list","data":[{"id":"gpt-x","object":"model"}]}"#,
        )]),
    );
    assert_eq!(
        saved_server(),
        (LocalKind::default(), String::new(), String::new()),
        "nothing picked for them"
    );
    assert_eq!(
        cx.update(|_, app| crate::delu_settings::local_probe_snapshot(app)),
        (LocalProbe::Listed, 0)
    );
    assert!(cx.debug_bounds("reader-local-server-0").is_some());
    crate::app::render_tests::getting_started::click(cx, "reader-local-server-0");
    look(cx, &ws);
    assert_eq!(
        saved_server(),
        (
            LocalKind::Custom,
            "http://127.0.0.1:8000/v1".to_owned(),
            "gpt-x".to_owned()
        )
    );
}

/// A server the line names by its app (llama.cpp, vLLM) stops counting as found once a
/// read gets no answer from it, as Ollama and LM Studio do.
#[gpui::test]
fn a_named_app_that_stops_answering_is_no_longer_found(cx: &mut TestAppContext) {
    use crate::delu_settings::LocalProbe;
    let (ws, cx) = open_local_page(cx, Ports(vec![(9931, "/v1/models", "", LLAMA_LIST)]));
    let probe = |cx: &mut VisualTestContext| {
        cx.update(|_, app| crate::delu_settings::local_probe_snapshot(app).0)
    };
    assert_eq!(probe(cx), LocalProbe::Found);
    let mock = std::sync::Arc::new(delu_ai::MockLlm::with_results([Err(
        delu_ai::LlmError::Network("connection refused".into()),
    )]));
    install_local_mock(cx, &ws, mock.clone());
    // The server is gone: the page's own next look must not be what says so.
    let gone: crate::delu_egress::HttpArc = std::sync::Arc::new(Ports(Vec::new()));
    cx.update(|_, app| crate::delu_settings::set_local_http_for_test(app, Some(gone)));
    assert!(check_me_and_wait(&ws, cx, &mock) >= 1);
    assert_eq!(
        note_line(&ws, cx).as_deref(),
        Some("llama.cpp isn't answering. Open it, then try again.")
    );
    assert_eq!(probe(cx), LocalProbe::NotFound);
}

/// `Ports` that notes every address asked.
struct Asked(Ports, std::sync::Arc<std::sync::Mutex<Vec<String>>>);

impl delu_ports::HttpClient for Asked {
    fn send(
        &self,
        request: delu_ports::HttpRequest,
    ) -> delu_ports::PortFuture<'_, Result<delu_ports::HttpResponse, delu_ports::PortError>> {
        self.1.lock().expect("lock").push(request.url.clone());
        self.0.send(request)
    }
}

/// The other ports are asked only while the person is looking at the setting: a Check me
/// whose saved model is gone asks the saved server alone, and a reader with no server
/// saved asks nothing.
#[gpui::test]
fn outside_the_setting_only_the_saved_server_is_asked(cx: &mut TestAppContext) {
    // A server at an address of its own, so nothing here ever names an app's port.
    let (ws, cx) = open_with_text(cx, "# Parking\n\nEveryone always agrees about parking.\n");
    draw(cx, &ws, (1360., 900.));
    ws.update(cx, |w, cx| {
        w.set_pref(
            |p| {
                p.reader.provider = crate::delu_settings::Provider::OnThisComputer;
                p.reader.local_address = "http://127.0.0.1:7001/v1".to_owned();
                p.reader.model = "gone".to_owned();
                p.reader
                    .set_model_for(crate::delu_settings::Provider::OnThisComputer, "gone");
                p.reader.consent_once = true;
                p.reader.kinds = [true; 5];
            },
            cx,
        );
        w.open_settings(Page::Reader, cx);
    });
    draw(cx, &ws, (1360., 900.));
    let asked = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let http: crate::delu_egress::HttpArc = std::sync::Arc::new(Asked(
        Ports(vec![(
            7001,
            "/v1/models",
            "",
            r#"{"object":"list","data":[{"id":"other","object":"model"}]}"#,
        )]),
        asked.clone(),
    ));
    cx.update(|_, app| crate::delu_settings::set_local_http_for_test(app, Some(http)));
    look(cx, &ws);
    let ports_asked = || {
        let mut ports: Vec<String> = asked
            .lock()
            .expect("lock")
            .drain(..)
            .filter_map(|url| url.split(['/', ':']).nth(4).map(str::to_owned))
            .collect();
        ports.sort();
        ports.dedup();
        ports
    };
    assert!(ports_asked().len() > 1, "the look itself asks every port");
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    settle(cx);
    assert_eq!(ports_asked(), ["7001"]);
    ws.update(cx, |w, cx| {
        w.set_pref(
            |p| {
                p.reader.local_kind = crate::delu_settings::LocalKind::default();
                p.reader.local_address.clear();
                p.reader.model.clear();
                p.reader
                    .set_model_for(crate::delu_settings::Provider::OnThisComputer, "");
            },
            cx,
        );
        w.reader_sync_client(cx);
    });
    cx.run_until_parked();
    assert_eq!(ports_asked(), Vec::<String>::new());
}

/// `Ports` that notes which addresses were asked with a key.
struct Keyed(Ports, std::sync::Arc<std::sync::Mutex<Vec<String>>>);

impl delu_ports::HttpClient for Keyed {
    fn send(
        &self,
        request: delu_ports::HttpRequest,
    ) -> delu_ports::PortFuture<'_, Result<delu_ports::HttpResponse, delu_ports::PortError>> {
        if request
            .headers
            .iter()
            .any(|(name, _)| name.eq_ignore_ascii_case("authorization"))
        {
            self.1.lock().expect("lock").push(request.url.clone());
        }
        self.0.send(request)
    }
}

/// A key belongs to the one address it was typed for: choosing another server from the
/// list sends it nowhere else.
#[gpui::test]
fn a_key_is_sent_only_to_the_address_it_was_typed_for(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["local-test-key-0123456789"]);
    let list = r#"{"object":"list","data":[{"id":"m","object":"model"}]}"#;
    let ports = || {
        Ports(vec![
            (7001, "/v1/models", "", list),
            (8000, "/v1/models", "", list),
        ])
    };
    let (ws, cx) = open_local_page(cx, ports());
    let keyed = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let http: crate::delu_egress::HttpArc = std::sync::Arc::new(Keyed(ports(), keyed.clone()));
    cx.update(|_, app| {
        crate::delu_settings::set_local_http_for_test(app, Some(http));
        crate::delu_settings::save_test_key(
            app,
            crate::delu_settings::Provider::OnThisComputer,
            "local-test-key-0123456789",
        );
        // Pasted before any address: it takes the first one the person uses.
        crate::delu_settings::type_local_address(app, "127.0.0.1:7001");
    });
    ws.update(cx, |w, cx| w.reader_use_local_address(cx));
    settle(cx);
    let asked = |port: u16| {
        keyed
            .lock()
            .expect("lock")
            .iter()
            .any(|url| url.contains(&format!(":{port}/")))
    };
    let has_key = |cx: &mut VisualTestContext| {
        cx.update(|_, app| crate::delu_settings::reader_choice(app).keyed)
    };
    assert!(asked(7001), "the address it was typed for gets it");
    assert!(has_key(cx));
    look(cx, &ws);
    keyed.lock().expect("lock").clear();
    crate::app::render_tests::getting_started::click(cx, "reader-local-server-1");
    look(cx, &ws);
    assert_eq!(saved_server().1, "http://127.0.0.1:8000/v1");
    assert!(!asked(8000), "{:?}", keyed.lock().expect("lock"));
    assert!(!has_key(cx));
}

/// H1: a saved server that stops answering is never swapped for another one.
#[gpui::test]
fn a_silent_saved_server_is_not_replaced_behind_the_persons_back(cx: &mut TestAppContext) {
    use crate::delu_settings::LocalKind;
    let (ws, cx) = open_local_page(cx, Ports(vec![(1234, "/v1/models", "", LLAMA_LIST)]));
    ws.update(cx, |w, cx| {
        w.set_pref(
            |p| {
                p.reader.local_kind = LocalKind::Ollama;
                p.reader.local_address.clear();
            },
            cx,
        );
    });
    look(cx, &ws);
    assert_eq!(saved_server().0, LocalKind::Ollama);
    assert!(
        cx.debug_bounds("reader-local-server-0").is_some(),
        "the server that does answer is offered"
    );
}

/// H1: an Ollama typed at another port stays Ollama there: its own wire, at its address.
#[gpui::test]
fn a_typed_ollama_address_stays_ollama_at_that_address(cx: &mut TestAppContext) {
    use crate::delu_settings::LocalKind;
    let (ws, cx) = open_local_page(
        cx,
        Ports(vec![
            (11999, "/api/tags", "", OLLAMA_TAGS),
            (11999, "/api/show", "", CHATS),
        ]),
    );
    cx.update(|_, app| crate::delu_settings::type_local_address(app, "127.0.0.1:11999"));
    ws.update(cx, |w, cx| w.reader_use_local_address(cx));
    settle(cx);
    let address = "http://127.0.0.1:11999".to_owned();
    assert_eq!(
        saved_server(),
        (LocalKind::Ollama, address.clone(), "qwen3:4b".to_owned())
    );
    let choice = cx.update(|_, app| crate::delu_settings::reader_choice(app));
    assert_eq!(choice.local_kind, Some(delu_ai::ProviderKind::Ollama));
    let target = crate::delu_reader::provider::target(&choice)
        .expect("runs")
        .expect("connected");
    assert_eq!(target.auth.base_url, Some(address));
}

/// H2: a model that cannot chat is neither offered nor picked, however early it is
/// listed; a saved pick that is gone is said to be gone.
#[gpui::test]
fn only_models_that_can_chat_are_offered_or_picked(cx: &mut TestAppContext) {
    let (ws, cx) = open_local_page(
        cx,
        Ports(vec![
            (
                11434,
                "/api/tags",
                "",
                r#"{"models":[{"name":"nomic-embed-text"},{"name":"qwen3:4b"}]}"#,
            ),
            (
                11434,
                "/api/show",
                "nomic",
                r#"{"capabilities":["embedding"]}"#,
            ),
            (11434, "/api/show", "qwen3", CHATS),
        ]),
    );
    let offered = cx.update(|_, app| crate::delu_settings::effective_local_models(app));
    assert_eq!(offered, ["qwen3:4b"]);
    assert_eq!(saved_server().2, "qwen3:4b");
    ws.update(cx, |w, cx| {
        w.set_pref(
            |p| {
                p.reader.set_model_for(
                    crate::delu_settings::Provider::OnThisComputer,
                    "nomic-embed-text",
                );
            },
            cx,
        );
    });
    look(cx, &ws);
    assert_eq!(
        saved_server().2,
        "nomic-embed-text",
        "a saved pick is never replaced"
    );
    let prefs = crate::settings::prefs().reader;
    assert!(
        crate::delu_settings::missing_saved_model(&prefs.model, Some(&offered))
            .is_some_and(|line| line.contains("nomic-embed-text isn't on this computer"))
    );
}

/// No test reaches a real port: a saved local server with no mock installed gets a client
/// that answers nothing, and the look at servers is faked. The server here is this test's
/// own, on a free port.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn a_saved_local_server_without_a_mock_is_never_connected_to(cx: &mut TestAppContext) {
    let server = std::net::TcpListener::bind("127.0.0.1:0").expect("a free port");
    server.set_nonblocking(true).expect("nonblocking");
    let address = format!("http://{}/v1", server.local_addr().expect("its address"));
    let (ws, cx) = open_with_text(
        cx,
        "# Parking\n\nEveryone always agrees that the rent carries the bill for every cafe on the street and nobody checks the numbers at all here today now.\n",
    );
    draw(cx, &ws, (1360., 900.));
    ws.update(cx, |w, cx| {
        w.set_pref(
            |p| {
                p.reader.provider = crate::delu_settings::Provider::OnThisComputer;
                p.reader.local_kind = crate::delu_settings::LocalKind::Custom;
                p.reader.local_address = address.clone();
                p.reader.model = "m".to_owned();
                p.reader
                    .set_model_for(crate::delu_settings::Provider::OnThisComputer, "m");
                p.reader.consent_once = true;
                p.reader.kinds = [true; 5];
            },
            cx,
        );
    });
    draw(cx, &ws, (1360., 900.));
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    settle(cx);
    let (local, refusal) = ws.read_with(cx, |w, _| {
        let local = w.reader.llm.as_ref().map(|(_, m)| m.provider.is_local());
        (local, w.reader.refusal.clone())
    });
    assert_eq!(
        (local, refusal),
        (Some(true), None),
        "read on the saved server"
    );
    ws.update(cx, |w, cx| w.open_settings(Page::Reader, cx));
    draw(cx, &ws, (1360., 900.));
    look(cx, &ws);
    // A real client sends from a network thread of its own: give it real time to arrive.
    std::thread::sleep(std::time::Duration::from_millis(500));
    assert!(
        server.accept().is_err(),
        "a test connected to a server on this computer"
    );
}

// ---- the sentence table, phone and desktop

/// Every row of the sentence table draws its sentence and its action in the
/// phone's comments sheet (with and without comments, light and dark) and in
/// the desktop popover at 1440.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn every_sentence_row_draws_its_sentence_and_action(cx: &mut TestAppContext) {
    use crate::delu_reader::state::{CoreKind, say};
    let states: [(&str, CoreKind); 6] = [
        ("reading", CoreKind::Reading("reading\u{2026}".into())),
        ("nothing-to-ask", CoreKind::Nothing),
        (
            "answer-unreadable",
            CoreKind::Line(crate::delu_settings::unreadable_line(false).into()),
        ),
        (
            "everything-off",
            CoreKind::Line(delu_reader::NO_KINDS_LINE.into()),
        ),
        ("permission-missing", CoreKind::Consent),
        ("waiting", CoreKind::Waiting),
    ];
    // What the table says each row draws: the sentence, and the action's label.
    let expected = |name: &str| -> (&'static str, Option<&'static str>) {
        match name {
            "reading" => (say::READING, Some("Stop")),
            "nothing-to-ask" => (say::NOTHING, None),
            "answer-unreadable" => (say::UNREADABLE, Some("Try again")),
            "everything-off" => (delu_reader::NO_KINDS_LINE, Some("Open settings")),
            "permission-missing" => (say::PERMISSION, Some("Review")),
            "waiting" => ("Delu will read this note", None),
            other => panic!("unknown state {other}"),
        }
    };
    let label = |a: crate::delu_reader::state::SentenceAction| {
        use crate::delu_reader::state::SentenceAction as A;
        match a {
            A::OpenSettings => "Open settings",
            A::SetUp => "Set up",
            A::ChangeModel => "Change model",
            A::TryAgain => "Try again",
            A::Review => "Review",
            A::Stop => "Stop",
        }
    };
    let arrive = |cx: &mut VisualTestContext| {
        for _ in 0..10 {
            cx.run_until_parked();
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(50));
        }
    };
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    for with_comments in [false, true] {
        let (ws, cx) = open_files(cx, &[("Untitled 5".to_owned(), THREE_PARAS.to_owned())]);
        draw(cx, &ws, (390., 844.));
        close_banner(&ws, cx);
        if with_comments {
            mock_bridge(&ws, cx);
            let _ = a_card(&ws, cx);
            assert!(ws.read_with(cx, |w, _| !w.reader.cards.is_empty()));
            // Let the card's own run finish before a state is put in its
            // place: its late completion would clear the state's run.
            for _ in 0..50 {
                cx.run_until_parked();
                cx.executor()
                    .advance_clock(std::time::Duration::from_millis(100));
                if !ws.read_with(cx, |w, _| w.reader.busy()) {
                    break;
                }
            }
        }
        for dark in [false, true] {
            crate::theme::set_dark(dark);
            for (name, kind) in &states {
                ws.update(cx, |w, _| w.reader.set_core_kind_for_test(kind));
                draw(cx, &ws, (390., 844.));
                let pill = cx.debug_bounds("bb-notes").expect("the notes pill");
                cx.simulate_click(pill.center(), gpui::Modifiers::none());
                arrive(cx);
                draw(cx, &ws, (390., 844.));
                assert!(
                    cx.debug_bounds("touch-sheet").is_some(),
                    "{name} (comments {with_comments}): the sheet is up"
                );
                let sentence_now = ws.read_with(cx, |w, cx| {
                    (
                        w.reader.sentence(cx, ws.entity_id()),
                        w.reader.selected.clone(),
                        w.reader.sheet_alone,
                    )
                });
                assert!(
                    cx.debug_bounds("sheet-sentence").is_some(),
                    "{name} (comments {with_comments}, dark {dark}): the sentence is drawn: \
                     sentence {sentence_now:?}, close {:?}",
                    cx.debug_bounds("sheet-close")
                );
                let close = cx.debug_bounds("sheet-close").expect("the one close");
                assert_eq!(
                    (f32::from(close.size.width), f32::from(close.size.height)),
                    (44., 44.),
                    "{name}: the close keeps its 44 px target"
                );
                if let Some(b) = cx.debug_bounds("sheet-sentence-action") {
                    assert_eq!(
                        f32::from(b.size.height),
                        if with_comments { 44. } else { 48. },
                        "{name} (comments {with_comments}): the action's height"
                    );
                }
                let at = format!("{name} (comments {with_comments}, dark {dark})");
                let (sentence, action) = ws.read_with(cx, |w, cx| {
                    let (s, a) = w.reader.sentence(cx, ws.entity_id()).unwrap_or_default();
                    (s, a.map(label))
                });
                let (want, want_action) = expected(name);
                if *name == "waiting" {
                    assert!(sentence.starts_with(want), "{at}: {sentence:?}");
                } else {
                    assert_eq!(sentence, want, "{at}: the sentence");
                }
                assert_eq!(action, want_action, "{at}: the action");
                assert_eq!(
                    cx.debug_bounds("sheet-sentence-action").is_some(),
                    want_action.is_some(),
                    "{at}: the button exactly when the state has one"
                );
                ws.update_in(cx, |w, window, cx| w.reader_select(None, window, cx));
                arrive(cx);
            }
        }
    }
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, false));
    crate::theme::set_dark(false);
    {
        let (ws, cx) = open_files(cx, &[("Untitled 5".to_owned(), THREE_PARAS.to_owned())]);
        draw(cx, &ws, (1440., 900.));
        close_banner(&ws, cx);
        crate::theme::set_dark(true);
        for (name, kind) in &states {
            ws.update(cx, |w, _| w.reader.set_core_kind_for_test(kind));
            draw(cx, &ws, (1440., 900.));
            ws.update(cx, |w, _| w.reader.stopped_open = true);
            draw(cx, &ws, (1440., 900.));
            assert!(
                cx.debug_bounds("reader-sentence").is_some(),
                "{name}: the desktop popover is up"
            );
            let (sentence, action) = ws.read_with(cx, |w, cx| {
                let (s, a) = w.reader.sentence(cx, ws.entity_id()).unwrap_or_default();
                (s, a.map(label))
            });
            let (want, want_action) = expected(name);
            if *name == "waiting" {
                assert!(sentence.starts_with(want), "{name} popover: {sentence:?}");
            } else {
                assert_eq!(sentence, want, "{name} popover: the sentence");
            }
            assert_eq!(action, want_action, "{name} popover: the action");
            assert_eq!(
                cx.debug_bounds("reader-sentence-action").is_some(),
                want_action.is_some(),
                "{name} popover: the button exactly when the state has one"
            );
            ws.update(cx, |w, _| w.reader.stopped_open = false);
        }
        crate::theme::set_dark(false);
    }
}

// ---- the comments sheet: one main button, one close line, the permission once

/// The banner's ×.
#[cfg(not(target_family = "wasm"))]
fn close_banner(ws: &Entity<Workspace>, cx: &mut VisualTestContext) {
    let id = ws.entity_id();
    cx.update(|_, app| {
        crate::delu_consent::hide_banner(app, id);
        ws.update(app, |_, cx| cx.notify());
    });
}

/// A comment as the margin holds it.
#[cfg(not(target_family = "wasm"))]
fn a_comment() -> crate::delu_reader::state::Card {
    use delu_annot::{Anchor, Annotation, Author, Kind};
    let mut a = Annotation::new(
        "a1",
        "n1",
        Kind::Counterpoint,
        Author::Ai {
            model: "mock".into(),
        },
        Anchor::from_range("Everyone always agrees", 0, 22),
        0,
    );
    a.body = "A painted lane is cheap, but a stuck bus still arrives late.".into();
    crate::delu_reader::state::Card::from_annotation(&a, &|_| None)
}

/// Opens the phone's sheet on the state `kind`, with or without a comment.
#[cfg(not(target_family = "wasm"))]
fn open_state_sheet(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    kind: &crate::delu_reader::state::CoreKind,
    with_comment: bool,
    size: (f32, f32),
) {
    // The sheet's arrival and exit run on the wall clock, which the frames below do not move: run
    // alone, the last state's sheet was still leaving and was measured instead. Settle all motion.
    crate::design::motion::freeze(Some(std::time::Duration::from_secs(60)));
    ws.update_in(cx, |w, window, cx| w.reader_select(None, window, cx));
    ws.update(cx, |w, cx| {
        w.reader.set_core_kind_for_test(kind);
        w.reader.cards = if with_comment {
            vec![a_comment()]
        } else {
            Vec::new()
        };
        w.reader.selected = with_comment.then(|| "a1".to_owned());
        w.reader.sheet_alone = !with_comment;
        cx.notify();
    });
    for _ in 0..10 {
        draw(cx, ws, size);
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(50));
    }
    draw(cx, ws, size);
}

/// With a comment in the sheet, Fair point is the one main button: the state
/// is one row with a second button, on the sentence's line where it fits and
/// under it where it does not, never full width. Without one the button is
/// full width, and Stop is a second button even there.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn beside_a_comment_the_state_has_no_main_button(cx: &mut TestAppContext) {
    use crate::delu_reader::state::CoreKind;
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_files(cx, &[("Untitled 5".to_owned(), THREE_PARAS.to_owned())]);
    let states = [
        (
            "reading",
            CoreKind::Reading("reading\u{2026}".into()),
            Some(true),
        ),
        (
            "answer-unreadable",
            CoreKind::Line(crate::delu_settings::unreadable_line(false).into()),
            None,
        ),
        (
            "everything-off",
            CoreKind::Line(delu_reader::NO_KINDS_LINE.into()),
            Some(false),
        ),
        ("permission-missing", CoreKind::Consent, Some(false)),
    ];
    draw(cx, &ws, (390., 844.));
    close_banner(&ws, cx);
    for width in [390., 320.] {
        for (name, kind, fits_at_390) in &states {
            let at = format!("{name} at {width}");
            open_state_sheet(&ws, cx, kind, true, (width, 844.));
            let sentence = cx.debug_bounds("sheet-sentence").expect("the sentence");
            let action = cx
                .debug_bounds("sheet-sentence-action")
                .expect("the action");
            let close = cx.debug_bounds("sheet-close").expect("the close");
            assert!(
                cx.debug_bounds("sheet-action-second").is_some()
                    && cx.debug_bounds("sheet-action-main").is_none(),
                "{at}: a second button beside Fair point"
            );
            assert_eq!(f32::from(action.size.height), 44., "{at}: the touch target");
            let sheet = cx.debug_bounds("touch-sheet").expect("the sheet");
            // the handle is 5 px tall, 8 px down the sheet
            assert!(
                action.origin.y >= sheet.origin.y + px(8. + 5.),
                "{at}: the button clears the sheet's handle: {action:?} {sheet:?}"
            );
            assert!(
                action.size.width < px(width / 2.),
                "{at}: never full width: {action:?}"
            );
            assert!(
                action.right() <= close.origin.x + px(0.5) || action.origin.y >= close.bottom(),
                "{at}: the button and the close do not overlap: {action:?} {close:?}"
            );
            let inline = action.origin.y < sentence.bottom();
            // The test font is wider than the real one: only the rows that
            // are clearly short or long are asked here (the pictures show
            // the real face).
            if width == 390.
                && let Some(fits) = fits_at_390
            {
                assert_eq!(inline, *fits, "{at}: one line where it fits");
            }
            if inline {
                assert_eq!(action.center().y, sentence.center().y, "{at}: one row");
            } else {
                assert_eq!(action.origin.x, sentence.origin.x, "{at}: under it");
            }

            open_state_sheet(&ws, cx, kind, false, (width, 844.));
            let action = cx
                .debug_bounds("sheet-sentence-action")
                .expect("the action");
            assert_eq!(
                f32::from(action.size.width),
                width - 36.,
                "{at}: full width without comments"
            );
            assert_eq!(f32::from(action.size.height), 48., "{at}");
            let stop = *name == "reading";
            assert_eq!(
                cx.debug_bounds("sheet-action-second").is_some(),
                stop,
                "{at}: only Stop is a second button without comments"
            );
        }
    }
    // the desktop popover: Stop is not its main button either
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
    ws.update_in(cx, |w, window, cx| w.reader_select(None, window, cx));
    for (name, kind, _) in &states {
        ws.update(cx, |w, _| {
            w.reader.cards.clear();
            w.reader.sheet_alone = false;
            w.reader.set_core_kind_for_test(kind);
            w.reader.stopped_open = false;
        });
        draw(cx, &ws, (1440., 900.));
        ws.update(cx, |w, _| w.reader.stopped_open = true);
        draw(cx, &ws, (1440., 900.));
        assert_eq!(
            cx.debug_bounds("reader-sentence-second").is_some(),
            *name == "reading",
            "{name}: the popover's button weight"
        );
    }
}

/// The close's × ends on the line the buttons below end on, and its target
/// stays 44 px.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn the_sheets_close_lines_up_with_the_buttons_below(cx: &mut TestAppContext) {
    use crate::delu_reader::state::CoreKind;
    // How far inside its 16 px box the x's stroke ends (assets/icons/x.svg).
    const INSET: f32 = 16. * (24. - 17.81) / 24.;
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_files(cx, &[("Untitled 5".to_owned(), THREE_PARAS.to_owned())]);
    let kind = CoreKind::Line(crate::delu_settings::unreadable_line(false).into());
    for width in [390., 320.] {
        for (with_comment, last_button) in [(false, "sheet-sentence-action"), (true, "card-pin")] {
            open_state_sheet(&ws, cx, &kind, with_comment, (width, 844.));
            let close = cx.debug_bounds("sheet-close").expect("the close");
            let glyph = cx.debug_bounds("sheet-close-glyph").expect("its glyph");
            let button = cx.debug_bounds(last_button).expect("the button below");
            assert_eq!(
                (f32::from(close.size.width), f32::from(close.size.height)),
                (44., 44.),
                "{width}: the target"
            );
            assert!(close.right() <= px(width), "{width}: inside the screen");
            let ink_right = f32::from(glyph.right()) - INSET;
            assert!(
                (ink_right - f32::from(button.right())).abs() <= 0.5,
                "{width} (comment {with_comment}): the x ends at {ink_right}, \
                 the button at {:?}",
                button.right()
            );
        }
    }
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// Under the banner the sheet has no sentence to say, so no row holds the × alone:
/// it sits in the card's first row, beside "1 of 1". Below 360 px Argue back gives
/// way to the reply field right above it, and every label keeps 8 px inside.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn the_phone_sheet_has_no_empty_row_and_its_actions_fit(cx: &mut TestAppContext) {
    use crate::delu_reader::state::CoreKind;
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_files(cx, &[("Untitled 5".to_owned(), THREE_PARAS.to_owned())]);
    for width in [390., 360., 320.] {
        // Twice: the banner's arrival shuts whatever sheet was up.
        for _ in 0..2 {
            open_state_sheet(&ws, cx, &CoreKind::Consent, true, (width, 844.));
        }
        assert!(
            cx.debug_bounds("consent-banner").is_some(),
            "{width}: banner"
        );
        assert!(
            cx.debug_bounds("sheet-sentence").is_none(),
            "{width}: the banner says it"
        );
        let close = cx.debug_bounds("sheet-close").expect("the close");
        let tab = cx.debug_bounds("tab-a1").expect("the card's first row");
        assert!(
            close.origin.y < tab.bottom() && tab.origin.y < close.bottom(),
            "{width}: the close shares the first row: {close:?} {tab:?}"
        );
        assert_eq!(
            cx.debug_bounds("act-argue").is_some(),
            width >= 360.,
            "{width}: Argue back"
        );
        assert!(
            cx.debug_bounds("reply-pill").is_some(),
            "{width}: the field"
        );
        for (button, label) in [
            ("act-fair", "act-fair-label"),
            ("act-dismiss", "act-dismiss-label"),
            ("act-argue", "act-argue-label"),
        ] {
            let Some(b) = cx.debug_bounds(button) else {
                continue;
            };
            let l = cx.debug_bounds(label).expect("its label");
            // The rule is about the narrow row. The test face is wider than the real
            // one, so the pictures check the wider phones.
            if width >= 360. {
                continue;
            }
            assert!(
                l.origin.x - b.origin.x >= px(8.) && b.right() - l.right() >= px(8.),
                "{width}: {button} keeps 8 px inside: {l:?} in {b:?}"
            );
        }
    }
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// A doubtful comment adds "Keep here" to the action row. Down to 320 px every button stays
/// on the screen, none covers the next, and on a small phone every label keeps 8 px inside.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn the_phone_action_row_fits_with_keep_here(cx: &mut TestAppContext) {
    use crate::delu_reader::state::CoreKind;
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_files(cx, &[("Untitled 5".to_owned(), THREE_PARAS.to_owned())]);
    draw(cx, &ws, (390., 844.));
    close_banner(&ws, cx);
    for width in [390., 360., 320.] {
        let size = (width, 844.);
        open_state_sheet(
            &ws,
            cx,
            &CoreKind::Reading("reading\u{2026}".into()),
            true,
            size,
        );
        ws.update(cx, |w, cx| {
            w.reader.cards[0].state = delu_annot::State::Uncertain;
            cx.notify();
        });
        for _ in 0..3 {
            draw(cx, &ws, size);
        }
        let keep = cx.debug_bounds("act-keep-here").expect("Keep here");
        let mut row = vec![
            ("act-keep-here", "act-keep-here-label"),
            ("act-fair", "act-fair-label"),
            ("act-dismiss", "act-dismiss-label"),
        ];
        if width >= 360. {
            row.push(("act-argue", "act-argue-label"));
        }
        let mut edge = px(0.);
        for (button, label) in row {
            let b = cx.debug_bounds(button).expect("the button");
            if button != "act-keep-here" {
                assert!(
                    b.origin.y >= keep.bottom(),
                    "{width}: {button} is under Keep here"
                );
                assert!(
                    b.origin.x >= edge,
                    "{width}: {button} covers its neighbour: {b:?}"
                );
                edge = b.right();
            }
            assert!(
                b.right() <= px(width),
                "{width}: {button} is on the screen: {b:?}"
            );
            let l = cx.debug_bounds(label).expect("its label");
            // The test face is wider than the real one: the pictures check the wider phones.
            if width < 360. {
                assert!(
                    l.origin.x - b.origin.x >= px(8.) && b.right() - l.right() >= px(8.),
                    "{width}: {button} keeps 8 px inside: {l:?} in {b:?}"
                );
            }
        }
        let pin = cx.debug_bounds("card-pin").expect("the pin");
        assert!(
            pin.origin.x >= edge && pin.right() <= px(width),
            "{width}: the pin stays on the screen: {pin:?}"
        );
    }
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// A provider that is ready but not yet allowed: the hold, with its banner.
#[cfg(not(target_family = "wasm"))]
fn held_with_banner(ws: &Entity<Workspace>, cx: &mut VisualTestContext, size: (f32, f32)) {
    draw(cx, ws, size);
    ready_remote(ws, cx);
    for _ in 0..3 {
        draw(cx, ws, size);
    }
    assert!(
        ws.read_with(cx, |w, _| w.reader.consent_held),
        "setup: held"
    );
    assert!(cx.debug_bounds("consent-banner").is_some(), "setup: banner");
}

/// A button clicks on the key's release, which `simulate_keystrokes` does not send.
#[cfg(not(target_family = "wasm"))]
fn press_enter(cx: &mut VisualTestContext) {
    use gpui::InputEvent as _;
    cx.simulate_keystrokes("enter");
    cx.update(|window, cx| {
        let keystroke = gpui::Keystroke::parse("enter").expect("a key");
        window.dispatch_event(gpui::KeyUpEvent { keystroke }.to_platform_input(), cx);
    });
    cx.run_until_parked();
}

#[cfg(not(target_family = "wasm"))]
fn dismiss_review(ws: &Entity<Workspace>, cx: &mut VisualTestContext, size: (f32, f32)) {
    assert!(consent_open(ws, cx), "setup: the review is up");
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    draw(cx, ws, size);
    assert!(!consent_open(ws, cx), "setup: dismissed");
}

/// While the banner says the sentence the popover does not: the bar's Delu
/// opens the review, by pointer and by keyboard. With the banner closed the
/// popover says it, with Review.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn under_the_banner_the_bars_delu_opens_the_review(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    const SIZE: (f32, f32) = (1440., 900.);
    let (ws, cx) = open_with_text(cx, &long_note());
    held_with_banner(&ws, cx, SIZE);

    let delu = cx.debug_bounds("reader-status").expect("the bar's Delu");
    cx.simulate_click(delu.center(), gpui::Modifiers::none());
    draw(cx, &ws, SIZE);
    assert!(cx.debug_bounds("reader-sentence").is_none(), "said once");
    dismiss_review(&ws, cx, SIZE);

    // Keyboard: Tab reaches the bar's Delu and the banner's Review.
    for target in ["reader-status", "consent-banner-review"] {
        let mut reached = false;
        for _ in 0..60 {
            cx.update(|window, cx| {
                crate::design::focus::show(window);
                window.focus_next(cx);
            });
            draw(cx, &ws, SIZE);
            let b = cx.debug_bounds(target).expect("drawn");
            if cx
                .debug_bounds("focus-ring")
                .is_some_and(|r| r.center() == b.center())
            {
                reached = true;
                break;
            }
        }
        assert!(reached, "{target}: Tab reaches it");
        press_enter(cx);
        draw(cx, &ws, SIZE);
        assert!(cx.debug_bounds("reader-sentence").is_none(), "{target}");
        dismiss_review(&ws, cx, SIZE);
    }

    close_banner(&ws, cx);
    draw(cx, &ws, SIZE);
    let delu = cx.debug_bounds("reader-status").expect("the bar's Delu");
    cx.simulate_click(delu.center(), gpui::Modifiers::none());
    draw(cx, &ws, SIZE);
    assert!(
        cx.debug_bounds("reader-sentence").is_some()
            && cx.debug_bounds("reader-sentence-action").is_some(),
        "banner closed: the popover says it, with Review"
    );
    assert!(!consent_open(&ws, cx));
}

/// Phone: under the banner the pill opens the review when there are no
/// comments, and the sheet shows only the comments when there are.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn under_the_banner_the_phones_sheet_never_repeats_it(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    const SIZE: (f32, f32) = (390., 844.);
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_text(cx, &long_note());
    held_with_banner(&ws, cx, SIZE);
    let arrive = |cx: &mut VisualTestContext| {
        for _ in 0..10 {
            draw(cx, &ws, SIZE);
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(50));
        }
        draw(cx, &ws, SIZE);
    };
    let press = |cx: &mut VisualTestContext| {
        let pill = cx.debug_bounds("bb-notes").expect("the notes pill");
        cx.simulate_click(pill.center(), gpui::Modifiers::none());
    };

    press(cx);
    arrive(cx);
    assert!(cx.debug_bounds("touch-sheet").is_none(), "no empty sheet");
    dismiss_review(&ws, cx, SIZE);

    // the keyboard's Enter on the pill does what the tap does
    cx.update(|window, cx| {
        let f = ws.read(cx).reader.notes_pill_focus.clone();
        window.focus(&f, cx);
    });
    draw(cx, &ws, SIZE);
    press_enter(cx);
    draw(cx, &ws, SIZE);
    dismiss_review(&ws, cx, SIZE);

    ws.update(cx, |w, cx| {
        w.reader.cards = vec![a_comment()];
        cx.notify();
    });
    draw(cx, &ws, SIZE);
    press(cx);
    arrive(cx);
    assert!(cx.debug_bounds("touch-sheet").is_some(), "the comments");
    assert!(cx.debug_bounds("sheet-close").is_some());
    assert!(
        cx.debug_bounds("sheet-sentence").is_none()
            && cx.debug_bounds("sheet-sentence-action").is_none(),
        "only the comments under the banner"
    );
    assert!(!consent_open(&ws, cx));

    close_banner(&ws, cx);
    arrive(cx);
    assert!(
        cx.debug_bounds("sheet-sentence").is_some()
            && cx.debug_bounds("sheet-sentence-action").is_some(),
        "banner closed: the sheet says it, with Review"
    );
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// The permission banner's × is a Tab stop, as its Review is, and ↩ on it hides the banner.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn tab_reaches_the_banners_close(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    let (ws, cx) = open_with_text(cx, &long_note());
    held_with_banner(&ws, cx, (1440., 900.));
    ws.update_in(cx, |w, window, cx| window.focus(&w.focus.clone(), cx));
    super::graph::tab_to(cx, &ws, "consent-banner-hide");
    super::graph::activate(cx, &ws, "enter");
    assert!(cx.debug_bounds("consent-banner").is_none());
}

/// The bar says "needs your permission", and "permission" beside the lock on a
/// narrow (touch or overlay) bar. The words never fold and are never cut.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn the_held_words_are_whole_or_gone(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    assert_eq!(
        crate::delu_reader::state::say::PERMISSION_SHORT,
        "needs your permission"
    );
    let (ws, cx) = open_with_text(cx, &long_note());
    held_with_banner(&ws, cx, (1440., 900.));
    let whole = cx
        .debug_bounds("reader-held-words")
        .expect("the words at 1440")
        .size
        .width;
    // The narrow word, measured where the bar draws it.
    draw(cx, &ws, (820., 900.));
    draw(cx, &ws, (820., 900.));
    let narrow = cx
        .debug_bounds("reader-held-words")
        .expect("the word at 820")
        .size
        .width;
    assert!(narrow < whole, "the narrow bar says the shorter word");
    for sidebar in [false, true] {
        ws.update(cx, |w, cx| {
            w.sidebar_open = sidebar;
            w.sidebar_auto_hidden = false;
            cx.notify();
        });
        for width in (600..=1440).step_by(20) {
            let width = width as f32;
            draw(cx, &ws, (width, 900.));
            draw(cx, &ws, (width, 900.));
            // the phone's own top bar has no words
            let Some(chip) = cx.debug_bounds("reader-held") else {
                continue;
            };
            assert!(chip.size.width >= px(12.), "{width}: the lock stays");
            let words = cx
                .debug_bounds("reader-held-words")
                .unwrap_or_else(|| panic!("{width}: the words never fold"));
            assert!(
                words.size.width == whole || words.size.width == narrow,
                "{width}: one of the two words, whole: {words:?}"
            );
            let check = cx.debug_bounds("reader-check").expect("Check me");
            assert!(check.right() <= px(width), "{width}: nothing pushed off");
        }
    }
}

/// Types a sentence into the open note and waits for the reader to take it in, so the note has
/// a paragraph an automatic read still has to take.
#[cfg(not(target_family = "wasm"))]
pub(super) fn type_a_paragraph(ws: &Entity<Workspace>, cx: &mut VisualTestContext) {
    cx.simulate_input(" Nobody ever disagrees, so the quota is right for every street in town.");
    pump_clock(cx, 30);
    ws.update(cx, |w, cx| {
        let path = w.reader.path.clone().expect("a note is open");
        let bridge = w.reader.bridge.as_ref().expect("the note has a bridge");
        assert!(bridge.owes_read(&path), "the typed words wait for a read");
        // In a skipped folder nothing is read by itself, so nothing is owed there.
        let bridge = w.reader.bridge.as_mut().expect("the note has a bridge");
        bridge.set_skipped_folders(vec![path.clone()]);
        assert!(!bridge.owes_read(&path), "a skipped note owes no read");
        bridge.set_skipped_folders(Vec::new());
        cx.notify();
    });
}

/// No AI connected, Check me refused: the bar showed "reading" for good, because the refusal
/// was noted as a failed read and the planned wake turned it into a retry owed. A refusal sends
/// nothing: its toast says it and the bar shows the face alone, on battery too. Once an AI is
/// connected the planned read runs as usual.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn a_refused_press_with_no_ai_never_says_reading(cx: &mut TestAppContext) {
    use crate::delu_reader::state::Hold;
    let (ws, cx) = open_with_text(cx, "# Parking\n\nCities copy the same quota.\n");
    ws.update(cx, |w, cx| {
        w.reader.window_active = true;
        w.reader.choice = None;
        w.reader_sync_client(cx);
    });
    draw(cx, &ws, (1280., 900.));
    type_a_paragraph(&ws, cx);
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    pump_clock(cx, 20);
    let titles = cx.update(|_, cx| crate::design::toast::titles(cx));
    assert!(
        titles.iter().any(|t| t == "Delu needs an AI."),
        "the toast says it: {titles:?}"
    );
    let shown = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| {
        ws.read_with(cx, |w, cx| {
            let bar = w.reader.bar_status(cx, ws.entity_id());
            (
                bar.word,
                bar.worried,
                w.reader.status_text(cx, ws.entity_id()),
                w.reader.held,
                w.reader.troubled(),
            )
        })
    };
    let (word, worried, line, held, troubled) = shown(&ws, cx);
    assert_eq!(
        (word.as_str(), worried, troubled),
        ("", false, false),
        "{line}"
    );
    assert_eq!(line, "Set up an AI and Delu can read this note.");
    assert_eq!(held, Hold::NoProvider);
    // the Connections footer names the same hold, whatever else would hold the reader
    crate::delu_reader::env::set_power_for_test(Some((Some(true), Some(true))));
    ws.update(cx, |w, cx| w.reader_evaluate(cx));
    let (word, _, _, held, _) = shown(&ws, cx);
    crate::delu_reader::env::set_power_for_test(None);
    assert_eq!((word.as_str(), held), ("", Hold::NoProvider));

    // connected: a read is planned and runs when it is due, with no press
    let mock = std::sync::Arc::new(delu_ai::MockLlm::new());
    connect(&ws, cx, mock.clone());
    type_a_paragraph(&ws, cx);
    ws.update(cx, |w, cx| w.reader_evaluate(cx));
    let (word, _, line, ..) = shown(&ws, cx);
    assert_eq!(word, "will read", "{line}");
    crate::clock::set_unix_ms(crate::delu_reader::clock::now_ms() + 120_000);
    ws.update(cx, |w, cx| w.reader_evaluate(cx));
    pump_clock(cx, 30);
    assert!(mock.calls() > 0, "the planned read ran");
}

/// A counting mock stands for the AI the person just connected.
#[cfg(not(target_family = "wasm"))]
fn connect(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    mock: std::sync::Arc<delu_ai::MockLlm>,
) {
    let shared: std::sync::Arc<dyn delu_ai::LlmClient + Send + Sync> = mock;
    let client = crate::delu_egress::Egress::with_fake_llm_http(
        shared,
        delu_ports::ReplayHttp::new(),
        false,
    );
    let built = crate::delu_egress::Built {
        hold: client.test_hold(),
        client: delu_reader::SharedLlm::new(client),
        model: delu_ai::ModelRef {
            provider: delu_ai::ProviderKind::Anthropic,
            model: "claude-haiku-5-5".into(),
        },
        test_double: false,
        refusal: None,
    };
    ws.update(cx, |w, cx| {
        let bridge = w.reader.bridge.as_mut().expect("the note has a bridge");
        bridge.set_client(&built);
        w.reader.choice = Some(crate::delu_settings::reader_choice(cx));
        w.reader.refusal = None;
        w.reader.llm = Some((built.client.clone(), built.model.clone()));
        w.reader.hold = Some(built.hold.clone());
        w.reader.consent_held = false;
    });
}

/// A key store that did not answer is one hold on one credential, the key state's: whichever
/// automatic caller meets the refusal (here the graph's check, which raises it through the
/// store's own read), the reader and the graph both wait, ten simulated minutes with the
/// note waiting send nothing, and an answered read frees both.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn a_refused_key_store_holds_the_reader_and_the_graph_until_it_answers(cx: &mut TestAppContext) {
    use crate::delu_reader::state::Hold;
    const NAME: &str = "test.credential";
    let (ws, cx) = open_with_text(cx, "# Parking\n\nCities copy the same quota.\n");
    ws.update(cx, |w, _| w.reader.window_active = true);
    draw(cx, &ws, (1280., 900.));
    let mock = std::sync::Arc::new(delu_ai::MockLlm::new());
    connect(&ws, cx, mock.clone());
    let keys = cx.update(|_, app| crate::delu_settings::secrets(app).keys().clone());
    let hold = crate::key_state::KeyHold::named(&keys, NAME);
    ws.update(cx, |w, cx| {
        w.reader.key_hold = hold.clone();
        let (client, model) = w.reader.llm.clone().expect("connected");
        let spend = w.reader.spend.clone();
        w.set_pref(|p| p.graph.set_ai_relations(true), cx);
        let prefs = crate::settings::prefs().graph;
        w.graph.update(cx, |g, cx| {
            g.set_prefs(prefs, cx);
            g.set_llm(
                Some(crate::delu_graph::LlmHandle {
                    client,
                    model,
                    test_double: false,
                    refusal: None,
                    disclosure_held: false,
                    key_hold: hold.clone(),
                }),
                spend,
                true,
                cx,
            );
        });
    });
    // The graph looks at a window in front, whatever the harness says about focus.
    let graph_looks = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| {
        ws.update(cx, |w, cx| {
            w.graph.update(cx, |g, cx| {
                g.set_env(
                    crate::delu_reader::runtime::Sensed {
                        focused: true,
                        on_battery: None,
                        low_power: None,
                    },
                    cx,
                );
                g.evaluate_checks(cx);
            })
        });
    };
    let graph_held = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| {
        graph_looks(ws, cx);
        ws.read_with(cx, |w, cx| w.graph.read(cx).status().held)
    };
    assert_eq!(graph_held(&ws, cx), "", "nothing holds the graph yet");
    type_a_paragraph(&ws, cx);

    // The graph's check meets the refusal at the store: the one hold is raised, and the
    // window catches up as the graph's event makes it.
    let t0 = crate::delu_reader::clock::now_ms();
    keys.learned_get(
        NAME,
        &Err(delu_ports::PortError::Io("keychain: user refused".into())),
    );
    ws.update(cx, |w, cx| w.reader_key_hold_changed(cx));
    // Ten simulated minutes, a note saved every half minute: nothing asks again.
    for step in 1..=20_u64 {
        crate::clock::set_unix_ms(t0 + step * 30_000);
        ws.update(cx, |w, cx| w.reader_evaluate(cx));
        graph_looks(&ws, cx);
        pump_clock(cx, 2);
    }
    assert_eq!(mock.calls(), 0, "ten minutes sent no read");
    let (held, line) = ws.read_with(cx, |w, cx| {
        (w.reader.held, w.reader.status_text(cx, ws.entity_id()))
    });
    assert_eq!(held, Hold::Stopped, "the reader waits");
    assert!(line.contains("saved key"), "and says why: {line}");
    assert_eq!(graph_held(&ws, cx), "stopped", "and so does the graph");
    // "Check the whole library once" is a person's press: the hold does not stop it asking.
    ws.update(cx, |w, cx| {
        let asked_by = cx.entity_id();
        w.graph
            .update(cx, |g, cx| g.start_library_pass(asked_by, cx));
    });
    // (The pass stays under way until it is stopped or finishes; a library this small has
    // little to compare, but the pass still runs its course, so it is stopped here.)
    let passed = ws.read_with(cx, |w, cx| w.graph.read(cx).status().held);
    assert_eq!(passed, "", "a person's pass is not held back");
    // Once the pass is over, the automatic checks wait on the hold again.
    ws.update(cx, |w, cx| {
        w.graph.update(cx, |g, cx| g.stop_library_pass(cx))
    });
    assert_eq!(
        graph_held(&ws, cx),
        "stopped",
        "and the automatic checks after it still wait"
    );

    // The store answers (a press, a new key, a sign-in): both are free, and the owed read goes.
    keys.learned_get(NAME, &Ok(None));
    crate::clock::set_unix_ms(t0 + 11 * 60_000);
    ws.update(cx, |w, cx| w.reader_key_hold_changed(cx));
    pump_clock(cx, 30);
    assert!(mock.calls() > 0, "the read went once the hold ended");
    assert_eq!(graph_held(&ws, cx), "", "the graph is free too");
    assert_ne!(ws.read_with(cx, |w, _| w.reader.held), Hold::Stopped);
}

/// A person's press is never held back by the hold: Check me asks even while it stands.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn a_press_goes_out_while_the_key_hold_stands(cx: &mut TestAppContext) {
    const NAME: &str = "test.credential";
    let (ws, cx) = open_with_text(cx, "# Parking\n\nCities copy the same quota.\n");
    ws.update(cx, |w, _| w.reader.window_active = true);
    draw(cx, &ws, (1280., 900.));
    let mock = std::sync::Arc::new(delu_ai::MockLlm::new());
    connect(&ws, cx, mock.clone());
    let keys = cx.update(|_, app| crate::delu_settings::secrets(app).keys().clone());
    ws.update(cx, |w, _| {
        w.reader.key_hold = crate::key_state::KeyHold::named(&keys, NAME);
    });
    type_a_paragraph(&ws, cx);
    keys.learned_get(
        NAME,
        &Err(delu_ports::PortError::Io("keychain: user refused".into())),
    );
    ws.update(cx, |w, cx| w.reader_key_hold_changed(cx));
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    pump_clock(cx, 30);
    assert!(mock.calls() > 0, "the press asked while the hold stood");
}

/// Every hold, with and without a failed read before and a wake planned: the word on the bar
/// (and on the phone's pill, which draws the same one). "reading" only while the failed read's
/// retry can run.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn the_bar_says_reading_only_while_a_retry_can_run(cx: &mut TestAppContext) {
    use crate::delu_reader::state::{Hold, Stopped};
    let (ws, cx) = open_with_text(cx, "# Parking\n\nCities copy the same quota.\n");
    ws.update(cx, |w, _| w.reader.window_active = true);
    draw(cx, &ws, (1280., 900.));
    connect(&ws, cx, std::sync::Arc::new(delu_ai::MockLlm::new()));
    let word = |ws: &Entity<Workspace>,
                cx: &mut VisualTestContext,
                hold: Hold,
                failed: bool,
                wake: bool| {
        ws.update(cx, |w, cx| {
            let key = w.reader.note_key().expect("a note is open").to_owned();
            w.reader.held = hold;
            w.reader.consent_held = hold == Hold::Consent;
            w.reader.refusal = (hold == Hold::NoProvider).then(|| "Set up an AI".into());
            w.reader.stopped = (hold == Hold::Stopped).then(|| Stopped {
                line: "plan limit reached".into(),
                action: delu_reader::FailureAction::ChangeModel,
                until_ms: u64::MAX,
                reset_ms: None,
                provider: String::new(),
                model: String::new(),
                gone: false,
            });
            w.reader.clear_trouble_at(&key);
            if failed {
                w.reader
                    .set_trouble_at(&key, "Delu couldn't reach the model.".into());
            }
            w.reader.wake_at = wake.then(|| crate::delu_reader::clock::now_ms() + 60_000);
            w.reader.bar_status(cx, ws.entity_id()).word
        })
    };
    // another note's paragraph can own the wake: this one owes nothing, so it stays failed
    assert_eq!(word(&ws, cx, Hold::None, true, true), "failed");
    ws.update(cx, |w, _| {
        let key = w.reader.note_key().expect("a note is open").to_owned();
        w.reader.clear_trouble_at(&key);
        w.reader.held = Hold::None;
    });
    type_a_paragraph(&ws, cx);
    for hold in [
        Hold::None,
        Hold::Window,
        Hold::LowPower,
        Hold::Battery,
        Hold::DailyLimit,
        Hold::Stopped,
        Hold::Consent,
        Hold::NoProvider,
    ] {
        for failed in [false, true] {
            for wake in [false, true] {
                let expected = match hold {
                    Hold::Consent | Hold::NoProvider => "",
                    Hold::Stopped => "stopped",
                    Hold::None if failed && wake => "reading",
                    _ if failed => "failed",
                    _ if wake => "will read",
                    _ => "",
                };
                assert_eq!(
                    word(&ws, cx, hold, failed, wake),
                    expected,
                    "{hold:?}, failed before: {failed}, wake planned: {wake}"
                );
            }
        }
    }
}

const GONE_PICK: &str =
    "mock-gone is no longer offered by Anthropic. Choose a model in Settings \u{203a} Delu AI.";

/// Anthropic connected and confirmed, its answered list without the saved model.
#[cfg(not(target_family = "wasm"))]
fn lose_the_saved_model(ws: &Entity<Workspace>, cx: &mut VisualTestContext) {
    ready_remote(ws, cx);
    ws.update(cx, |w, cx| {
        crate::delu_settings::seed_test_live_models(
            cx,
            crate::delu_settings::Provider::Anthropic,
            &["claude-haiku-5-5"],
        );
        w.set_pref(
            |p| {
                p.reader.consent_once = true;
                p.reader.model = "mock-gone".into();
            },
            cx,
        );
    });
    cx.run_until_parked();
    draw(cx, ws, (1360., 900.));
}

/// A connected cloud provider that no longer offers the saved model: the status line, its
/// sentence, the popover and the bar's tip name the model; "Set up an AI" is for no AI at all.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn a_saved_model_the_provider_lacks_is_named_not_connect_an_ai(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1360., 900.));
    lose_the_saved_model(&ws, cx);
    let said = ws.read_with(cx, |w, cx| {
        let id = ws.entity_id();
        [
            w.reader.status_text(cx, id),
            w.reader.sentence(cx, id).map(|s| s.0).unwrap_or_default(),
            w.reader.status_popover(cx, id).0,
            w.reader.bar_status(cx, id).tip,
        ]
    });
    assert_eq!(said, [GONE_PICK; 4].map(String::from));
}

/// Beside comments the line's "paused" words name it too, not "until an AI is connected".
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn beside_comments_a_missing_saved_model_is_named(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    let (ws, cx) = open_with_text(
        cx,
        "# Parking\n\nEveryone always loves this idea and nobody disagrees with it at all.\n",
    );
    draw(cx, &ws, (1360., 900.));
    super::a_card(&ws, cx);
    // the read that left it finishes
    for _ in 0..40 {
        cx.run_until_parked();
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(250));
    }
    lose_the_saved_model(&ws, cx);
    let status = ws.read_with(cx, |w, cx| w.reader.status_text(cx, ws.entity_id()));
    assert!(status.contains("1 comment"), "{status:?}");
    assert!(status.ends_with(GONE_PICK), "{status:?}");
    assert!(!status.contains("an AI is connected"), "{status:?}");
}

/// Beta 3 (QA r7-140 to r7-146): a comment on a brand-new note did nothing after its long title
/// had renamed the file. The open note's name has one owner, the entry list: when a rename lands
/// the reader's mirror takes the new name at once (not at the next typing pause), so the press
/// finds the note where its words are.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn a_comment_lands_right_after_a_new_note_title_renames_the_file(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, "# Parking\n\nCities copy the same parking quota.\n");
    draw(cx, &ws, (1360., 900.));
    ws.update_in(cx, |w, window, cx| w.new_doc(window, cx));
    cx.run_until_parked();
    draw(cx, &ws, (1360., 900.));
    let title = "Round seven, two minutes of plain writing. Every letter I type should land in this note, in order, with nothing added and nothing lost.";
    cx.simulate_input(title);
    cx.run_until_parked();
    // the typing pause syncs the mirror, then the autosave renames the file after the title
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(400));
    cx.run_until_parked();
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(2));
    cx.run_until_parked();
    let (entry, reader_path) = ws.read_with(cx, |w, _| {
        let id = w.current.clone().expect("open");
        let e = w.entries.iter().find(|e| e.id == id).expect("entry");
        (e.meta.rel.clone(), w.reader.path.clone())
    });
    assert!(
        entry.ends_with(".md") && entry.len() > 100,
        "the file name followed the long title: {entry:?}"
    );
    assert_eq!(
        reader_path.as_deref(),
        Some(entry.as_str()),
        "the reader holds the note's one name as the rename lands"
    );
    // a paragraph, a word selected, and a comment on it
    cx.simulate_keystrokes("enter");
    cx.simulate_input(
        "Some sentences are short. Some are longer, and they wander off to a comma, keep going for a while, and finally stop.",
    );
    cx.run_until_parked();
    select_words(&ws, cx, "wander");
    cx.simulate_keystrokes("cmd-shift-k");
    cx.run_until_parked();
    draw(cx, &ws, (1360., 900.));
    let (editing, cards, errors, file) = ws.read_with(cx, |w, _| {
        let id = w.current.clone().expect("open");
        let file = w.store.file_path(&w.store.key(&id)).expect("a file");
        (
            w.reader.editing.clone(),
            w.reader.cards.len(),
            w.reader.errors.clone(),
            file,
        )
    });
    assert!(editing.is_some(), "the comment field opened: {errors:?}");
    assert!(cards > 0, "its card is in the margin: {errors:?}");
    // words typed in it are a draft: the note is as it was (no id line yet)
    cx.simulate_input("a thought");
    cx.run_until_parked();
    let text = std::fs::read_to_string(&file).expect("the note");
    assert!(
        !text.contains("delu-id:"),
        "a comment not yet sent leaves the note alone: {text:?}"
    );
    // Done makes the comment, and the note gets its id line
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(2));
    cx.run_until_parked();
    let text = std::fs::read_to_string(&file).expect("the note");
    assert!(
        text.contains("delu-id:"),
        "the first comment wrote the note's id line: {text:?}"
    );
}

/// A model deleted from this computer: the stop says so in the local words, holds only
/// until the server lists the model again, and then ends by itself.
#[gpui::test]
fn a_local_model_that_is_gone_stops_until_the_server_lists_it_again(cx: &mut TestAppContext) {
    use crate::delu_reader::state::say;
    let (ws, cx) = open_on_ollama(
        cx,
        "# Parking\n\nEveryone always agrees that the rent carries the bill for every cafe on the street and nobody checks the numbers at all here today now.\n",
    );
    let mock = std::sync::Arc::new(delu_ai::MockLlm::with_results([Err(
        delu_ai::LlmError::ModelGone {
            model: "mock".into(),
            provider: "Ollama".into(),
        },
    )]));
    install_local_mock(cx, &ws, mock.clone());
    draw(cx, &ws, (1360., 900.));
    assert_eq!(check_me_and_wait(&ws, cx, &mock), 1);
    let bar = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| {
        ws.read_with(cx, |w, cx| {
            let bare = w.reader.bar_status(cx, ws.entity_id());
            (bare.word.clone(), bare.tip.clone())
        })
    };
    let (word, tip) = bar(&ws, cx);
    assert_eq!(word, "model gone");
    let mut said = say::model_gone_here("mock");
    said[..1].make_ascii_uppercase();
    assert!(tip.starts_with(&said), "the local words: {tip:?}");

    // The model is pulled again, and the look from the setting lists it.
    ws.update(cx, |w, cx| w.open_settings(Page::Reader, cx));
    draw(cx, &ws, (1360., 900.));
    settle(cx);
    cx.update(|_, app| {
        crate::delu_settings::seed_local_probe(
            app,
            Some(delu_llm::DiscoveredLocalServer {
                kind: delu_llm::LocalServerKind::Ollama,
                root: delu_llm::OLLAMA_ROOT.into(),
                models: vec![delu_llm::LocalModelInfo {
                    id: "mock".into(),
                    size_bytes: None,
                    context_length: None,
                    chat: None,
                }],
                online: Vec::new(),
            }),
        );
    });
    ws.update(cx, |w, cx| w.reader_refresh_stopped(cx));
    assert_ne!(bar(&ws, cx).0, "model gone", "no one had to turn it off");
}
