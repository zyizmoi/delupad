//! Offscreen captures of the note page for pixel comparisons between two builds, from cargo tests
//! (`docs/plans/note-page-element.md`: every phase is compared before merge). macOS only: the
//! test platform gets the Metal headless renderer, so the window draws into a texture and the
//! pixels are read back, with no window on screen and nothing in the user's library.
//!
//! Inert unless `NPE_SHOT` names a PNG: a normal `cargo test` builds no scene and writes nothing.
//! With it, one scenario renders: `NPE_LIB` (a library folder), `NPE_NOTE` (an entry title or a
//! Markdown file name), `NPE_SIZE` (`WxH`, default 1440x900), `NPE_WHEEL` (wheel steps of 60 px
//! before the shot), `NPE_LOOK` (`light`/`dark`). Run one scenario per process, as the capture
//! scripts do.
//!
//! ```sh
//! NPE_SHOT=/tmp/shot.png NPE_LIB=/tmp/lib NPE_NOTE=Blocks NPE_SIZE=1000x900 \
//!   cargo test -p delu-pad --bin delu-pad note_page_offscreen -- --exact
//! ```

use crate::app::Workspace;
use crate::shared_store::SharedStore;
// No `gpui::*` here: it re-exports a `test` attribute, which would shadow the built-in one.
use gpui::{
    AnyWindowHandle, AppContext, HeadlessAppContext, Modifiers, PlatformInput, ScrollDelta,
    ScrollEvent, ScrollSource, TouchPhase, point, px,
};

#[test]
fn note_page_offscreen() {
    let Ok(shot) = std::env::var("NPE_SHOT") else {
        return;
    };
    let lib = std::env::var("NPE_LIB").expect("NPE_LIB");
    let note = std::env::var("NPE_NOTE").expect("NPE_NOTE");
    let size: Vec<f32> = std::env::var("NPE_SIZE")
        .unwrap_or("1440x900".into())
        .split('x')
        .map(|v| v.parse().expect("NPE_SIZE is WxH"))
        .collect();
    let (w, h) = (size[0], size[1]);
    let steps: usize = std::env::var("NPE_WHEEL")
        .unwrap_or("0".into())
        .parse()
        .expect("NPE_WHEEL is a count");
    let dark = std::env::var("NPE_LOOK").unwrap_or("light".into()) == "dark";

    let root = delu_doc::app_dirs::reset_test_root("npe-offscreen");
    crate::settings::clear_prefs_for_test();
    crate::settings::set_has_folders(false);
    delu_doc::store::Store::set_active_dir(&root);
    crate::settings::load();

    let text = std::sync::Arc::new(gpui_apple::AppleTextSystem::new());
    let mut cx = HeadlessAppContext::with_platform(text, std::sync::Arc::new(()), || {
        gpui_platform::current_headless_renderer()
    });
    cx.update(|cx| {
        crate::delu_fonts::load(cx);
        cx.set_global(SharedStore::with_top_folders(
            delu_doc::top_folders::TopFolders::transient(),
        ));
        cx.global::<SharedStore>()
            .add_folder(std::path::Path::new(&lib))
            .expect("the library folder");
    });
    cx.run_until_parked();
    let handle = cx
        .open_window(gpui::size(gpui::px(w), gpui::px(h)), |window, cx| {
            cx.new(|cx| Workspace::new(window, cx))
        })
        .expect("a window");
    cx.run_until_parked();

    // The look is a preference; set it after the workspace loaded the library's own file, and
    // let every cached region draw again.
    let mut prefs = crate::settings::prefs();
    prefs.appearance = if dark { "dark".into() } else { "light".into() };
    crate::settings::set_prefs_for_test(prefs);
    cx.update(|cx| {
        crate::settings::sync_dark(cx);
        crate::themes::load(&crate::settings::prefs().theme_id(), false, Vec::new);
    });
    handle
        .update(&mut cx, |_, window, cx| {
            window.refresh();
            cx.notify();
        })
        .expect("the look applies");
    cx.run_until_parked();

    let ws = handle.root(&mut cx).expect("the workspace root");
    let listed: Vec<String> = cx.update(|app| {
        ws.read(app)
            .entries
            .iter()
            .map(|e| format!("{} ({})", e.title, e.meta.rel))
            .collect()
    });
    let id = cx
        .update(|app| {
            ws.read(app)
                .entries
                .iter()
                .find(|e| e.title == note || e.meta.rel.trim_end_matches(".md") == note)
                .map(|e| e.id.clone())
        })
        .unwrap_or_else(|| panic!("{note} is not listed; entries: {listed:?}"));
    handle
        .update(&mut cx, |workspace, window, cx| {
            workspace.open(&id, window, cx);
        })
        .expect("the note opens");
    cx.run_until_parked();
    // The note's arrival fade and its pictures run on the real clock and the background
    // executor; a settled frame is what the comparison wants.
    std::thread::sleep(std::time::Duration::from_millis(600));
    cx.run_until_parked();

    // A caret or a selection for the shots that need one: the blink's timer never runs on the
    // test dispatcher, so the caret stays on and the frame is the same every run.
    if std::env::var("NPE_CARET").is_ok() || std::env::var("NPE_SELECT").is_ok() {
        handle
            .update(&mut cx, |workspace, window, cx| {
                let editor = workspace.editor.clone().expect("an editor");
                editor.update(cx, |e, cx| {
                    let unit = e.core.units().into_iter().find(|u| {
                        u.text
                            && e.core
                                .text_of(u.id)
                                .is_some_and(|t| t.text.chars().count() > 60)
                    });
                    if let Some(unit) = unit {
                        let len = e.core.text_of(unit.id).map_or(0, |t| t.text.len());
                        let from = 0;
                        let to = len.min(140);
                        e.core.sel = if std::env::var("NPE_SELECT").is_ok() {
                            delu_doc::editor::core::Selection {
                                anchor: delu_doc::editor::core::Pos::new(unit.id, from),
                                head: delu_doc::editor::core::Pos::new(unit.id, to),
                            }
                        } else {
                            delu_doc::editor::core::Selection::caret(
                                delu_doc::editor::core::Pos::new(unit.id, from),
                            )
                        };
                        window.focus(&e.focus, cx);
                        e.restart_blink(window, cx);
                        cx.notify();
                    }
                });
            })
            .expect("the caret");
        cx.run_until_parked();
    }
    // Frames go through `update_window`: `handle.update` leases the workspace (the window's root
    // view), and a draw renders that root again, which a lease forbids.
    let any: AnyWindowHandle = handle.into();
    cx.update_window(any, |_, window, cx| {
        window.draw(cx).clear(cx);
    })
    .expect("a frame");
    for _ in 0..steps {
        cx.update_window(any, |_, window, cx| {
            window.dispatch_event(
                PlatformInput::Scroll(ScrollEvent {
                    position: point(px(w / 2.), px(h / 2.)),
                    delta: ScrollDelta::Pixels(point(px(0.), px(-60.))),
                    modifiers: Modifiers::default(),
                    touch_phase: TouchPhase::Moved,
                    source: ScrollSource::Pointer,
                }),
                cx,
            );
            if window.needs_draw() {
                window.draw(cx).clear(cx);
            }
        })
        .expect("a wheel step");
        cx.run_until_parked();
    }
    std::thread::sleep(std::time::Duration::from_millis(300));
    for _ in 0..3 {
        cx.update_window(any, |_, window, cx| {
            window.draw(cx).clear(cx);
        })
        .expect("a frame");
        cx.run_until_parked();
    }
    let image = cx
        .update_window(any, |_, window, cx| window.render_offscreen(cx))
        .expect("a window frame")
        .expect("the scene renders");
    image.save(&shot).expect("the PNG");
    println!("npe: wrote {shot} ({}x{})", image.width(), image.height());
}
