//! Offscreen captures of the note page for pixel comparisons between two builds, from cargo tests. macOS only: the
//! test platform gets the Metal headless renderer, so the window draws into a texture and the
//! pixels are read back, with no window on screen and nothing in the user's library.
//!
//! Inert unless `NPE_SHOT` names a PNG: a normal `cargo test` builds no scene and writes nothing.
//! With it, one scenario renders: `NPE_LIB` (a library folder), `NPE_NOTE` (an entry title or a
//! Markdown file name), `NPE_SIZE` (`WxH`, default 1440x900) and `NPE_LOOK` (`light`/`dark`).
//! The page is drawn, then these optional stages run in order and one still frame is captured:
//!
//! - `NPE_ICONS` paints the SVG icons (the real asset source).
//! - `NPE_MOTION` (`off`/`gentle`/`playful`) and `NPE_FOG` (paragraph focus, settled) freeze the
//!   motion clock at a still state.
//! - `NPE_FOLD` folds the first heading.
//! - `NPE_WHEEL` wheel steps of 60 px, or `NPE_SCROLL_PX` one wheel of that many pixels, for
//!   offsets that cut a row mid-height.
//! - `NPE_SELECT` `window` (the top visible row's caret to the bottom one), `a:b` (byte offsets in
//!   the first long text block) or `1` (its first 140 bytes); `NPE_CARET` the same forms plus
//!   `window-top`, `window-bottom`, `off-top`, `off-bottom` (the rows just outside the mask).
//! - `NPE_FIND` a query (`window` is the top visible row's first words), `NPE_FIND_INDEX`.
//! - `NPE_MARGIN` (`comment`, `highlight`, or the reader's own kinds `counterpoint`, `question`,
//!   `assumption`) puts a reader card and its underline on the first long text block.
//!   `NPE_CARD_TITLE`, `NPE_CARD_BODY` and `NPE_CARD_CHARS` (how many leading characters the underline
//!   covers) replace the placeholder text and the 30-character span.
//! - `NPE_DETACHED` (`pick`) seeds two detached entries in the margin foot box and picks the
//!   second (its border, fill and R/D key hints on; the first stays plain).
//! - `NPE_GLIDE` a caret jump frozen half way (W2's overlay); `NPE_DRAG` a held text drag with
//!   its insertion caret.
//!
//! Run one scenario per process, as the capture scripts do.
//!
//! ```sh
//! NPE_SHOT=/tmp/shot.png NPE_LIB=/tmp/lib NPE_NOTE=Blocks NPE_SIZE=1000x900 \
//!   cargo xtask shot note-page
//! ```

use crate::app::Workspace;
use crate::shared_store::SharedStore;
// No `gpui::*` here: it re-exports a `test` attribute, which would shadow the built-in one.
use delu_doc::editor::core::{Pos, Selection};
use delu_doc::model::{BlockId, BlockKind};
use gpui::{
    AnyWindowHandle, AppContext, HeadlessAppContext, Modifiers, MouseButton, MouseDownEvent,
    MouseMoveEvent, PlatformInput, ScrollDelta, ScrollEvent, ScrollSource, TouchPhase, point, px,
};
use std::time::Duration;

/// A second of frames on both clocks: the executor's, and `crate::clock`, which in a test stands
/// still until it is moved. A page's arrival fade, the theme cross-fade, a menu and a sheet are all
/// over by the end, so the picture taken next is the settled one.
fn settle_frames(cx: &mut HeadlessAppContext, any: AnyWindowHandle) {
    for _ in 0..20 {
        cx.advance_clock(Duration::from_millis(50));
        crate::clock::advance(Duration::from_millis(50));
        cx.update_window(any, |_, window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        })
        .expect("a settling frame");
        cx.run_until_parked();
    }
}

/// The `NPE_LIB` folder, refused unless it sits under the temp dir or the repo's
/// `target/`: captures run drags and folds that autosave, so an accidental real
/// library path must never be editable here (A14-11).
fn checked_lib() -> std::path::PathBuf {
    let raw = std::env::var("NPE_LIB").expect("NPE_LIB");
    let canon = std::path::Path::new(&raw)
        .canonicalize()
        .unwrap_or_else(|e| panic!("NPE_LIB {raw} is read: {e}"));
    let temp = std::env::temp_dir()
        .canonicalize()
        .unwrap_or_else(|_| std::env::temp_dir());
    let repo = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../..")
        .canonicalize()
        .unwrap_or_else(|_| std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")));
    let target = repo.join("target");
    if canon.starts_with(&temp) || canon.starts_with(&target) {
        canon
    } else {
        panic!(
            "NPE_LIB {} is outside the temp dir and the repo's target/; refusing to open it",
            canon.display()
        )
    }
}

#[test]
#[ignore = "a picture tool, not a check: run it with cargo xtask shot note-page"]
fn note_page_offscreen() {
    let Ok(shot) = std::env::var("NPE_SHOT") else {
        return;
    };
    let lib = checked_lib();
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
    let scroll_px: Option<f32> = std::env::var("NPE_SCROLL_PX")
        .ok()
        .map(|v| v.parse().expect("NPE_SCROLL_PX is pixels"));
    let dark = std::env::var("NPE_LOOK").unwrap_or("light".into()) == "dark";

    let root = delu_doc::app_dirs::reset_test_root("npe-offscreen");
    crate::settings::clear_prefs_for_test();
    crate::settings::set_has_folders(false);
    delu_doc::store::Store::set_active_dir(&root);
    crate::settings::load();

    let text = std::sync::Arc::new(gpui_platform_apple::AppleTextSystem::new());
    // `NPE_ICONS`: the real asset source, so the SVG icons paint (a README picture); the default is
    // the empty one, which leaves their boxes blank.
    let assets: std::sync::Arc<dyn gpui::AssetSource> = if std::env::var_os("NPE_ICONS").is_some() {
        std::sync::Arc::new(crate::assets::Assets)
    } else {
        std::sync::Arc::new(())
    };
    let mut cx = HeadlessAppContext::with_platform(text, assets, || {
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
    std::thread::sleep(Duration::from_millis(600));
    cx.run_until_parked();
    // A fixed modified time: the header's "edited … ago" would otherwise say "just now" in one
    // run and "4 min ago" in the next, minutes apart.
    const EDITED: u64 = 1_577_836_800; // 2020-01-01, UTC
    handle
        .update(&mut cx, |workspace, _, cx| {
            for e in workspace.entries.edit().iter_mut() {
                e.meta.modified = EDITED;
            }
            workspace.shell_sync_props(cx);
        })
        .expect("the edited label");
    cx.run_until_parked();
    // The app's own open callbacks are not run here: attach the reader once,
    // so margin scenarios (NPE_MARGIN, NPE_COMMENTS) have their panel.
    handle
        .update(&mut cx, |workspace, window, cx| {
            workspace.reader_open(window, cx);
        })
        .expect("the reader");
    cx.run_until_parked();

    // `NPE_SIDEBAR`: pin the library beside the page (the tablet widths).
    if std::env::var_os("NPE_SIDEBAR").is_some() {
        handle
            .update(&mut cx, |workspace, _, cx| {
                workspace.sidebar_open = true;
                workspace.sidebar_progress = crate::design::motion::Progress::new(true);
                workspace.sidebar_anim_target = true;
                cx.notify();
            })
            .expect("the sidebar opens");
        cx.run_until_parked();
    }

    // `NPE_PAGE` (`settings`/`gs4`/`gs1`): open that page instead of the
    // note, for surface pictures (the no-local switch-off shots).
    if let Ok(page) = std::env::var("NPE_PAGE") {
        handle
            .update(&mut cx, |workspace, _, cx| match page.as_str() {
                "settings" => workspace.open_settings(crate::settings::Page::Reader, cx),
                "gs4" | "gs1" => {
                    workspace.set_pref(|p| p.getting_started_seen = false, cx);
                    let step = if page == "gs4" { 5 } else { 2 };
                    workspace.gs_open_at(step, step <= 1, cx);
                }
                other => panic!("unknown NPE_PAGE {other}"),
            })
            .expect("the page opens");
        cx.run_until_parked();
    }

    let any: AnyWindowHandle = handle.into();
    let frame = |cx: &mut HeadlessAppContext| {
        // A manual frame must dirty the editor like the app's own frame loop:
        // its render steps the animation tables (the drag's glide included).
        cx.update(|app| {
            ws.update(app, |w, cx| {
                if let Some(ed) = w.editor.clone() {
                    ed.update(cx, |_, cx| cx.notify());
                }
                cx.notify();
            });
        });
        cx.update_window(any, |_, window, cx| {
            window.draw(cx).clear(cx);
        })
        .expect("a frame");
        cx.run_until_parked();
    };
    let wheel = |cx: &mut HeadlessAppContext, delta: f32| {
        cx.update_window(any, |_, window, cx| {
            window.dispatch_event(
                PlatformInput::Scroll(ScrollEvent {
                    position: point(px(w / 2.), px(h / 2.)),
                    delta: ScrollDelta::Pixels(point(px(0.), px(-delta))),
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
    };

    // ---- the scenario's state

    let level = match std::env::var("NPE_MOTION").ok().as_deref() {
        Some("off") => Some(crate::design::motion::Level::Off),
        Some("gentle") => Some(crate::design::motion::Level::Gentle),
        Some("playful") => Some(crate::design::motion::Level::Playful),
        _ => None,
    };
    if let Some(level) = level {
        crate::design::motion::set_test_level(Some(level));
        // The capture runs in the test binary, where the re-wrap/glide test
        // switch is off unless a test asks; this is the app's real motion.
        crate::design::motion::set_reflow_for_test(true);
        crate::design::motion::freeze(Some(Duration::ZERO));
    }
    if std::env::var("NPE_FOG").is_ok() {
        handle
            .update(&mut cx, |workspace, _, cx| {
                workspace.set_paragraph_focus(true, false, cx);
            })
            .expect("paragraph focus");
        // The fog's crossfade is 240 ms; the shot is its settled state.
        crate::design::motion::freeze(Some(Duration::from_millis(400)));
    }
    if std::env::var("NPE_FOLD").is_ok() {
        handle
            .update(&mut cx, |workspace, _, cx| {
                let editor = workspace.editor.clone().expect("an editor");
                editor.update(cx, |e, cx| {
                    if let Some(heading) =
                        e.core.units().into_iter().find(|u| {
                            matches!(e.core.kind_of(u.id), Some(BlockKind::Heading { .. }))
                        })
                    {
                        e.core.toggle_fold(heading.id);
                        cx.notify();
                    }
                });
            })
            .expect("the fold");
        cx.run_until_parked();
    }

    // Scroll first, so the selectors below name what the page shows after it.
    if let Some(px_down) = scroll_px {
        wheel(&mut cx, px_down);
        frame(&mut cx);
        frame(&mut cx);
    }
    for _ in 0..steps {
        wheel(&mut cx, 60.);
    }

    let margin = std::env::var("NPE_MARGIN").ok();
    let find_q = std::env::var("NPE_FIND").ok();
    let select = std::env::var("NPE_SELECT").ok();
    let caret = std::env::var("NPE_CARET").ok();
    if select.is_some() || caret.is_some() || find_q.is_some() || margin.is_some() {
        handle
            .update(&mut cx, |workspace, window, cx| {
                let editor = workspace.editor.clone().expect("an editor");
                let mut card = None;
                editor.update(cx, |e, cx| {
                    // What the frame shows, and the byte forms' block.
                    let view = e.page.viewport_bounds();
                    let left = view.left() + px(6.);
                    let edge = |y| {
                        e.cache
                            .borrow()
                            .iter()
                            .find(|(_, l)| l.bounds.top() <= y && l.bounds.bottom() > y)
                            .map(|(id, l)| (*id, l.caret_for(point(left, y)).0))
                    };
                    let top = edge(view.top() + px(2.));
                    let bottom = edge(view.bottom() - px(2.));
                    let above = edge(view.top() - px(24.));
                    let below = edge(view.bottom() + px(24.));
                    let long = e.core.units().into_iter().find(|u| {
                        u.text
                            && e.core
                                .text_of(u.id)
                                .is_some_and(|t| t.text.chars().count() > 60)
                    });
                    let (long_id, long_text) = match long {
                        Some(u) => (
                            Some(u.id),
                            e.core
                                .text_of(u.id)
                                .map(|t| t.text.clone())
                                .unwrap_or_default(),
                        ),
                        None => (None, String::new()),
                    };
                    // Byte forms land on char boundaries: a selection inside a CJK character
                    // is not a caret position.
                    let snap = |id: BlockId, mut i: usize| {
                        let len = e.core.text_of(id).map_or(0, |t| t.text.len());
                        i = i.min(len);
                        while i > 0
                            && e.core
                                .text_of(id)
                                .is_some_and(|t| !t.text.is_char_boundary(i))
                        {
                            i -= 1;
                        }
                        i
                    };
                    let at = |form: &str| match form {
                        "window-top" => top,
                        "window-bottom" => bottom,
                        "off-top" => above,
                        "off-bottom" => below,
                        other => other
                            .parse::<usize>()
                            .ok()
                            .and_then(|i| long_id.map(|id| (id, snap(id, i)))),
                    };
                    // Read before the selection changes: the query for `NPE_FIND=window` is the
                    // top visible row's first words.
                    let window_query = top.and_then(|(id, i)| {
                        e.core
                            .text_of(id)
                            .map(|t| t.text.chars().skip(i).take(6).collect::<String>())
                    });
                    let selection = match select.as_deref() {
                        Some("window") => match (top, bottom) {
                            (Some((a, ai)), Some((b, bi))) => Some((a, ai, b, bi)),
                            _ => None,
                        },
                        Some(form) => at(form).map(|(id, i)| {
                            let len = e.core.text_of(id).map_or(0, |t| t.text.len());
                            let end = (i + 140).min(len);
                            (id, i, id, end)
                        }),
                        None => None,
                    };
                    if let Some((a, ai, b, bi)) = selection {
                        e.core.sel = Selection {
                            anchor: Pos::new(a, ai),
                            head: Pos::new(b, bi),
                        };
                    } else if let Some(form) = caret.as_deref()
                        && let Some((id, i)) = at(form)
                    {
                        e.core.sel = Selection::caret(Pos::new(id, i));
                    }
                    // A focused editor draws the caret and the selection.
                    window.focus(&e.focus, cx);
                    if let Some(q) = &find_q {
                        let q = if q == "window" {
                            window_query.clone().unwrap_or_default()
                        } else {
                            q.clone()
                        };
                        e.open_find(false, window, cx);
                        e.find_field.update(cx, |f, cx| f.set_text(&q, cx));
                        e.refresh_find(true, cx);
                        let ix: usize = std::env::var("NPE_FIND_INDEX")
                            .ok()
                            .and_then(|v| v.parse().ok())
                            .unwrap_or(0);
                        if let Some(f) = &mut e.find {
                            f.current = Some(ix.min(f.matches.len().saturating_sub(1)));
                        }
                        // The search field takes the focus; the page's caret stays as set.
                        window.focus(&e.focus, cx);
                    }
                    if let Some(kind) = &margin
                        && let Some(id) = long_id
                    {
                        let kind = match kind.as_str() {
                            "highlight" => delu_annot::Kind::Highlight,
                            "counterpoint" => delu_annot::Kind::Counterpoint,
                            "question" => delu_annot::Kind::Question,
                            "assumption" => delu_annot::Kind::Assumption,
                            _ => delu_annot::Kind::Comment,
                        };
                        let span: usize = std::env::var("NPE_CARD_CHARS")
                            .ok()
                            .and_then(|v| v.parse().ok())
                            .unwrap_or(30);
                        let quote: String = long_text.chars().take(span).collect();
                        e.margin.by_block.insert(
                            id.0,
                            vec![crate::delu_reader::marks::Mark {
                                ann: "npe-margin".into(),
                                range: 0..quote.len(),
                                kind,
                                quote: quote.clone(),
                                at: 0,
                                uncertain: false,
                            }],
                        );
                        card = Some((id.0, kind, quote));
                    }
                    e.restart_blink(window, cx);
                    cx.notify();
                });
                if let Some((block, kind, quote)) = card {
                    if let Some(m) = workspace.reader.margin.clone() {
                        m.update(cx, |_, cx| cx.notify());
                    }
                    workspace
                        .reader
                        .cards
                        .push(crate::delu_reader::state::Card {
                            id: "npe-margin".into(),
                            kind,
                            label: if kind.is_user() {
                                "Note"
                            } else {
                                crate::delu_reader::kinds::style(kind).label
                            },
                            fallacy: None,
                            title: std::env::var("NPE_CARD_TITLE")
                                .unwrap_or_else(|_| "A margin card".into()),
                            body: std::env::var("NPE_CARD_BODY")
                                .unwrap_or_else(|_| "One line beside the text.".into()),
                            hint: None,
                            question: None,
                            sources: vec![],
                            state: delu_annot::State::Open,
                            thread: vec![],
                            quote,
                            block: Some(block),
                            model: "mock".into(),
                            at: 0,
                        });
                    cx.notify();
                }
            })
            .expect("the scenario state");
        cx.run_until_parked();
        frame(&mut cx);
    }

    if let Ok(detached) = std::env::var("NPE_DETACHED") {
        // Two detached entries in the margin foot box (the Detached list);
        // `pick` selects the second, as Alt+] walking the list does.
        handle
            .update(&mut cx, |workspace, window, cx| {
                workspace.reader.detached = vec![
                    crate::delu_reader::state::Detached {
                        id: "npe-detached-1".into(),
                        also: vec![],
                        kind: delu_annot::Kind::Highlight,
                        label: "Highlight",
                        quote: "a street is a room without a ceiling".into(),
                        body: String::new(),
                        gone: false,
                    },
                    crate::delu_reader::state::Detached {
                        id: "npe-detached-2".into(),
                        also: vec![],
                        kind: delu_annot::Kind::Comment,
                        label: "Your note",
                        quote: "a street is a room without a ceiling".into(),
                        body: "Title? Or is it too pleased with itself.".into(),
                        gone: false,
                    },
                ];
                if detached == "pick" {
                    workspace.reader_select(Some("npe-detached-2".into()), window, cx);
                }
                cx.notify();
            })
            .expect("the detached scenario state");
        cx.run_until_parked();
        frame(&mut cx);
        frame(&mut cx);
    }

    if let Ok(state) = std::env::var("NPE_COMMENTS") {
        // The comments' failure line: `opened` (nothing loaded) or `saved`
        // (a card is on screen, a change could not be written). `-sheet`
        // opens the phone's comments sheet, where the line lives there.
        handle
            .update(&mut cx, |workspace, window, cx| {
                workspace.reader.comments_trouble = match state.as_str() {
                    "opened" | "opened-sheet" => {
                        crate::delu_reader::state::CommentsTrouble::NotOpened
                    }
                    _ => crate::delu_reader::state::CommentsTrouble::NotSaved,
                };
                workspace.reader.margin_open = true;
                if state.ends_with("-sheet") {
                    workspace.reader_toggle_notes(window, cx);
                }
                if let Some(m) = workspace.reader.margin.clone() {
                    m.update(cx, |_, cx| cx.notify());
                }
                cx.notify();
            })
            .expect("the comments scenario state");
        cx.run_until_parked();
        frame(&mut cx);
        frame(&mut cx);
    }

    if std::env::var("NPE_GLIDE").is_ok() {
        // A caret jump over blocks, frozen half way: W2's overlay.
        let (near, far) = cx.update(|app| {
            let e = ws.read(app).editor.as_ref().expect("an editor").read(app);
            let ids: Vec<_> = e
                .core
                .units()
                .into_iter()
                .filter(|u| u.text && u.id != crate::editor::core::TITLE)
                .map(|u| u.id)
                .collect();
            (ids.first().copied(), ids.last().copied())
        });
        if let (Some(near), Some(far)) = (near, far) {
            handle
                .update(&mut cx, |workspace, window, cx| {
                    let editor = workspace.editor.clone().expect("an editor");
                    editor.update(cx, |e, cx| {
                        e.core.sel = Selection::caret(Pos::new(near, 0));
                        e.changed(window, cx);
                    });
                })
                .expect("the near caret");
            frame(&mut cx);
            frame(&mut cx);
            crate::design::motion::freeze(Some(Duration::ZERO));
            handle
                .update(&mut cx, |workspace, _, cx| {
                    let editor = workspace.editor.clone().expect("an editor");
                    editor.update(cx, |e, cx| e.scroll_to_block(far, cx));
                })
                .expect("the jump");
            frame(&mut cx);
            crate::design::motion::freeze(Some(crate::design::motion::CARET_GLIDE / 2));
            frame(&mut cx);
        }
    }

    if std::env::var("NPE_DRAG").is_ok() {
        // A held text drag with explicit run and target words: the run is
        // selected, the press sits inside it, and the pointer moves to the
        // slot word. `NPE_DRAG_SLOT2_TEXT` retargets mid-glide; `NPE_BACK`
        // cancels instead of dropping.
        let words = |k: &str| std::env::var(k).ok();
        let run_text = words("NPE_DRAG_RUN_TEXT");
        let slot_text = words("NPE_DRAG_SLOT_TEXT");
        let slot2_text = words("NPE_DRAG_SLOT2_TEXT");
        let drag = cx.update(|app| {
            let ws = ws.read(app);
            let e = ws.editor.as_ref()?.read(app);
            let cache = e.cache.borrow();
            let units: Vec<_> = e
                .core
                .units()
                .into_iter()
                .filter(|u| u.text && u.id != crate::editor::core::TITLE)
                .collect();
            let pick = |needle: &str| {
                units.iter().copied().find(|u| {
                    e.core
                        .text_of(u.id)
                        .is_some_and(|t| t.text.contains(needle))
                })
            };
            let a = run_text
                .as_deref()
                .and_then(pick)
                .or_else(|| units.first().copied())?;
            let la = cache.get(&a.id)?;
            let text_a = e
                .core
                .text_of(a.id)
                .map(|t| t.text.clone())
                .unwrap_or_default();
            let snap = |mut i: usize| {
                i = i.min(text_a.len());
                while i > 0 && !text_a.is_char_boundary(i) {
                    i -= 1;
                }
                i
            };
            let (from, to) = if let Some(run) = &run_text {
                let s = text_a.find(run.as_str())?;
                (s, s + run.len())
            } else if std::env::var("NPE_DRAG_WORDS").is_ok() {
                let mut ends = text_a
                    .char_indices()
                    .filter(|(_, c)| c.is_whitespace())
                    .map(|(i, _)| i);
                let _first = ends.next();
                let second = ends.next().unwrap_or(text_a.len());
                (0, snap(second).max(1))
            } else {
                (snap(4), snap(13).max(snap(4)))
            };
            let press = la.position_for(snap(from + 2)) + point(px(2.), px(6.));
            let at_word = |word: &str| {
                text_a
                    .find(word)
                    .map(|i| la.position_for(snap(i)) + point(px(2.), px(6.)))
            };
            let target = match slot_text.as_deref() {
                Some(word) => at_word(word)?,
                None => {
                    let dx = std::env::var("NPE_DRAG_TARGET_PX")
                        .ok()
                        .and_then(|v| v.parse::<f32>().ok())
                        .unwrap_or(60.);
                    press + point(px(dx), px(0.))
                }
            };
            let target2 = slot2_text.as_deref().and_then(at_word);
            Some((a.id, from, to, press, target, target2))
        });
        if let Some((id, from, to, press, target, target2)) = drag {
            handle
                .update(&mut cx, |workspace, window, cx| {
                    let editor = workspace.editor.clone().expect("an editor");
                    editor.update(cx, |e, cx| {
                        e.core.sel = Selection {
                            anchor: Pos::new(id, from),
                            head: Pos::new(id, to),
                        };
                        window.focus(&e.focus, cx);
                        cx.notify();
                    });
                })
                .expect("the selection");
            frame(&mut cx);
            let move_to =
                |cx: &mut HeadlessAppContext, at: gpui::Point<gpui::Pixels>, pressed: bool| {
                    cx.update_window(any, |_, window, cx| {
                        window.dispatch_event(
                            PlatformInput::MouseMove(MouseMoveEvent {
                                position: at,
                                pressed_button: pressed.then_some(MouseButton::Left),
                                modifiers: Modifiers::default(),
                            }),
                            cx,
                        );
                        if window.needs_draw() {
                            window.draw(cx).clear(cx);
                        }
                    })
                    .expect("a pointer move");
                    cx.run_until_parked();
                };
            cx.update_window(any, |_, window, cx| {
                window.dispatch_event(
                    PlatformInput::MouseMove(MouseMoveEvent {
                        position: press,
                        pressed_button: None,
                        modifiers: Modifiers::default(),
                    }),
                    cx,
                );
                window.dispatch_event(
                    PlatformInput::MouseDown(MouseDownEvent {
                        button: MouseButton::Left,
                        position: press,
                        modifiers: Modifiers::default(),
                        click_count: 1,
                        first_mouse: false,
                    }),
                    cx,
                );
                if window.needs_draw() {
                    window.draw(cx).clear(cx);
                }
            })
            .expect("the press");
            cx.run_until_parked();
            move_to(&mut cx, target, true);
            // The held frame is a slot other than the run's own place.
            let probe = handle
                .update(&mut cx, |w, _, cx| {
                    let e = w.editor.as_ref()?.read(cx);
                    let (_, slot, run) = e.text_drag_preview_debug()?;
                    let preview = e.text_drag_preview_texts_debug()?.2.plain_text();
                    Some((slot, run, preview))
                })
                .ok()
                .flatten();
            let (slot, run, preview) = probe.expect("the same-block preview");
            assert!(
                slot != from && slot != to,
                "the capture's target must be another slot: slot {slot}, source {from}..{to}"
            );
            println!("npe drag: slot {slot}, run {from}..{to}, preview {preview:?}");
            let _ = run;
            // The held glide at the requested ages, with an optional retarget
            // at `NPE_RETARGET_AT` (default 80 ms) to a third-line word.
            let age = std::env::var("NPE_GLIDE_AT")
                .ok()
                .and_then(|v| v.parse::<u64>().ok())
                .unwrap_or(0);
            let retarget_at = std::env::var("NPE_RETARGET_AT")
                .ok()
                .and_then(|v| v.parse::<u64>().ok())
                .or_else(|| target2.map(|_| 80));
            let back = std::env::var("NPE_BACK").is_ok();
            if let Some(t2) = target2
                && !back
                && let Some(retarget_at) = retarget_at
                && age >= retarget_at
            {
                crate::design::motion::freeze(Some(Duration::from_millis(retarget_at)));
                frame(&mut cx);
                std::thread::sleep(Duration::from_millis(3));
                frame(&mut cx);
                move_to(&mut cx, t2, true);
            }
            if back {
                // The Back starts mid-glide: let the held word travel to a
                // painted place part way, so the home glide has a real start.
                crate::design::motion::freeze(Some(Duration::from_millis(80)));
                frame(&mut cx);
                std::thread::sleep(Duration::from_millis(3));
                frame(&mut cx);
                let editor = handle
                    .update(&mut cx, |w, _, _| w.editor.clone())
                    .ok()
                    .flatten()
                    .expect("the editor");
                handle
                    .update(&mut cx, |_, window, cx| {
                        editor.update(cx, |e, cx| e.cancel_text_drag(window, cx));
                    })
                    .expect("the back");
                cx.run_until_parked();
            }
            crate::design::motion::freeze(Some(Duration::from_millis(age)));
            // The first frozen frame starts the leg; the leg ignores its clock
            // inside the two milliseconds around its first paint.
            frame(&mut cx);
            std::thread::sleep(Duration::from_millis(3));
            frame(&mut cx);
            let dbg = handle
                .update(&mut cx, |w, _, cx| {
                    let e = w.editor.as_ref()?.read(cx);
                    Some((
                        e.text_drag_preview_by_debug(),
                        e.text_drag_preview_ink_debug(),
                        e.text_drag_glide_requests(),
                    ))
                })
                .ok()
                .flatten();
            println!("npe glide at {age}: {dbg:?}");
            if std::env::var("NPE_DROP").is_ok() {
                cx.update_window(any, |_, window, cx| {
                    window.dispatch_event(
                        PlatformInput::MouseUp(gpui::MouseUpEvent {
                            button: MouseButton::Left,
                            position: target,
                            modifiers: Modifiers::default(),
                            click_count: 1,
                        }),
                        cx,
                    );
                    if window.needs_draw() {
                        window.draw(cx).clear(cx);
                    }
                })
                .expect("the drop");
                cx.run_until_parked();
                frame(&mut cx);
            }
        }
    }

    // The scrollbar hides 600 ms after the last scroll and fades over 160 ms: settle past both,
    // or the shot lands on whichever side of the fade each run happens to reach.
    if scroll_px.is_some() || steps > 0 || std::env::var("NPE_GLIDE").is_ok() {
        for _ in 0..14 {
            std::thread::sleep(Duration::from_millis(100));
            frame(&mut cx);
        }
    }
    // The blink's timer never runs on the test dispatcher, so the caret stays on and the frame is
    // the same every run. A held drag snap-lands 470 ms after the pointer rests (on the real
    // clock): a drag shot is taken at once, so it is the opening state, not a race with the snap.
    let settle = if std::env::var("NPE_DRAG").is_ok() {
        0
    } else {
        300
    };
    std::thread::sleep(Duration::from_millis(settle));
    frame(&mut cx);
    frame(&mut cx);
    frame(&mut cx);
    let image = cx
        .update_window(any, |_, window, cx| window.render_offscreen(cx))
        .expect("a window frame")
        .expect("the scene renders");
    image.save(&shot).expect("the PNG");
    println!("npe: wrote {shot} ({}x{})", image.width(), image.height());
}

/// A date a delete asked for now would have, Unix milliseconds.
fn grace_ahead() -> i64 {
    let week = 7 * 24 * 60 * 60 * 1000;
    i64::try_from(crate::time::now_ms())
        .unwrap_or(i64::MAX)
        .saturating_add(week)
}

/// Delu Sync native-frame captures for side-by-side mockup comparisons
/// (review M4: evidence from the real native screens, not the web preview).
/// macOS only, inert unless `DSYNC_SHOT` names a PNG. Env: `DSYNC_SCREEN`
/// (off, on, turned-off, paused, git-warning, removed, went-back,
/// went-back-removed, unknown-device, server-full, mass-paused, vault-gone, lost,
/// unchecked, new-signer, unreachable and busy (what the last round ran into), unfinished (a
/// new copy), unfinished-old-copy (the same with the old one left), old-copy (the row under
/// the switch), opened-in-part, deleting and deleting-by-key (a delete asked for here),
/// deleting-elsewhere and deleting-elsewhere-by-key (on another device); the sheets
/// keep-devices, keep-deleting (the same while a delete runs), key-delete, new-copy-key,
/// new-copy-key-dated (with the server's date) and delete-old-copy;
/// sign and sign-library (the "Not syncing" sign on a note, and on a phone's
/// library), server,
/// server-password, sends, recovery (the three steps of set-up),
/// add, add-by-hand, add-wrong-digits, approve, join, join-pasted, join-by-hand, join-waiting, consent-join (the last step), recover,
/// recover-pasted, recover-pasted-wrong (its key does not read), recover-by-hand, recover-known (the key alone), recover-working, consent-recover, remove, delete, start-over; general and
/// delu-ai, the page's neighbours; a `gated-` before a page draws it as a release does, with
/// sync off; `-second-folder` after `join`, `recover-pasted` or `recovery` draws the sheet
/// while another folder syncs),
/// `DSYNC_SIZE` WxH (default 1100x820), `DSYNC_LOOK` light|dark (default dark), `DSYNC_TEXT`
/// the system's text scale (default 1).
#[test]
#[ignore = "a picture tool, not a check: run it with cargo xtask shot dsync"]
fn dsync_offscreen() {
    let Some(shot_raw) = std::env::var("DSYNC_SHOT").ok() else {
        return;
    };
    let shot = std::path::PathBuf::from(&shot_raw);
    if let Some(parent) = shot.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let screen = std::env::var("DSYNC_SCREEN").unwrap_or_else(|_| "on".into());
    let (screen, second_folder) = match screen.strip_suffix("-second-folder") {
        Some(sheet) => (sheet.to_owned(), true),
        None => (screen, false),
    };
    let screen = match screen.strip_prefix("gated-") {
        Some(page) => {
            crate::delu_sync::gate::set_for_test(Some(true));
            page.to_owned()
        }
        None => screen,
    };
    let (w, h): (f32, f32) = std::env::var("DSYNC_SIZE")
        .ok()
        .and_then(|s| {
            let mut it = s.split('x');
            Some((it.next()?.parse().ok()?, it.next()?.parse().ok()?))
        })
        .unwrap_or((1100., 820.));
    let dark = std::env::var("DSYNC_LOOK").unwrap_or_else(|_| "dark".into()) != "light";
    let text_scale: f32 = std::env::var("DSYNC_TEXT")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(1.);
    crate::themes::set_system_text_scale(text_scale);

    let lib = delu_doc::test_dir::test_dir("delu-dsync-shot");
    std::fs::write(
        lib.join("Plan.md"),
        "# Plan\n\nFirst version from the Mac.\n",
    )
    .expect("shot note");

    let root = delu_doc::app_dirs::reset_test_root("dsync-offscreen");
    crate::settings::clear_prefs_for_test();
    crate::settings::set_has_folders(false);
    delu_doc::store::Store::set_active_dir(&root);
    crate::settings::load();

    let text = std::sync::Arc::new(gpui_platform_apple::AppleTextSystem::new());
    // The real asset source and the test secret store, as the other settings captures use:
    // the pictures are for the owner (icons must paint), and no keychain is touched.
    let mut cx =
        HeadlessAppContext::with_platform(text, std::sync::Arc::new(crate::assets::Assets), || {
            gpui_platform::current_headless_renderer()
        });
    cx.update(|cx| {
        crate::delu_fonts::load(cx);
        crate::delu_settings::use_test_secrets(cx);
        cx.set_global(SharedStore::with_top_folders(
            delu_doc::top_folders::TopFolders::transient(),
        ));
        cx.global::<SharedStore>()
            .add_folder(&lib)
            .expect("the library folder");
    });
    cx.run_until_parked();
    let handle = cx
        .open_window(gpui::size(gpui::px(w), gpui::px(h)), |window, cx| {
            cx.new(|cx| crate::app::Workspace::new(window, cx))
        })
        .expect("a window");
    cx.run_until_parked();

    let mut prefs = crate::settings::prefs();
    prefs.appearance = if dark { "dark".into() } else { "light".into() };
    crate::settings::set_prefs_for_test(prefs);
    cx.update(|cx| {
        crate::settings::sync_dark(cx);
        crate::themes::load(&crate::settings::prefs().theme_id(), false, Vec::new);
    });
    handle
        .update(&mut cx, |_, window, cx| {
            window.debug_set_text_scale(text_scale);
            window.refresh();
            cx.notify();
        })
        .expect("the look applies");
    cx.run_until_parked();

    // Sync prefs for the screen (group states), then the page, then the sheet.
    // The root string comes from the workspace itself (temp-dir symlinks make
    // a hand-built path mismatch sync_library_root).
    let ws0 = handle.root(&mut cx).expect("the workspace root");
    let root_s = cx
        .update(|app| ws0.read(app).sync_library_root())
        .map(|r| r.to_string_lossy().into_owned())
        .unwrap_or_else(|| lib.to_string_lossy().into_owned());
    // The page while off, and the steps of set-up drawn over it: no vault yet.
    let setting_up = matches!(screen.as_str(), "server-password" | "sends" | "recovery");
    let unbound = setting_up
        || matches!(
            screen.as_str(),
            "off"
                | "server"
                | "join"
                | "join-pasted"
                | "join-by-hand"
                | "join-waiting"
                | "consent-join"
                | "consent-recover"
                | "recover"
                | "recover-pasted"
                | "recover-pasted-wrong"
                | "recover-pasted-shown"
                | "recover-by-hand"
        );
    let on = !unbound && !matches!(screen.as_str(), "vault-gone" | "turned-off");
    // What waits for the person, as a round would have saved it.
    let stop = {
        use crate::delu_sync::dsync::{DeluFailure, DeluStop};
        match screen.as_str() {
            "removed" => Some(DeluFailure::Revoked),
            "key-owed" => Some(DeluFailure::KeyOwed { full: false }),
            "key-owed-full" => Some(DeluFailure::KeyOwed { full: true }),
            "recovered-elsewhere" => Some(DeluFailure::RecoveredElsewhere),
            "mass-paused" => Some(DeluFailure::MassDeletePaused(12)),
            "went-back" | "went-back-removed" => Some(DeluFailure::ServerWentBack),
            "unknown-device" => Some(DeluFailure::UnknownDevice),
            "lost" => Some(DeluFailure::KeyLost),
            "unchecked" => Some(DeluFailure::UncheckedKey),
            "new-signer" => Some(DeluFailure::NewSigner),
            "server-full" | "sign" | "sign-library" => Some(DeluFailure::ServerFull),
            "vault-gone" => Some(DeluFailure::VaultGone),
            "deleting-elsewhere" | "deleting-elsewhere-by-key" => {
                Some(DeluFailure::VaultDeleting {
                    purge_after_ms: grace_ahead(),
                    by_key: screen.ends_with("by-key"),
                })
            }
            _ => None,
        }
        .map(|why| DeluStop {
            why,
            root: root_s.clone(),
        })
    };
    // No auto-round in captures (it would fail without a session and stamp
    // the damaged-state sentence over the mockup's Synced line).
    ws0.update(&mut cx, |w, _cx| {
        w.sync.native.delu_started_for = Some(lib.clone());
        // Step 3's key is made as the app makes it, kept in memory only.
        w.sync.native.delu_secrets =
            Some(std::sync::Arc::new(delu_ports::MemorySecretStore::new()));
    });
    let _ = crate::delu_sync::prefs::update(|p| {
        p.delu_last_sync_secs = crate::time::now_ms() / 1000 - 180;
    });
    let _ = crate::delu_sync::prefs::update(|p| {
        p.delu_enabled = on;
        p.delu_root = root_s.clone();
        if unbound {
            p.delu_vault_id = String::new();
            p.delu_vault_origin = String::new();
        } else {
            p.delu_vault_id = "7K2Q4M9X8T3A6BPDK5R92W7C9H".into();
            p.delu_vault_origin = "https://sync.example.com".into();
        }
        p.delu_last_sync_secs = crate::time::now_ms() / 1000 - 180;
        p.delu_paused = screen == "paused";
        p.delu_keep_both = false;
        p.delu_deleting = matches!(screen.as_str(), "deleting" | "deleting-by-key");
        p.delu_delete_by_key = screen == "deleting-by-key";
        p.delu_delete_at = if p.delu_deleting { grace_ahead() } else { 0 };
        p.delu_starting_over = if matches!(screen.as_str(), "unfinished" | "unfinished-old-copy") {
            "7K2Q4M9X8T3A6BPDK5R92W7C9H".into()
        } else {
            String::new()
        };
        p.delu_old_copy = if matches!(
            screen.as_str(),
            "old-copy" | "unfinished-old-copy" | "delete-old-copy"
        ) {
            "0M2V4K8Q1T9D3HXB6NCPA5RW7E".into()
        } else {
            String::new()
        };
        p.delu_newer_missing = screen == "opened-in-part";
        p.delu_server_own = if setting_up {
            "https://sync.example.com".into()
        } else {
            String::new()
        };
        p.delu_stop = stop.clone();
        if screen == "git-warning" {
            p.enabled = true;
            p.root = root_s.clone();
            p.remote = "https://github.com/you/notes.git".into();
        }
    });
    let ws = handle.root(&mut cx).expect("the workspace root");
    // A frame, then the Plan note opens (as the AI settings capture does), so the Settings
    // page opens over a window that has drawn and has a note behind it.
    {
        let any0: AnyWindowHandle = handle.into();
        cx.update_window(any0, |_, window, cx| {
            window.draw(cx).clear(cx);
        })
        .expect("a frame");
        cx.run_until_parked();
        if let Some(id) = cx.update(|app| {
            ws.read(app)
                .entries
                .iter()
                .find(|e| e.title == "Plan")
                .map(|e| e.id.clone())
        }) {
            handle
                .update(&mut cx, |w, window, cx| w.open(&id, window, cx))
                .expect("the note opens");
            cx.run_until_parked();
        }
    }
    // What the last round ran into, which is not saved.
    ws.update(&mut cx, |w, _| {
        use crate::delu_sync::dsync::DeluFailure;
        w.sync.native.delu_failed = match screen.as_str() {
            "unreachable" => Some(DeluFailure::Unreachable),
            "busy" => Some(DeluFailure::RateLimited {
                retry_after_secs: None,
            }),
            _ => None,
        };
    });
    ws.update(&mut cx, |w, cx| {
        match screen.as_str() {
            "sign" => {}
            "sign-library" => w.show_view(crate::app::View::Default, cx),
            // As the sign's press does, so the row that says why is in view.
            _ if stop.is_some() => w.dsync_show_why(cx),
            "general" => w.open_settings(crate::settings::Page::General, cx),
            "delu-ai" => w.open_settings(crate::settings::Page::Reader, cx),
            _ => w.open_settings(crate::settings::Page::Sync, cx),
        }
        cx.notify();
    });
    cx.run_until_parked();
    // A page taller than the window is wheeled.
    let scroll_px: f32 = std::env::var("DSYNC_SCROLL")
        .ok()
        .map(|v| v.parse().expect("DSYNC_SCROLL is pixels"))
        .unwrap_or(0.);
    if scroll_px > 0. {
        let any: AnyWindowHandle = handle.into();
        for _ in 0..4 {
            cx.update_window(any, |_, window, cx| {
                window.dispatch_event(
                    PlatformInput::Scroll(ScrollEvent {
                        position: point(px(w / 2.), px(h / 2.)),
                        delta: ScrollDelta::Pixels(point(px(0.), px(-scroll_px / 4.))),
                        modifiers: Modifiers::default(),
                        touch_phase: TouchPhase::Moved,
                        source: ScrollSource::Pointer,
                    }),
                    cx,
                );
            })
            .expect("a scroll");
            cx.run_until_parked();
        }
    }
    if matches!(
        screen.as_str(),
        "on" | "git-warning"
            | "removed"
            | "mass-paused"
            | "went-back"
            | "went-back-removed"
            | "unknown-device"
            | "key-owed"
            | "key-owed-full"
            | "recovered-elsewhere"
            | "server-full"
            | "vault-gone"
            | "turned-off"
            | "paused"
            | "lost"
            | "unchecked"
            | "new-signer"
            | "unreachable"
            | "busy"
            | "unfinished"
            | "deleting"
            | "deleting-by-key"
            | "old-copy"
            | "unfinished-old-copy"
            | "opened-in-part"
            | "remove"
            | "delete"
            | "keep-devices"
            | "keep-deleting"
            | "key-delete"
            | "new-copy-key"
            | "new-copy-key-dated"
            | "delete-old-copy"
    ) {
        ws.update(&mut cx, |w, cx| w.dsync_show_for_test(cx, 17));
        cx.run_until_parked();
    }
    let which: Option<u8> = match screen.as_str() {
        "server" => Some(0),
        "server-password" => Some(16),
        "sends" => Some(19),
        "recovery" => Some(1),
        "add" => Some(3),
        "add-by-hand" => Some(20),
        "add-wrong-digits" => Some(21),
        "approve" => Some(4),
        _ => None,
    };
    let which = which.or(match screen.as_str() {
        "join" => Some(5),
        "join-pasted" => Some(22),
        "join-by-hand" => Some(6),
        "join-waiting" => Some(7),
        "consent-join" => Some(14),
        "recover" | "recover-known" => Some(9),
        "recover-pasted" => Some(23),
        "recover-pasted-wrong" => Some(25),
        "recover-pasted-shown" => Some(26),
        "recover-by-hand" => Some(24),
        "recover-working" => Some(10),
        "consent-recover" => Some(15),
        "remove" => Some(12),
        "delete" => Some(13),
        "start-over" => Some(18),
        "keep-devices" => Some(27),
        "key-delete" => Some(28),
        "new-copy-key" => Some(29),
        "keep-deleting" => Some(30),
        "delete-old-copy" => Some(31),
        "new-copy-key-dated" => Some(32),
        _ => None,
    });
    if let Some(which) = which {
        ws.update(&mut cx, |w, cx| w.dsync_show_for_test(cx, which));
    }
    if second_folder {
        let _ = crate::delu_sync::prefs::update(|p| {
            p.delu_enabled = true;
            p.delu_vault_id = "7K2Q4M9X8T3A6BPDK5R92W7C9H".into();
            p.delu_vault_origin = "https://sync.example.com".into();
            p.delu_root = "/made-up/Work".into();
        });
        ws.update(&mut cx, |_, cx| cx.notify());
    }
    if screen == "went-back-removed" {
        ws.update(&mut cx, |w, cx| {
            w.sync.native.delu_returned = vec![delu_sync::client::RemovedDevice {
                fingerprint: "abc".into(),
                name: "Pixel 9".into(),
            }];
            cx.notify();
        });
    }
    cx.run_until_parked();
    let any: AnyWindowHandle = handle.into();
    settle_frames(&mut cx, any);
    std::thread::sleep(Duration::from_millis(700));
    cx.run_until_parked();
    for _ in 0..3 {
        cx.update(|app| {
            ws.update(app, |w, cx| {
                w.sync_poke();
                cx.notify();
            });
        });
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
    println!(
        "dsync shot: wrote {} {}x{}",
        shot.display(),
        image.width(),
        image.height()
    );
}

/// Delu AI settings captures for the beta.3 owner rounds (point 7 of the
/// 16 Dec round): every connected state drawn offscreen, no server, no
/// keychain, made-up keys in the test secret store. Inert unless
/// `AI_SHOT` names the PNG. Env: `AI_SHOT_STATE` one of in-use-anthropic,
/// in-use-openai (Anthropic's key saved beside it), in-use-anthropic-nokey,
/// model-menu, just-switched, could-not-reach, offline, failed-save,
/// removing, header-hint, getting-started, getting-started-picker(-long), or the owner's QA states:
/// nothing-connected, permission-missing, row-open-no-key, key-refused,
/// more-open, connect-google, connect-openrouter, refused-openrouter,
/// models-openrouter, models-google, sheet-google, sheet-openrouter;
/// `AI_SIZE` WxH (default 1280x900); `AI_LOOK` light|dark
/// (default light).
///
/// ```sh
/// AI_SHOT=target/shots/ai-settings/in-use-anthropic-light-1280.png \
///   cargo xtask shot ai-settings
/// ```
#[test]
#[ignore = "a picture tool, not a check: run it with cargo xtask shot ai-settings"]
fn ai_settings_offscreen() {
    let _leaks = crate::leak_check::watch(&[
        "sk-ant-test-0000",
        "sk-failed-save-7777",
        "sk-openai-0000000000",
        "sk-test-000000000",
        "AIzaSy-test-00000000",
        "test-key-000000000",
    ]);
    use crate::delu_settings::{KeyCheck, Provider, ReaderUi};
    let Some(out_raw) = std::env::var("AI_SHOT").ok() else {
        return;
    };
    let shot = std::path::PathBuf::from(&out_raw);
    if let Some(parent) = shot.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let state = std::env::var("AI_SHOT_STATE").unwrap_or_else(|_| "in-use-anthropic".into());
    let (w, h): (f32, f32) = std::env::var("AI_SIZE")
        .ok()
        .and_then(|s| {
            let mut it = s.split('x');
            Some((it.next()?.parse().ok()?, it.next()?.parse().ok()?))
        })
        .unwrap_or((1280., 900.));
    let dark = std::env::var("AI_LOOK").unwrap_or_else(|_| "light".into()) == "dark";

    let lib = delu_doc::test_dir::test_dir("delu-ai-shot");
    std::fs::write(
        lib.join("Plan.md"),
        "Everyone always agrees with this claim and nobody has ever shown otherwise at all. A second paragraph follows it here.\n",
    )
    .expect("shot note");

    let root = delu_doc::app_dirs::reset_test_root("ai-settings-offscreen");
    crate::settings::clear_prefs_for_test();
    crate::settings::set_has_folders(false);
    delu_doc::store::Store::set_active_dir(&root);
    crate::settings::load();

    // Settled states only: a picture taken mid-fade shows an empty page.
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let text = std::sync::Arc::new(gpui_platform_apple::AppleTextSystem::new());
    // The real asset source (not the empty one the note-page captures use):
    // these pictures are for the owner, so the SVG icons must paint.
    let mut cx =
        HeadlessAppContext::with_platform(text, std::sync::Arc::new(crate::assets::Assets), || {
            gpui_platform::current_headless_renderer()
        });
    cx.update(|cx| {
        crate::delu_fonts::load(cx);
        crate::delu_settings::use_test_secrets(cx);
        cx.set_global(SharedStore::with_top_folders(
            delu_doc::top_folders::TopFolders::transient(),
        ));
        cx.global::<SharedStore>()
            .add_folder(&lib)
            .expect("the library folder");
    });
    cx.run_until_parked();
    let handle = cx
        .open_window(gpui::size(gpui::px(w), gpui::px(h)), |window, cx| {
            cx.new(|cx| Workspace::new(window, cx))
        })
        .expect("a window");
    cx.run_until_parked();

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
    let any: AnyWindowHandle = handle.into();
    let frame = |cx: &mut HeadlessAppContext| {
        cx.update(|app| {
            ws.update(app, |_, cx| cx.notify());
        });
        cx.update_window(any, |_, window, cx| {
            window.draw(cx).clear(cx);
        })
        .expect("a frame");
        cx.run_until_parked();
    };
    frame(&mut cx);
    // The Plan note opens (the header hint and Meet Delu paint over it).
    if let Some(id) = cx.update(|app| {
        ws.read(app)
            .entries
            .iter()
            .find(|e| e.title == "Plan")
            .map(|e| e.id.clone())
    }) {
        handle
            .update(&mut cx, |w, window, cx| w.open(&id, window, cx))
            .expect("the note opens");
        cx.run_until_parked();
    }
    frame(&mut cx);

    let click = |cx: &mut HeadlessAppContext, name: &str| {
        let center = cx
            .update_window(any, |_, window, _| window.debug_bounds(name))
            .ok()
            .flatten()
            .unwrap_or_else(|| panic!("{name} is drawn"))
            .center();
        for input in [
            PlatformInput::MouseDown(gpui::MouseDownEvent {
                button: MouseButton::Left,
                position: center,
                modifiers: Modifiers::default(),
                click_count: 1,
                first_mouse: false,
            }),
            PlatformInput::MouseUp(gpui::MouseUpEvent {
                button: MouseButton::Left,
                position: center,
                modifiers: Modifiers::default(),
                click_count: 1,
            }),
        ] {
            cx.update_window(any, |_, window, cx| {
                window.dispatch_event(input, cx);
                if window.needs_draw() {
                    window.draw(cx).clear(cx);
                }
            })
            .expect("a press");
            cx.run_until_parked();
        }
    };
    let open_reader = |cx: &mut HeadlessAppContext| {
        ws.update(cx, |w, cx| {
            w.open_settings(crate::settings::Page::Reader, cx);
        });
        cx.run_until_parked();
    };
    let seed = |cx: &mut HeadlessAppContext, p: Provider, check: KeyCheck| {
        cx.update(|app| crate::delu_settings::seed_test_key_check(app, p, check));
    };
    // Anthropic connected and in use, consent given (the page's main state),
    // with the Reader page already open and its check answer seeded.
    let anthropic_in_use =
        |cx: &mut HeadlessAppContext, frame: &dyn Fn(&mut HeadlessAppContext), open_page: bool| {
            cx.update(|app| {
                crate::delu_settings::save_test_key(app, Provider::Anthropic, "sk-ant-test-0000");
            });
            ws.update(cx, |w, cx| {
                w.set_pref(
                    |p| {
                        p.reader.provider = Provider::Anthropic;
                        p.reader.consent_once = true;
                    },
                    cx,
                );
            });
            if open_page {
                open_reader(cx);
            }
            frame(cx);
            seed(
                cx,
                Provider::Anthropic,
                KeyCheck::Works("claude-sonnet-5-5".into()),
            );
            frame(cx);
        };

    match state.as_str() {
        "in-use-anthropic" => anthropic_in_use(&mut cx, &frame, true),
        // OpenAI in use, Anthropic without a key: its row offers Add key.
        // (Anthropic picked with no key anywhere reads as nothing
        // connected, which is the plain not-connected page, shot before.)
        "in-use-anthropic-nokey" => {
            cx.update(|app| {
                crate::delu_settings::save_test_key(app, Provider::OpenAi, "sk-openai-0000000000");
            });
            ws.update(&mut cx, |w, cx| {
                w.set_pref(
                    |p| {
                        p.reader.provider = Provider::OpenAi;
                        p.reader.consent_once = true;
                    },
                    cx,
                );
            });
            open_reader(&mut cx);
            frame(&mut cx);
            seed(
                &mut cx,
                Provider::OpenAi,
                KeyCheck::Works("gpt-6.1-terra".into()),
            );
            frame(&mut cx);
        }
        "in-use-openai" | "just-switched" => {
            anthropic_in_use(&mut cx, &frame, true);
            cx.update(|app| {
                crate::delu_settings::save_test_key(app, Provider::OpenAi, "sk-openai-0000000000");
            });
            seed(
                &mut cx,
                Provider::OpenAi,
                KeyCheck::Works("gpt-6.1-terra".into()),
            );
            frame(&mut cx);
            click(&mut cx, "OpenAI");
            frame(&mut cx);
            click(&mut cx, "OpenAI");
            frame(&mut cx);
            click(&mut cx, "reader-right-OpenAi");
            frame(&mut cx);
            if state == "in-use-openai" {
                // Let the switch toast go (an action toast lives 8 s): this
                // is the settled in-use page.
                for _ in 0..20 {
                    std::thread::sleep(Duration::from_millis(500));
                    frame(&mut cx);
                }
            }
        }
        "model-menu" => {
            anthropic_in_use(&mut cx, &frame, true);
            click(&mut cx, "reader-model");
            frame(&mut cx);
        }
        "could-not-reach" => {
            anthropic_in_use(&mut cx, &frame, true);
            seed(&mut cx, Provider::Anthropic, KeyCheck::TimedOut);
            frame(&mut cx);
        }
        "offline" => {
            anthropic_in_use(&mut cx, &frame, true);
            seed(&mut cx, Provider::Anthropic, KeyCheck::NoNetwork);
            frame(&mut cx);
            click(&mut cx, "Anthropic");
            frame(&mut cx);
        }
        "failed-save" => {
            open_reader(&mut cx);
            frame(&mut cx);
            click(&mut cx, "OpenAI");
            frame(&mut cx);
            cx.update(|app| {
                let field = app.global_mut::<ReaderUi>().field.clone();
                {
                    let ui = app.global_mut::<ReaderUi>();
                    ui.editing = true;
                    ui.key_provider = Some(Provider::OpenAi);
                    ui.store_failed = true;
                }
                field.update(app, |f, cx| f.set_text("sk-failed-save-7777", cx));
            });
            frame(&mut cx);
        }
        "removing" => {
            anthropic_in_use(&mut cx, &frame, true);
            click(&mut cx, "reader-remove");
            frame(&mut cx);
        }
        // The owner's QA states of the Delu AI page, as the 16 Dec pictures
        // show them (no server, no keychain, made-up keys in the test store).
        "nothing-connected" => {
            open_reader(&mut cx);
            frame(&mut cx);
        }
        "permission-missing" => {
            anthropic_in_use(&mut cx, &frame, true);
            ws.update(&mut cx, |w, cx| {
                w.set_pref(|p| p.reader.consent_once = false, cx);
            });
            frame(&mut cx);
        }
        "row-open-no-key" => {
            anthropic_in_use(&mut cx, &frame, true);
            click(&mut cx, "OpenAI");
            frame(&mut cx);
        }
        "key-refused" => {
            anthropic_in_use(&mut cx, &frame, true);
            cx.update(|app| {
                crate::delu_settings::save_test_key(app, Provider::OpenAi, "sk-test-000000000");
                crate::delu_settings::seed_test_key_check(app, Provider::OpenAi, KeyCheck::Refused);
            });
            frame(&mut cx);
            click(&mut cx, "OpenAI");
            frame(&mut cx);
        }
        // The Google and OpenRouter rows: the key field, a refused key that is
        // another service's, the model menu and the sheet asked before a send.
        "connect-google" | "connect-openrouter" | "refused-openrouter" | "models-openrouter"
        | "models-google" | "sheet-google" | "sheet-openrouter" => {
            let p = if state.ends_with("google") {
                Provider::Google
            } else {
                Provider::OpenRouter
            };
            let name = p.name();
            if state.starts_with("connect") {
                open_reader(&mut cx);
                frame(&mut cx);
                click(&mut cx, name);
                frame(&mut cx);
            } else if state.starts_with("refused") {
                open_reader(&mut cx);
                frame(&mut cx);
                cx.update(|app| {
                    crate::delu_settings::save_test_key(app, p, "AIzaSy-test-00000000");
                    crate::delu_settings::seed_test_key_check(app, p, KeyCheck::Refused);
                    app.global_mut::<ReaderUi>()
                        .wrong_service
                        .insert(p, Provider::Google);
                });
                frame(&mut cx);
                click(&mut cx, name);
                frame(&mut cx);
            } else {
                cx.update(|app| {
                    crate::delu_settings::save_test_key(app, p, "test-key-000000000");
                });
                let consented = state.starts_with("models");
                ws.update(&mut cx, |w, cx| {
                    w.set_pref(
                        |prefs| {
                            prefs.reader.provider = p;
                            prefs.reader.consent_once = consented;
                        },
                        cx,
                    );
                });
                open_reader(&mut cx);
                frame(&mut cx);
                seed(&mut cx, p, KeyCheck::Works(p.models()[0].to_owned()));
                if p == Provider::OpenRouter {
                    ws.update(&mut cx, |_, cx| {
                        crate::delu_settings::seed_test_live_models(
                            cx,
                            p,
                            &[
                                "anthropic/claude-haiku-5.5",
                                "openai/gpt-6.1-terra",
                                "deepseek/deepseek-v4.1-flash:free",
                                "google/gemma-4-31b-it:free",
                                "openai/gpt-oss-120b:free",
                                "mistralai/mistral-medium-4",
                                "qwen/qwen4-plus",
                            ],
                        );
                    });
                }
                frame(&mut cx);
                if consented {
                    click(&mut cx, "reader-model");
                } else {
                    ws.update(&mut cx, |_, cx| crate::delu_consent::review(cx));
                }
                frame(&mut cx);
            }
        }
        "more-open" => {
            anthropic_in_use(&mut cx, &frame, true);
            cx.update(|app| crate::delu_settings::set_reader_advanced_open(app, true));
            frame(&mut cx);
        }
        "header-hint" => {
            anthropic_in_use(&mut cx, &frame, false);
            ws.update(&mut cx, |w, cx| {
                w.set_pref(
                    |p| {
                        p.reader
                            .set_model_for(Provider::Anthropic, "claude-sonnet-5-5")
                    },
                    cx,
                );
            });
            // Still on the note: point at the header mark.
            frame(&mut cx);
            // At phone width the compact bar drops the status block (and
            // its hint) whole: the mark stands in the bottom pill with no
            // tip to hover. The picture then is the plain phone note.
            let tip = cx
                .update_window(any, |_, window, _| window.debug_bounds("reader-mark-tip"))
                .ok()
                .flatten()
                .map(|b| b.center());
            if let Some(tip) = tip {
                cx.update_window(any, |_, window, cx| {
                    window.dispatch_event(
                        PlatformInput::MouseMove(gpui::MouseMoveEvent {
                            position: tip,
                            pressed_button: None,
                            modifiers: Modifiers::default(),
                        }),
                        cx,
                    );
                    if window.needs_draw() {
                        window.draw(cx).clear(cx);
                    }
                })
                .expect("the hover");
                cx.run_until_parked();
                for _ in 0..6 {
                    std::thread::sleep(Duration::from_millis(200));
                    frame(&mut cx);
                }
            }
        }
        "getting-started" => {
            anthropic_in_use(&mut cx, &frame, false);
            ws.update(&mut cx, |w, cx| {
                w.set_pref(|p| p.getting_started_seen = false, cx);
                w.gs_open_at(5, false, cx);
                cx.notify();
            });
            cx.run_until_parked();
            for _ in 0..4 {
                std::thread::sleep(Duration::from_millis(200));
                frame(&mut cx);
            }
        }
        "getting-started-picker" | "getting-started-picker-long" => {
            // The last Getting started screen with a provider in use and its model picker open.
            // Opened with nothing connected; the key lands during the visit, so the connected
            // row stays open onto the "Delu uses ..." sentence and its picker.
            ws.update(&mut cx, |w, cx| {
                w.set_pref(|p| p.getting_started_seen = false, cx);
                w.gs_open_at(5, false, cx);
                cx.notify();
            });
            cx.run_until_parked();
            frame(&mut cx);
            anthropic_in_use(&mut cx, &frame, false);
            for _ in 0..4 {
                std::thread::sleep(Duration::from_millis(200));
                frame(&mut cx);
            }
            if state == "getting-started-picker-long" {
                // a long list: the Settings menu's filter row and height cap show
                let ids: Vec<String> = (0..40).map(|i| format!("claude-sample-{i:02}")).collect();
                let refs: Vec<&str> = ids.iter().map(String::as_str).collect();
                ws.update(&mut cx, |_, cx| {
                    crate::delu_settings::seed_test_live_models(
                        cx,
                        crate::delu_settings::Provider::Anthropic,
                        &refs,
                    );
                });
                frame(&mut cx);
            }
            click(&mut cx, "reader-model");
            frame(&mut cx);
        }
        other => panic!("unknown AI_SHOT_STATE {other:?}"),
    }

    // Page fades run on the test clock: move it, or the page stays unpainted.
    for _ in 0..10 {
        cx.advance_clock(Duration::from_millis(50));
        frame(&mut cx);
    }
    std::thread::sleep(Duration::from_millis(600));
    cx.run_until_parked();
    for _ in 0..3 {
        frame(&mut cx);
    }
    let image = cx
        .update_window(any, |_, window, cx| window.render_offscreen(cx))
        .expect("a window frame")
        .expect("the scene renders");
    image.save(&shot).expect("the PNG");
    println!(
        "ai-settings shot: wrote {} {}x{}",
        shot.display(),
        image.width(),
        image.height()
    );
}

/// The comments sheet and the bar's sentence popover, one picture per row of
/// the sentence table: 390, 360 and 320 with and without comments, the desktop
/// popover at 1440, and the permission with its banner up (the bar and the
/// phone), all light and dark. `TONE_SHOT_DIR` names the folder (inert
/// otherwise; a JSON beside each PNG records the sentence, action and boxes).
///
/// ```sh
/// TONE_SHOT_DIR=target/shots/tone-live \
///   cargo xtask shot tone-sheet
/// ```
#[test]
#[ignore = "a picture tool, not a check: run it with cargo xtask shot tone-sheet"]
fn tone_sheet_offscreen() {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    use crate::delu_reader::state::{Card, CoreKind};
    use delu_annot::{Anchor, Annotation, Author, Kind};

    let Ok(dir_raw) = std::env::var("TONE_SHOT_DIR") else {
        return;
    };
    let dir = std::path::PathBuf::from(dir_raw);
    std::fs::create_dir_all(&dir).expect("shots dir");

    let lib = delu_doc::test_dir::test_dir("delu-tone-shot");
    std::fs::write(
        lib.join("Plan.md"),
        "# Plan\n\nEveryone always agrees with this claim and nobody has ever shown otherwise at all. A second paragraph follows it here.\n",
    )
    .expect("shot note");

    let root = delu_doc::app_dirs::reset_test_root("tone-sheet-offscreen");
    crate::settings::clear_prefs_for_test();
    crate::settings::set_has_folders(false);
    delu_doc::store::Store::set_active_dir(&root);
    crate::settings::load();
    let mut prefs = crate::settings::prefs();
    prefs.getting_started_seen = true;
    crate::settings::set_prefs_for_test(prefs);

    let text = std::sync::Arc::new(gpui_platform_apple::AppleTextSystem::new());
    let mut cx = HeadlessAppContext::with_platform(
        text,
        std::sync::Arc::new(crate::assets::Assets),
        gpui_platform::current_headless_renderer,
    );
    cx.update(|cx| {
        crate::delu_fonts::load(cx);
        cx.set_global(SharedStore::with_top_folders(
            delu_doc::top_folders::TopFolders::transient(),
        ));
        cx.global::<SharedStore>()
            .add_folder(&lib)
            .expect("the library folder");
    });
    cx.run_until_parked();

    /// A window at `size` over the one library, with Plan open.
    fn open(
        cx: &mut HeadlessAppContext,
        (w, h): (f32, f32),
    ) -> (gpui::Entity<Workspace>, AnyWindowHandle) {
        let handle = cx
            .open_window(gpui::size(gpui::px(w), gpui::px(h)), |window, cx| {
                cx.new(|cx| Workspace::new(window, cx))
            })
            .expect("a window");
        cx.run_until_parked();
        let ws = handle.root(cx).expect("the workspace root");
        if let Some(id) = cx.update(|app| {
            ws.read(app)
                .entries
                .iter()
                .find(|e| e.title == "Plan")
                .map(|e| e.id.clone())
        }) {
            handle
                .update(cx, |w, window, cx| w.open(&id, window, cx))
                .expect("the note opens");
            cx.run_until_parked();
        }
        (ws, handle.into())
    }

    let frame =
        |cx: &mut HeadlessAppContext, ws: &gpui::Entity<Workspace>, any: AnyWindowHandle| {
            cx.update(|app| {
                // The margin is its own entity: a state set on the reader redraws
                // only when the margin is told too (as its own methods do).
                ws.update(app, |w, cx| {
                    if let Some(m) = w.reader.margin.clone() {
                        m.update(cx, |_, cx| cx.notify());
                    }
                    cx.notify();
                });
            });
            cx.update_window(any, |_, window, cx| {
                window.draw(cx).clear(cx);
            })
            .expect("a frame");
            cx.run_until_parked();
        };
    let settle =
        |cx: &mut HeadlessAppContext, ws: &gpui::Entity<Workspace>, any: AnyWindowHandle| {
            for _ in 0..10 {
                cx.advance_clock(Duration::from_millis(50));
                frame(cx, ws, any);
            }
            // Arrival fades and the theme's cross-fade run on the real clock in
            // these captures: a still frame is what the comparison wants.
            std::thread::sleep(Duration::from_millis(700));
            cx.run_until_parked();
            frame(cx, ws, any);
        };
    let rect = |cx: &mut HeadlessAppContext, any: AnyWindowHandle, name: &'static str| {
        cx.update_window(any, |_, window, _| window.debug_bounds(name))
            .ok()
            .flatten()
            .map(|b| {
                serde_json::json!({
                    "x": f32::from(b.origin.x), "y": f32::from(b.origin.y),
                    "w": f32::from(b.size.width), "h": f32::from(b.size.height),
                })
            })
    };
    let shot =
        |cx: &mut HeadlessAppContext, any: AnyWindowHandle, name: &str, info: serde_json::Value| {
            let image = cx.capture_screenshot(any).expect("a screenshot");
            image.save(dir.join(name)).expect("the PNG");
            std::fs::write(
                dir.join(name.replace(".png", ".json")),
                serde_json::to_vec_pretty(&info).expect("json"),
            )
            .expect("the shot JSON");
        };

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
    let mut annotation = Annotation::new(
        "a1",
        "n1",
        Kind::Counterpoint,
        Author::Ai {
            model: "mock".into(),
        },
        Anchor::from_range("Everyone always agrees", 2, 26),
        0,
    );
    annotation.title = "Paint and punctuality".into();
    annotation.body =
        "A painted lane is cheap, but a bus stuck behind parked cars still arrives late.".into();
    annotation.question_for_author =
        Some("What keeps the lane clear enough that the bus arrives on time?".into());
    let card = Card::from_annotation(&annotation, &|_| None);

    let dress = |cx: &mut HeadlessAppContext, dark: bool| {
        let mut prefs = crate::settings::prefs();
        prefs.appearance = if dark { "dark".into() } else { "light".into() };
        crate::settings::set_prefs_for_test(prefs);
        cx.update(|cx| {
            crate::settings::sync_dark(cx);
            crate::themes::load(&crate::settings::prefs().theme_id(), false, Vec::new);
        });
    };
    let themed = |dark: bool| if dark { "dark" } else { "light" };
    let commented = |with: bool| if with { "with-comments" } else { "no-comments" };
    // The banner's × (the window has drawn, so its sheet record exists).
    let close_banner =
        |cx: &mut HeadlessAppContext, ws: &gpui::Entity<Workspace>, any: AnyWindowHandle| {
            frame(cx, ws, any);
            cx.update(|app| crate::delu_consent::hide_banner(app, ws.entity_id()));
            frame(cx, ws, any);
        };
    // How far inside its 16 px box the x's stroke ends (assets/icons/x.svg).
    let ink_inset = 16. * (24. - 17.81) / 24.;
    let n = |b: &serde_json::Value, k: &str| b[k].as_f64().unwrap_or_default();

    // The phone: the comments sheet at 390 and 320, with and without comments,
    // the banner closed (the sheet says the permission sentence itself).
    for width in [390., 360., 320.] {
        // A window per width: a resized one keeps its first layout here.
        let (phone, phone_win) = open(&mut cx, (width, 844.));
        cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
        close_banner(&mut cx, &phone, phone_win);
        for with_comments in [false, true] {
            for dark in [false, true] {
                dress(&mut cx, dark);
                for (name, kind) in &states {
                    phone.update(&mut cx, |w, cx| {
                        w.reader.set_core_kind_for_test(kind);
                        w.reader.cards = if with_comments {
                            vec![card.clone()]
                        } else {
                            Vec::new()
                        };
                        w.reader.selected = with_comments.then(|| card.id.clone());
                        w.reader.sheet_alone = !with_comments;
                        cx.notify();
                    });
                    settle(&mut cx, &phone, phone_win);
                    let (sentence, action) = cx.update(|app| {
                        let r = phone.read(app);
                        let (s, a) = r
                            .reader
                            .sentence(app, phone.entity_id())
                            .unwrap_or_default();
                        (s, a.map(|a| format!("{a:?}")).unwrap_or_default())
                    });
                    let close = rect(&mut cx, phone_win, "sheet-close");
                    let glyph = rect(&mut cx, phone_win, "sheet-close-glyph");
                    let sentence_box = rect(&mut cx, phone_win, "sheet-sentence");
                    let action_box = rect(&mut cx, phone_win, "sheet-sentence-action");
                    let pin = rect(&mut cx, phone_win, "card-pin");
                    let picture = format!(
                        "v7-{name}-{}-{}-{width}",
                        commented(with_comments),
                        themed(dark)
                    );
                    shot(
                        &mut cx,
                        phone_win,
                        &format!("{picture}.png"),
                        serde_json::json!({
                            "picture": picture, "sentence": sentence, "action": action,
                            "close": close, "sentenceBox": sentence_box,
                            "actionBox": action_box, "pin": pin,
                        }),
                    );
                    // In the real face every action keeps its label 8 px inside.
                    for (button, label) in [
                        ("act-fair", "act-fair-label"),
                        ("act-dismiss", "act-dismiss-label"),
                        ("act-argue", "act-argue-label"),
                    ] {
                        let (Some(b), Some(l)) = (
                            rect(&mut cx, phone_win, button),
                            rect(&mut cx, phone_win, label),
                        ) else {
                            continue;
                        };
                        assert!(
                            n(&l, "x") - n(&b, "x") >= 8.
                                && n(&b, "x") + n(&b, "w") - n(&l, "x") - n(&l, "w") >= 8.,
                            "{picture}: {button} keeps 8 px inside: {l} in {b}"
                        );
                    }
                    let sentence_box = sentence_box.expect("the sentence is drawn");
                    let sheet = rect(&mut cx, phone_win, "touch-sheet").expect("the sheet");
                    assert_eq!(n(&sheet, "w"), f64::from(width), "{picture}: the width");
                    let close = close.expect("the close");
                    assert_eq!(
                        (n(&close, "w"), n(&close, "h")),
                        (44., 44.),
                        "{picture}: the close keeps its 44 px target"
                    );
                    let glyph = glyph.expect("the glyph");
                    let below = if with_comments { &pin } else { &action_box };
                    if let Some(b) = below {
                        let ink = n(&glyph, "x") + n(&glyph, "w") - ink_inset;
                        assert!(
                            (ink - n(b, "x") - n(b, "w")).abs() <= 0.5,
                            "{picture}: the x lines up with the button below"
                        );
                    }
                    if let Some(a) = &action_box {
                        assert_eq!(
                            n(a, "h"),
                            if with_comments { 44. } else { 48. },
                            "{picture}: the action's height"
                        );
                        if width == 390.
                            && with_comments
                            && matches!(*name, "reading" | "answer-unreadable")
                        {
                            assert!(
                                n(a, "y") < n(&sentence_box, "y") + n(&sentence_box, "h"),
                                "{picture}: one line in the real face"
                            );
                        }
                    }
                    phone.update(&mut cx, |w, cx| {
                        w.reader.sheet_alone = false;
                        w.reader.selected = None;
                        cx.notify();
                    });
                    settle(&mut cx, &phone, phone_win);
                }
            }
        }
    }
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, false));

    // The desktop popover at 1440, once per row (the banner closed).
    let (desk, desk_win) = open(&mut cx, (1440., 900.));
    close_banner(&mut cx, &desk, desk_win);
    for dark in [false, true] {
        dress(&mut cx, dark);
        for (name, kind) in &states {
            frame(&mut cx, &desk, desk_win);
            desk.update(&mut cx, |w, cx| {
                w.reader.set_core_kind_for_test(kind);
                w.reader.stopped_open = false;
                cx.notify();
            });
            frame(&mut cx, &desk, desk_win);
            desk.update(&mut cx, |w, cx| {
                w.reader.stopped_open = true;
                cx.notify();
            });
            settle(&mut cx, &desk, desk_win);
            let popover = rect(&mut cx, desk_win, "reader-sentence");
            let action_box = rect(&mut cx, desk_win, "reader-sentence-action");
            let (sentence, action) = cx.update(|app| {
                let r = desk.read(app);
                let (s, a) = r.reader.sentence(app, desk.entity_id()).unwrap_or_default();
                (s, a.map(|a| format!("{a:?}")).unwrap_or_default())
            });
            let picture = format!("v7-{name}-popover-{}-1440", themed(dark));
            assert!(popover.is_some(), "{picture}: the popover is up");
            shot(
                &mut cx,
                desk_win,
                &format!("{picture}.png"),
                serde_json::json!({
                    "picture": picture, "sentence": sentence, "action": action,
                    "popover": popover, "actionBox": action_box,
                }),
            );
            desk.update(&mut cx, |w, cx| {
                w.reader.stopped_open = false;
                cx.notify();
            })
        }
    }

    // The permission with its banner up, from a real hold: a provider with a
    // key and no yes. The bar, the phone's comments, and the review a press
    // opens when there are none.
    cx.update(|cx| {
        crate::delu_settings::use_test_secrets(cx);
        crate::delu_settings::save_test_key(
            cx,
            crate::delu_settings::Provider::Anthropic,
            "sk-test-000000000000",
        );
    });
    let hold = |cx: &mut HeadlessAppContext, ws: &gpui::Entity<Workspace>, any: AnyWindowHandle| {
        ws.update(cx, |w, cx| {
            w.set_pref(
                |p| {
                    p.reader.provider = crate::delu_settings::Provider::Anthropic;
                    p.reader.model.clear();
                    p.reader.consent_once = false;
                    p.reader.confirmed.clear();
                },
                cx,
            );
        });
        settle(cx, ws, any);
    };
    for dark in [false, true] {
        dress(&mut cx, dark);
        for width in [720., 760., 900., 1440.] {
            let (ws, win) = open(&mut cx, (width, 900.));
            hold(&mut cx, &ws, win);
            // The pref write puts the stored look back: dress after it.
            dress(&mut cx, dark);
            settle(&mut cx, &ws, win);
            let words = rect(&mut cx, win, "reader-held-words");
            let picture = format!("v7-permission-missing-bar-{}-{width}", themed(dark));
            println!(
                "{picture}: banner {} held {} words {}",
                rect(&mut cx, win, "consent-banner").is_some(),
                rect(&mut cx, win, "reader-held").is_some(),
                words.is_some()
            );
            if width >= 900. {
                assert!(
                    rect(&mut cx, win, "consent-banner").is_some()
                        && rect(&mut cx, win, "reader-held").is_some()
                        && words.is_some(),
                    "{picture}: held, with its banner and words"
                );
            }
            shot(
                &mut cx,
                win,
                &format!("{picture}.png"),
                serde_json::json!({ "picture": picture, "words": words }),
            );
        }
        for width in [390., 320.] {
            for with_comments in [false, true] {
                let (ws, win) = open(&mut cx, (width, 844.));
                cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
                hold(&mut cx, &ws, win);
                dress(&mut cx, dark);
                if with_comments {
                    ws.update(&mut cx, |w, cx| {
                        w.reader.cards = vec![card.clone()];
                        cx.notify();
                    });
                }
                // the bar's Delu: the pill
                cx.update_window(win, |_, window, cx| {
                    ws.update(cx, |w, cx| w.reader_toggle_notes(window, cx));
                })
                .expect("the press");
                settle(&mut cx, &ws, win);
                let picture = format!(
                    "v7-permission-missing-banner-{}-{}-{width}",
                    commented(with_comments),
                    themed(dark)
                );
                assert_eq!(
                    rect(&mut cx, win, "touch-sheet").is_some(),
                    with_comments,
                    "{picture}: the sheet is for comments"
                );
                assert_eq!(
                    cx.update(|app| crate::delu_consent::is_open(app, ws.entity_id())),
                    !with_comments,
                    "{picture}: with none the review opens"
                );
                assert!(
                    rect(&mut cx, win, "sheet-sentence").is_none(),
                    "{picture}: said once"
                );
                shot(
                    &mut cx,
                    win,
                    &format!("{picture}.png"),
                    serde_json::json!({ "picture": picture }),
                );
                cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, false));
            }
        }
    }
}

/// Every clash screen of `design/mockup-sync-clash.html` (frames 1, 2, 3, 4, 7 and 9), at
/// 1280x800 and 390x844, light and dark: `CLASH_SHOT_DIR` takes one PNG each, named
/// `<screen>-<width>-<look>.png`. The 390 pictures are frame 4 and the phone's forms of the rest.
///
/// ```sh
/// CLASH_SHOT_DIR=/tmp/clash cargo xtask shot clash
/// ```
#[test]
#[ignore = "a picture tool, not a check: run it with cargo xtask shot clash"]
fn clash_offscreen() {
    let Ok(dir_raw) = std::env::var("CLASH_SHOT_DIR") else {
        return;
    };
    let dir = std::path::PathBuf::from(dir_raw);
    std::fs::create_dir_all(&dir).expect("shots dir");

    const HEAD: &str = "# A street is a room without a ceiling\n\n";
    const BEFORE: &str = "The mist had settled into the dip by the bridge.\n\n";
    const AFTER: &str = "\n\nBy the old mill the path turns toward the water.\n";
    const MAPS: &str = "We talked about the maps we had folded into the side pocket.";
    const LETTERS: &str =
        "We talked about the letters we had folded into the side pocket of the bag.";
    let pair = |mine: &str, theirs: &str| {
        let line = |s: &str| {
            if s.is_empty() {
                String::new()
            } else {
                format!("{s}\n")
            }
        };
        format!(
            "<!-- delu-clash -->\n{}<!-- delu-clash-also -->\n{}<!-- /delu-clash -->",
            line(mine),
            line(theirs)
        )
    };
    let note = |body: String| format!("{HEAD}{BEFORE}{body}{AFTER}");
    let notes: [(&str, String); 9] = [
        ("paragraph", note(pair(MAPS, LETTERS))),
        (
            "sentence",
            note(
                "The ferryman chalked his timetable by the steps. <!-- delu-clash -->Nobody had ever seen him use it.<!-- delu-clash-also -->Half the village doubted he ever read it.<!-- /delu-clash --> The board is still there."
                    .to_string(),
            ),
        ),
        (
            "list",
            note(format!(
                "- Ask the miller about the winter timetable.\n{}\n- Borrow the hand lens from the ferry steps.",
                pair(
                    "- Walk the bank path before the fog lifts.",
                    "- Walk the bank path after the fog lifts."
                )
            )),
        ),
        (
            "table",
            note(pair(
                "| Day | Ferry |\n| --- | --- |\n| Monday | dusk |\n| Tuesday | ten |\n| Friday | noon |",
                "| Day | Ferry |\n| --- | --- |\n| Monday | dawn |\n| Tuesday | ten |\n| Friday | noon |",
            )),
        ),
        (
            "property",
            format!(
                "---\nmood: calm\n---\n<!-- delu-clash -->\nmood: bright\n<!-- /delu-clash -->\n\n{HEAD}{BEFORE}"
            ),
        ),
        ("deleted", note(pair("", LETTERS))),
        ("unknown", note(pair(MAPS, LETTERS))),
        ("kept", note(pair(MAPS, LETTERS))),
        (
            "several",
            note(pair(
                &format!("{MAPS}\n\nYours had the ferry on it, and a ring from a cup."),
                "We never took the maps out. The letters were enough, and the path was plain.",
            )),
        ),
    ];
    // (picture, note, the caret on the clash, the choices open)
    let screens: [(&str, &str, bool, bool); 20] = [
        ("f1-paragraph", "paragraph", false, false),
        ("f2-on-it", "paragraph", true, false),
        ("f2-choices", "paragraph", true, true),
        ("f3-sentence", "sentence", false, false),
        ("f3-sentence-on-it", "sentence", true, false),
        ("f7-list", "list", false, false),
        ("f7-list-on-it", "list", true, false),
        ("f7-table", "table", false, false),
        ("f7-table-on-it", "table", true, false),
        ("f7-property", "property", false, false),
        ("f7-property-on-it", "property", true, false),
        ("f7-deleted", "deleted", false, false),
        ("f7-deleted-on-it", "deleted", true, false),
        ("f7-deleted-choices", "deleted", true, true),
        ("f7-unknown", "unknown", false, false),
        ("f7-unknown-choices", "unknown", true, true),
        ("f6-kept-mine", "kept", false, true),
        ("f8-focus", "paragraph", false, false),
        ("f9-several", "several", false, false),
        ("f9-several-on-it", "several", true, false),
    ];

    let lib = delu_doc::test_dir::test_dir("delu-clash-shot");
    for (name, text) in &notes {
        std::fs::write(lib.join(format!("{name}.md")), text).expect("shot note");
    }
    let root = delu_doc::app_dirs::reset_test_root("clash-offscreen");
    crate::settings::clear_prefs_for_test();
    crate::settings::set_has_folders(false);
    delu_doc::store::Store::set_active_dir(&root);
    crate::settings::load();
    let mut prefs = crate::settings::prefs();
    prefs.getting_started_seen = true;
    crate::settings::set_prefs_for_test(prefs);

    let text = std::sync::Arc::new(gpui_platform_apple::AppleTextSystem::new());
    let mut cx = HeadlessAppContext::with_platform(
        text,
        std::sync::Arc::new(crate::assets::Assets),
        gpui_platform::current_headless_renderer,
    );
    cx.update(|cx| {
        crate::delu_fonts::load(cx);
        cx.set_global(SharedStore::with_top_folders(
            delu_doc::top_folders::TopFolders::transient(),
        ));
        cx.global::<SharedStore>()
            .add_folder(&lib)
            .expect("the library folder");
    });
    cx.run_until_parked();

    let dress = |cx: &mut HeadlessAppContext, dark: bool| {
        let mut prefs = crate::settings::prefs();
        prefs.appearance = if dark { "dark".into() } else { "light".into() };
        crate::settings::set_prefs_for_test(prefs);
        cx.update(|cx| {
            crate::settings::sync_dark(cx);
            crate::themes::load(&crate::settings::prefs().theme_id(), false, Vec::new);
        });
    };
    let frame =
        |cx: &mut HeadlessAppContext, ws: &gpui::Entity<Workspace>, any: AnyWindowHandle| {
            cx.update(|app| ws.update(app, |_, cx| cx.notify()));
            cx.update_window(any, |_, window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            })
            .expect("a frame");
            cx.run_until_parked();
        };
    let settle =
        |cx: &mut HeadlessAppContext, ws: &gpui::Entity<Workspace>, any: AnyWindowHandle| {
            settle_frames(cx, any);
            std::thread::sleep(Duration::from_millis(400));
            cx.run_until_parked();
            frame(cx, ws, any);
        };

    for (w, h) in [(1280., 800.), (390., 844.)] {
        cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, w < 600.));
        for (picture, of, on_it, choices) in screens {
            for dark in [false, true] {
                // The note a choice settled is written again for the next look.
                if of == "kept" {
                    let (_, text) = notes.iter().find(|(n, _)| *n == of).expect("the note");
                    std::fs::write(lib.join(format!("{of}.md")), text).expect("shot note");
                }
                // A window each: nothing of the last screen's menu or ring stays.
                let handle = cx
                    .open_window(gpui::size(gpui::px(w), gpui::px(h)), |window, cx| {
                        cx.new(|cx| Workspace::new(window, cx))
                    })
                    .expect("a window");
                cx.run_until_parked();
                // After the window: opening one loads the preferences again, look and all.
                dress(&mut cx, dark);
                let ws = handle.root(&mut cx).expect("the workspace root");
                let any: AnyWindowHandle = handle.into();
                let id = cx
                    .update(|app| {
                        let ws = ws.read(app);
                        ws.entries
                            .iter()
                            .find(|e| {
                                ws.store
                                    .file_path(&e.key())
                                    .is_some_and(|p| p.file_stem().is_some_and(|s| s == of))
                            })
                            .map(|e| e.id.clone())
                    })
                    .expect("the note is listed");
                handle
                    .update(&mut cx, |ws, window, cx| ws.open(&id, window, cx))
                    .expect("the note opens");
                cx.run_until_parked();
                frame(&mut cx, &ws, any);
                handle
                    .update(&mut cx, |ws, window, cx| {
                        ws.refresh_clash_info(cx);
                        let ed = ws.editor.clone().expect("the note is open");
                        window.focus(&ed.read(cx).focus.clone(), cx);
                        ed.update(cx, |e, cx| {
                            // What a sync would have recorded: whose the words are.
                            if of != "unknown" {
                                for pair in &mut e.clash_info.pairs {
                                    pair.mine_first = Some(true);
                                    pair.device = "Pixel".into();
                                    pair.rel = "2 min ago".into();
                                }
                            }
                            e.invalidate_clashes();
                            let units = e.core.units();
                            let at = if on_it {
                                units.iter().find(|u| e.core.is_clash(u.id))
                            } else {
                                units.iter().rev().find(|u| !e.core.is_clash(u.id))
                            };
                            let at = at.expect("a block for the caret").id;
                            let end = if on_it { 0 } else { e.core.len_of(at) };
                            e.core.sel = Selection::caret(Pos::new(at, end));
                            cx.notify();
                        });
                    })
                    .expect("the labels and the caret");
                settle(&mut cx, &ws, any);
                if choices {
                    let press = |cx: &mut HeadlessAppContext, name: &'static str| {
                        let center = cx
                            .update_window(any, |_, window, _| window.debug_bounds(name))
                            .ok()
                            .flatten()
                            .expect("it is drawn")
                            .center();
                        for input in [
                            PlatformInput::MouseDown(MouseDownEvent {
                                button: MouseButton::Left,
                                position: center,
                                modifiers: Modifiers::default(),
                                click_count: 1,
                                first_mouse: false,
                            }),
                            PlatformInput::MouseUp(gpui::MouseUpEvent {
                                button: MouseButton::Left,
                                position: center,
                                modifiers: Modifiers::default(),
                                click_count: 1,
                            }),
                        ] {
                            cx.update_window(any, |_, window, cx| {
                                window.dispatch_event(input, cx);
                            })
                            .expect("a press");
                            cx.run_until_parked();
                        }
                    };
                    press(&mut cx, "clash-label-0");
                    settle(&mut cx, &ws, any);
                    // Frame 6: what a choice leaves, with its message.
                    if picture.starts_with("f6") {
                        press(&mut cx, "clash-keep-mine");
                        settle(&mut cx, &ws, any);
                    }
                }
                if picture.starts_with("f8") {
                    handle
                        .update(&mut cx, |ws, window, cx| ws.toggle_focus(window, cx))
                        .expect("focus mode");
                    settle(&mut cx, &ws, any);
                }
                let look = if dark { "dark" } else { "light" };
                cx.capture_screenshot(any)
                    .expect("a screenshot")
                    .save(dir.join(format!("{picture}-{w}-{look}.png")))
                    .expect("the PNG");
                cx.update_window(any, |_, window, _| window.remove_window())
                    .expect("the window closes");
                cx.run_until_parked();
            }
        }
    }
}

/// Pictures of a narrow window at 900 and 700, light and dark, in the folder
/// `DELU_NARROW_WINDOW_SHOTS`: the sidebar's drawer open, a row held over a folder's row, the note
/// moved there with the drawer still open, and the Connections panel over or beside the note.
/// The library is a temporary one the test writes.
#[test]
#[ignore = "a picture tool, not a check: run it with cargo xtask shot narrow-window"]
fn narrow_window_offscreen() {
    let Ok(dir) = std::env::var("DELU_NARROW_WINDOW_SHOTS") else {
        return;
    };
    let dir = std::path::PathBuf::from(dir);
    std::fs::create_dir_all(&dir).expect("shots dir");
    for dark in [false, true] {
        for width in [900., 700.] {
            narrow_window_pictures(&dir, width, dark);
        }
    }
}

/// One window of [`narrow_window_offscreen`].
fn narrow_window_pictures(dir: &std::path::Path, width: f32, dark: bool) {
    let look = if dark { "dark" } else { "light" };
    let root = delu_doc::app_dirs::reset_test_root("narrow-window-offscreen");
    crate::settings::clear_prefs_for_test();
    crate::settings::set_has_folders(false);
    delu_doc::store::Store::set_active_dir(&root);
    crate::settings::load();
    let lib = root.join("Notes");
    std::fs::create_dir_all(lib.join("Archive")).expect("the library");
    for (name, body) in [
        (
            "Parking.md",
            "# Parking\n\nCities copy the same parking quota, and nobody counts the empty spaces. See [[Newsletter]].\n\nA quota set once stays for decades. The street outside pays for it.\n",
        ),
        (
            "Newsletter.md",
            "# Newsletter\n\nWhat to send on Friday: [[Parking]].\n",
        ),
        ("Archive/Old.md", "# Old\n\nKept for later.\n"),
    ] {
        std::fs::write(lib.join(name), body).expect("a note");
    }
    let text = std::sync::Arc::new(gpui_platform_apple::AppleTextSystem::new());
    let assets: std::sync::Arc<dyn gpui::AssetSource> = std::sync::Arc::new(crate::assets::Assets);
    let mut cx = HeadlessAppContext::with_platform(text, assets, || {
        gpui_platform::current_headless_renderer()
    });
    cx.update(|cx| {
        crate::delu_fonts::load(cx);
        cx.set_global(SharedStore::with_top_folders(
            delu_doc::top_folders::TopFolders::transient(),
        ));
        cx.global::<SharedStore>()
            .add_folder(&lib)
            .expect("the library folder");
    });
    cx.run_until_parked();
    let handle = cx
        .open_window(gpui::size(px(width), px(800.)), |window, cx| {
            cx.new(|cx| Workspace::new(window, cx))
        })
        .expect("a window");
    cx.run_until_parked();
    let mut prefs = crate::settings::prefs();
    prefs.appearance = look.into();
    crate::settings::set_prefs_for_test(prefs);
    cx.update(|cx| {
        crate::settings::sync_dark(cx);
        crate::themes::load(&crate::settings::prefs().theme_id(), false, Vec::new);
    });
    let ws = handle.root(&mut cx).expect("the workspace root");
    let any: AnyWindowHandle = handle.into();
    let key = |cx: &mut HeadlessAppContext, rel: &str| {
        cx.update(|app| {
            let w = ws.read(app);
            let found = w.entries.iter().find(|e| e.meta.rel == rel);
            found.unwrap_or_else(|| panic!("{rel} is listed")).key()
        })
    };
    let (note, folder) = (key(&mut cx, "Parking.md"), key(&mut cx, "Archive"));
    let moved = key(&mut cx, "Newsletter.md");
    handle
        .update(&mut cx, |w, window, cx| {
            w.open(note.id(), window, cx);
            w.reader_open(window, cx);
        })
        .expect("the note opens");
    // the note's arrival runs on the real clock
    std::thread::sleep(Duration::from_millis(600));
    settle_frames(&mut cx, any);
    let shot = |cx: &mut HeadlessAppContext, name: &str| {
        cx.capture_screenshot(any)
            .expect("a screenshot")
            .save(dir.join(format!("{name}-{width}-{look}.png")))
            .expect("the PNG");
    };
    handle
        .update(&mut cx, |w, window, cx| w.toggle_drawer(window, cx))
        .expect("the drawer");
    settle_frames(&mut cx, any);
    shot(&mut cx, "drawer");
    let row = |cx: &mut HeadlessAppContext, key: &crate::store::EntryKey| {
        cx.update(|app| {
            let w = ws.read(app);
            let at = w.sidebar_model.rows.iter().position(|r| r.id == key.id());
            let at = at.expect("a row of the tree");
            w.tree_row_at(at).expect("the list is drawn").center()
        })
    };
    let (from, to) = (row(&mut cx, &moved), row(&mut cx, &folder));
    let send = |cx: &mut HeadlessAppContext, event: PlatformInput| {
        cx.update_window(any, |_, window, cx| {
            window.dispatch_event(event, cx);
        })
        .expect("an event");
        settle_frames(cx, any);
    };
    let moving = |position| {
        PlatformInput::MouseMove(MouseMoveEvent {
            position,
            pressed_button: Some(MouseButton::Left),
            modifiers: Modifiers::default(),
        })
    };
    send(
        &mut cx,
        PlatformInput::MouseDown(MouseDownEvent {
            button: MouseButton::Left,
            position: from,
            modifiers: Modifiers::default(),
            click_count: 1,
            first_mouse: false,
        }),
    );
    send(&mut cx, moving(from + point(px(0.), px(8.))));
    send(&mut cx, moving(to));
    shot(&mut cx, "dragging");
    send(
        &mut cx,
        PlatformInput::MouseUp(gpui::MouseUpEvent {
            button: MouseButton::Left,
            position: to,
            modifiers: Modifiers::default(),
            click_count: 1,
        }),
    );
    assert!(lib.join("Archive/Newsletter.md").exists(), "moved");
    shot(&mut cx, "dropped");
    handle
        .update(&mut cx, |w, window, cx| {
            w.toggle_drawer(window, cx);
            w.gx.note_connections = true;
            cx.notify();
        })
        .expect("Connections");
    settle_frames(&mut cx, any);
    shot(&mut cx, "connections");
    cx.update_window(any, |_, window, _| window.remove_window())
        .expect("the window closes");
    cx.run_until_parked();
}

/// Pictures of a link between two main folders at 1352x900, light and dark, in the folder
/// `DELU_TWO_FOLDER_SHOTS`: the Graph (the other folder's note as a dot, with its line), the Graph
/// with that dot picked, and Connections beside the linking note. The libraries are temporary ones
/// the test writes.
#[test]
#[ignore = "a picture tool, not a check: run it with cargo xtask shot two-folders"]
fn two_folders_offscreen() {
    let Ok(dir) = std::env::var("DELU_TWO_FOLDER_SHOTS") else {
        return;
    };
    let dir = std::path::PathBuf::from(dir);
    std::fs::create_dir_all(&dir).expect("shots dir");
    for dark in [false, true] {
        two_folders_pictures(&dir, dark);
    }
    crate::design::motion::set_test_level(None);
}

/// One window of [`two_folders_offscreen`].
fn two_folders_pictures(dir: &std::path::Path, dark: bool) {
    let look = if dark { "dark" } else { "light" };
    let root = delu_doc::app_dirs::reset_test_root("two-folders-offscreen");
    crate::settings::clear_prefs_for_test();
    crate::settings::set_has_folders(false);
    delu_doc::store::Store::set_active_dir(&root);
    crate::settings::load();
    // still pictures: the layout and the camera land at once
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    for (rel, body) in [
        (
            "Essays/Parking.md",
            "# Parking\n\nCities copy the same [quota](../Work/Street survey.md). See [[Newsletter]].\n",
        ),
        (
            "Essays/Newsletter.md",
            "# Newsletter\n\nFriday: [[Parking]].\n",
        ),
        (
            "Work/Street survey.md",
            "# Street survey\n\nHalf the spaces stood empty. Written up in [Parking](../Essays/Parking.md).\n",
        ),
    ] {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().expect("a folder")).expect("the library");
        std::fs::write(path, body).expect("a note");
    }
    let text = std::sync::Arc::new(gpui_platform_apple::AppleTextSystem::new());
    let assets: std::sync::Arc<dyn gpui::AssetSource> = std::sync::Arc::new(crate::assets::Assets);
    let mut cx = HeadlessAppContext::with_platform(text, assets, || {
        gpui_platform::current_headless_renderer()
    });
    cx.update(|cx| {
        crate::delu_fonts::load(cx);
        cx.set_global(SharedStore::with_top_folders(
            delu_doc::top_folders::TopFolders::transient(),
        ));
        for folder in ["Essays", "Work"] {
            cx.global::<SharedStore>()
                .add_folder(&root.join(folder))
                .expect("a main folder");
        }
    });
    cx.run_until_parked();
    let handle = cx
        .open_window(gpui::size(px(1352.), px(900.)), |window, cx| {
            cx.new(|cx| Workspace::new(window, cx))
        })
        .expect("a window");
    cx.run_until_parked();
    let mut prefs = crate::settings::prefs();
    prefs.appearance = look.into();
    crate::settings::set_prefs_for_test(prefs);
    cx.update(|cx| {
        crate::settings::sync_dark(cx);
        crate::themes::load(&crate::settings::prefs().theme_id(), false, Vec::new);
    });
    let ws = handle.root(&mut cx).expect("the workspace root");
    let any: AnyWindowHandle = handle.into();
    handle
        .update(&mut cx, |w, window, cx| {
            // the listing with its links read, as once loading ends
            w.store.end_loading(Vec::new());
            let listed = w.store.list();
            w.entries.set(listed);
            w.sort();
            let note = w.entries.iter().find(|e| e.meta.rel == "Parking.md");
            let id = note.expect("listed").id.clone();
            w.open(&id, window, cx);
            w.reader_open(window, cx);
            w.gx_open(crate::delu_graph::ui::Mode::Graph, cx);
        })
        .expect("the Graph opens");
    let shot = |cx: &mut HeadlessAppContext, name: &str| {
        settle_frames(cx, any);
        cx.capture_screenshot(any)
            .expect("a screenshot")
            .save(dir.join(format!("{name}-{look}.png")))
            .expect("the PNG");
    };
    let there = ".outside/Work/Street survey.md";
    let drawn = (0..200).any(|_| {
        settle_frames(&mut cx, any);
        cx.update(|app| {
            let scene = ws.read(app).gx.scene.as_ref();
            scene.is_some_and(|s| s.by_path.contains_key(there))
        })
    });
    assert!(drawn, "the Graph has the other folder's note");
    shot(&mut cx, "graph");
    handle
        .update(&mut cx, |w, _, cx| w.gx_select(Some(there.to_owned()), cx))
        .expect("the dot is picked");
    shot(&mut cx, "graph-dot");
    handle
        .update(&mut cx, |w, window, cx| {
            w.gx_open_note("Parking.md", window, cx);
            w.gx.note_connections = true;
            cx.notify();
        })
        .expect("Connections");
    // the note's arrival runs on the real clock
    std::thread::sleep(Duration::from_millis(600));
    shot(&mut cx, "connections");
    cx.update_window(any, |_, window, _| window.remove_window())
        .expect("the window closes");
    cx.run_until_parked();
}
