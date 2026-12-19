//! Offscreen pictures of the top bar's state words, for review by eye: every word the bar
//! says, the consent hold, and the comment count they stand in for. The Metal
//! headless renderer draws them with the real fonts; nothing is typed into the note, no
//! window shows and nothing leaves the temp dir.
//!
//! Inert unless `DELU_STATE_SHOTS` names a folder for the PNGs:
//!
//! ```sh
//! DELU_STATE_SHOTS="$PWD/target/shots/state-words" \
//!   cargo xtask shot state-word
//! ```

use crate::app::Workspace;
use crate::shared_store::SharedStore;
// No `gpui::*` here: it re-exports a `test` attribute, which would shadow the built-in one.
use gpui::{AnyWindowHandle, AppContext, HeadlessAppContext, px};

const NOTE: &str = "A street is a room without a ceiling";
const STATES: [&str; 11] = [
    "reading",
    "failed",
    "stopped",
    "model-gone",
    "waiting",
    "nothing-new",
    "couldnt-read",
    "couldnt-place",
    "nothing-switched-on",
    "needs-your-permission",
    "5-comments",
];

/// Puts the reader in `state`, the way the reader itself holds it, with five comments.
fn set_state(w: &mut Workspace, state: &str, cx: &mut gpui::Context<Workspace>) {
    // the consent hold comes from the preferences and the saved key, as in the app
    w.reader_sync_client(cx);
    let key = w.reader.note_key().expect("a note is open").to_owned();
    let now = crate::delu_reader::clock::now_ms();
    w.reader.held = crate::delu_reader::state::Hold::None;
    w.reader.wake_at = None;
    w.reader.nothing_until = 0;
    w.reader.stopped = None;
    w.reader.runs.remove(&key);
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
        "failed" => w
            .reader
            .set_trouble_at(&key, "Something went wrong.".into()),
        "stopped" => {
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
        "waiting" => w.reader.wake_at = Some(now + 60_000),
        "model-gone" => {
            w.reader.stopped = Some(crate::delu_reader::state::Stopped {
                line: "mock-model is no longer offered by Anthropic.".into(),
                action: delu_reader::FailureAction::ChangeModel,
                until_ms: now + 3_600_000,
                reset_ms: None,
                provider: String::new(),
                model: String::new(),
                gone: true,
            });
        }
        "nothing-new" => w.reader.nothing_until = now + 60_000,
        "couldnt-read" => w.reader.set_line_at(
            &key,
            Some(crate::delu_settings::unreadable_line(false).into()),
        ),
        "couldnt-place" => w
            .reader
            .set_line_at(&key, Some("Delu found nothing it could point to".into())),
        "nothing-switched-on" => w
            .reader
            .set_line_at(&key, Some(delu_reader::NO_KINDS_LINE.into())),
        _ => {}
    }
    w.reader.cards = (0..5)
        .map(|i| crate::delu_reader::state::Card {
            id: format!("shot-{i}"),
            kind: delu_annot::Kind::Comment,
            label: "Note",
            fallacy: None,
            title: "A comment".into(),
            body: "One line beside the text.".into(),
            hint: None,
            question: None,
            sources: vec![],
            state: delu_annot::State::Open,
            thread: vec![],
            quote: "a room".into(),
            block: None,
            model: "mock".into(),
            at: 0,
        })
        .collect();
}

#[test]
#[ignore = "a picture tool, not a check: run it with cargo xtask shot state-word"]
fn state_word_offscreen() {
    let Ok(out) = std::env::var("DELU_STATE_SHOTS") else {
        return;
    };
    let out = std::path::PathBuf::from(out);
    std::fs::create_dir_all(&out).expect("the shots folder");
    let lib = std::env::temp_dir().join(format!("delu-state-shots-{}", std::process::id()));
    std::fs::create_dir_all(lib.join("Essays")).expect("a temp library");
    std::fs::write(
        lib.join("Essays").join(format!("{NOTE}.md")),
        format!(
            "# {NOTE}\n\nA lane is a room too. It has walls, which are the fronts of the \
             buildings, and you can tell within a few seconds of walking in whether you are \
             welcome.\n\nPeople sit where there are places to sit.\n"
        ),
    )
    .expect("a note");

    let root = delu_doc::app_dirs::reset_test_root("state-word-offscreen");
    crate::settings::clear_prefs_for_test();
    crate::settings::set_has_folders(false);
    delu_doc::store::Store::set_active_dir(&root);
    crate::settings::load();

    for touch in [false, true] {
        let text = std::sync::Arc::new(gpui_platform_apple::AppleTextSystem::new());
        let mut cx = HeadlessAppContext::with_platform(
            text,
            std::sync::Arc::new(crate::assets::Assets),
            gpui_platform::current_headless_renderer,
        );
        cx.update(|cx| {
            crate::delu_fonts::load(cx);
            crate::delu_mobile::set_touch_for_test(cx, touch);
            cx.set_global(SharedStore::with_top_folders(
                delu_doc::top_folders::TopFolders::transient(),
            ));
            cx.global::<SharedStore>()
                .add_folder(&lib)
                .expect("the library folder");
        });
        cx.run_until_parked();
        let mut windows = Vec::new();
        for (width, height) in [(700., 420.), (900., 420.), (1440., 420.)] {
            let handle = cx
                .open_window(gpui::size(px(width), px(height)), |window, cx| {
                    cx.new(|cx| Workspace::new(window, cx))
                })
                .expect("a window");
            cx.run_until_parked();
            handle
                .update(&mut cx, |w, window, cx| {
                    let id = w
                        .entries
                        .iter()
                        .find(|e| e.title == NOTE)
                        .map(|e| e.id.clone())
                        .expect("the note is listed");
                    w.open(&id, window, cx);
                    w.sidebar_open = false;
                    w.sidebar_auto_hidden = false;
                    w.sidebar_progress = crate::design::motion::Progress::new(false);
                    w.sidebar_anim_target = false;
                    for e in w.entries.edit().iter_mut() {
                        e.meta.modified = 1_577_836_800;
                    }
                    w.shell_sync_props(cx);
                })
                .expect("the note opens");
            cx.run_until_parked();
            let ws = handle.root(&mut cx).expect("the workspace");
            let any: AnyWindowHandle = handle.into();
            windows.push((handle, ws, any, width));
        }
        // The consent hold is last: it is real, a remote provider with a saved (fake) key
        // that nobody has confirmed, and it would stand over every other state.
        for consent in [false, true] {
            if consent {
                cx.update(|app| {
                    crate::delu_settings::save_test_key(
                        app,
                        crate::delu_settings::Provider::Anthropic,
                        "sk-ant-test-0000",
                    );
                    let mut prefs = crate::settings::prefs();
                    prefs.reader.provider = crate::delu_settings::Provider::Anthropic;
                    crate::settings::set_prefs_for_test(prefs);
                });
                cx.run_until_parked();
            }
            for &(_, ref ws, any, width) in &windows {
                for dark in [false, true] {
                    let mut prefs = crate::settings::prefs();
                    prefs.appearance = if dark { "dark".into() } else { "light".into() };
                    crate::settings::set_prefs_for_test(prefs);
                    cx.update(|cx| {
                        crate::settings::sync_dark(cx);
                        crate::themes::load(&crate::settings::prefs().theme_id(), false, Vec::new);
                    });
                    // the note's arrival fade runs on the real clock
                    std::thread::sleep(std::time::Duration::from_millis(600));
                    for state in STATES
                        .into_iter()
                        .filter(|s| (*s == "needs-your-permission") == consent)
                    {
                        cx.update(|app| {
                            ws.update(app, |w, cx| {
                                set_state(w, state, cx);
                                cx.notify();
                            });
                        });
                        for _ in 0..3 {
                            cx.update_window(any, |_, window, cx| {
                                window.refresh();
                                window.draw(cx).clear(cx);
                            })
                            .expect("a frame");
                            cx.run_until_parked();
                        }
                        let (image, held, word) = cx
                            .update_window(any, |_, window, cx| {
                                let held = window.debug_bounds("reader-held").is_some();
                                let word = window.debug_bounds("reader-state-word").is_some();
                                (window.render_offscreen(cx), held, word)
                            })
                            .expect("a window frame");
                        // the picture shows the state it is named after
                        assert_eq!(held, state == "needs-your-permission", "{state} {width}");
                        // the held words take the state word's place and its selector
                        let worded = !matches!(state, "5-comments" | "needs-your-permission");
                        assert_eq!(word, worded, "{state} {width}");
                        let name = format!(
                            "v7-bar-{state}-{}-{}{}.png",
                            width as u32,
                            if dark { "dark" } else { "light" },
                            if touch { "-touch" } else { "" }
                        );
                        image
                            .expect("the scene renders")
                            .save(out.join(name))
                            .expect("the PNG");
                    }
                }
            }
        }
    }
    let _ = std::fs::remove_dir_all(&lib);
}
