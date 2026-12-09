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
use gpui::{Entity, TestAppContext, VisualTestContext, point, px, size};

mod check_nav;

/// A phone, a tablet and a desktop window.
const SIZES: [(f32, f32); 3] = [(390., 844.), (820., 1100.), (1360., 900.)];

fn open(cx: &mut TestAppContext) -> (Entity<Workspace>, &mut VisualTestContext) {
    crate::test_state::fresh(cx);
    cx.update(|cx| {
        crate::input::bind_keys(cx);
        crate::editor::keymap::bind_keys(cx);
        super::bind_keys(cx);
        crate::regions::bind_keys(cx);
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
    // A frame can ask for the next one (a viewport change's layout, a slide, a glide, the
    // margin's measure, a deferred relayout), and a task a frame queued can land while the next
    // frame draws. The browser's loop delivers all of them; a test's does not unless asked, so
    // deliver everything the page asked for before this helper returns. A test that measures, or
    // presses the pointer, after a single frame then reads geometry that a later frame moves,
    // which is how five text-drag render tests failed only under load: how fast the machine took
    // the frames decided which of them had landed (a deferred relayout or a reveal's scroll).
    for _ in 0..16 {
        let ran = cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
        if ran == 0 {
            break;
        }
        cx.update(|window, cx| window.draw(cx).clear(cx));
    }
}

/// One frame as the app's loop draws it: only the views that were told they changed. No resize,
/// so a cached child that was never notified keeps last frame's paint (the phone's handles).
fn plain_frame(cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
    cx.run_until_parked();
}

/// Draw until the workspace shows `view`, bounded. A surface's close is a Back deferred to after
/// the event (navigation spec 9.2 and 9.3), so one frame is not a guarantee on a loaded machine
/// (QA 56 follow-up: the Graph close was still one step behind under CI load).
fn draw_until_view(
    cx: &mut VisualTestContext,
    ws: &Entity<Workspace>,
    at: (f32, f32),
    view: View,
    what: &str,
) {
    for _ in 0..32 {
        if ws.read_with(cx, |w, _| w.view == view) {
            return;
        }
        draw(cx, ws, at);
    }
    let got = ws.read_with(cx, |w, _| w.view);
    assert_eq!(got, view, "{what}");
}

/// QA 49: a fixed number of draws is not a wait. The Graph builds and lays out on the background
/// executor, so a loaded machine can still be mid-build when a test reads the canvas. Draw until
/// the model is ready and its layout has landed (bounded; a 1 ms real sleep lets the layout thread
/// run between draws).
fn draw_graph_until_ready(cx: &mut VisualTestContext, ws: &Entity<Workspace>, size: (f32, f32)) {
    use crate::delu_graph::model::Phase;
    for _ in 0..1000 {
        draw(cx, ws, size);
        let settled = ws.read_with(cx, |w, cx| {
            let g = w.graph.read(cx);
            let st = g.status();
            // ready, and no layout running or about to (the build schedules one after install):
            // a scene from a half-laid graph draws a few labels and no more
            st.phase == Phase::Ready && !st.layout_hot && !g.positions().is_empty()
        });
        if settled {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    panic!("the Graph did not build and lay out");
}

/// Debug-build overflow check: the child's painted box must lie inside its parent's, with half a
/// pixel of slack for the layout's rounding. Tagged selectors only; a text run GPUI paints has no
/// box of its own, so the pair is the nearest box that clips it.
fn assert_inside(cx: &mut VisualTestContext, parent: &'static str, child: &'static str) {
    let p = cx
        .debug_bounds(parent)
        .unwrap_or_else(|| panic!("{parent} is drawn"));
    let c = cx
        .debug_bounds(child)
        .unwrap_or_else(|| panic!("{child} is drawn inside {parent}"));
    assert!(
        c.origin.x >= p.origin.x - px(0.5)
            && c.origin.y >= p.origin.y - px(0.5)
            && c.right() <= p.right() + px(0.5)
            && c.bottom() <= p.bottom() + px(0.5),
        "{child} paints outside {parent}: {c:?} in {p:?}"
    );
}

/// Bounds within a pixel: a paint offset can land between device pixels, and a layout's own
/// rounding moves an origin by a fraction; a real shift (a column's width) is tens of pixels.
fn assert_near(a: gpui::Bounds<gpui::Pixels>, b: gpui::Bounds<gpui::Pixels>, what: &str) {
    assert!(
        (a.origin.x - b.origin.x).abs() <= px(1.)
            && (a.origin.y - b.origin.y).abs() <= px(1.)
            && (a.size.width - b.size.width).abs() <= px(1.)
            && (a.size.height - b.size.height).abs() <= px(1.),
        "{what}: {a:?} vs {b:?}"
    );
}

#[gpui::test]
fn main_views_draw(cx: &mut TestAppContext) {
    let (ws, cx) = open(cx);
    for s in SIZES {
        draw(cx, &ws, s);
        for v in [
            View::Default,
            View::Folder,
            View::Trash,
            View::List(crate::delu_shell::Quick::Today),
            View::List(crate::delu_shell::Quick::Inbox),
            View::List(crate::delu_shell::Quick::Pinned),
        ] {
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
        w.close_surface(window, cx);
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
        #[cfg(feature = "perf-hud")]
        Page::Developer,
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

/// A note of twelve paragraphs, enough for the page to scroll.
fn long_note() -> String {
    let mut s = String::from("# Parking\n\n");
    for i in 0..12 {
        s.push_str(&format!(
            "Paragraph {i}: cities keep copying the same parking quota from each other and nobody checks the numbers.\n\n"
        ));
    }
    s
}

/// A note's selection as (anchor unit, anchor offset, head unit, head offset): block ids are new
/// on every load, so a reloaded note is compared by unit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct NoteSel {
    anchor: (usize, usize),
    head: (usize, usize),
}

/// The open note's selection and its top row.
fn note_place(w: &Workspace, cx: &gpui::App) -> (NoteSel, Option<(usize, f32)>) {
    let ed = w.editor.clone().expect("the note is open");
    let e = ed.read(cx);
    let at = |p: delu_doc::editor::core::Pos| {
        e.core
            .units()
            .iter()
            .position(|u| u.id == p.block)
            .map(|i| (i, p.offset))
            .unwrap_or((usize::MAX, p.offset))
    };
    (
        NoteSel {
            anchor: at(e.core.sel.anchor),
            head: at(e.core.sel.head),
        },
        e.scroll_top(),
    )
}

/// A selection across words of one paragraph, and the page scrolled to `item` (the title is 0).
fn set_note_place(ws: &Entity<Workspace>, cx: &mut VisualTestContext, words: &str, item: usize) {
    select_words(ws, cx, words);
    ws.update(cx, |w, cx| {
        let ed = w.editor.clone().expect("the note is open");
        ed.update(cx, |e, cx| {
            e.page.scroll_to(gpui::ListOffset {
                item_ix: item,
                offset_in_item: px(0.),
            });
            cx.notify();
        });
    });
    ws.update(cx, |_, cx| cx.notify());
}

/// Opens Settings by one of the five ways the owner listed, from the open note: the sidebar's
/// button, ⌘,, the palette's "Open settings", the "Add key" toast's action, and the library
/// switcher's Settings.
fn open_settings_by(entry: usize, ws: &Entity<Workspace>, cx: &mut VisualTestContext) {
    use crate::delu_palette::{COMMANDS, Row};
    match entry {
        0 => {
            let b = cx
                .debug_bounds("sidebar-settings")
                .expect("the sidebar's Settings button");
            cx.simulate_click(b.center(), gpui::Modifiers::none());
        }
        1 => cx.simulate_keystrokes("cmd-,"),
        2 => cx.update(|window, cx| {
            ws.update(cx, |w, cx| {
                w.open_search(window, cx);
                w.search.update(cx, |f, cx| f.set_text("Open settings", cx));
                let ix = w
                    .palette_rows(cx)
                    .iter()
                    .position(
                        |r| matches!(r, Row::Command(c) if COMMANDS[*c].title == "Open settings"),
                    )
                    .expect("the command is listed");
                w.run_palette_row(ix, window, cx);
            })
        }),
        3 => {
            cx.update(|window, cx| ws.update(cx, |w, cx| w.open_reader_settings(true, window, cx)))
        }
        _ => {
            let b = ws
                .read_with(cx, |w, _| w.library_trigger_bounds())
                .expect("the library switcher");
            cx.simulate_click(b.center(), gpui::Modifiers::none());
            cx.run_until_parked();
            let row = cx
                .debug_bounds("library-settings-row")
                .expect("the switcher's Settings row");
            cx.simulate_click(row.center(), gpui::Modifiers::none());
        }
    }
    cx.run_until_parked();
}

/// The open note's editor has the focus handle (the caret is drawn, and on Android the IME is
/// reconciled from this).
fn editor_focused(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> bool {
    cx.update(|window, cx| {
        ws.read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .is_some_and(|ed| ed.read(cx).focus.is_focused(window))
        })
    })
}

/// QA 47 item 2: the palette's "Open settings" from the Graph. The entries above call the
/// palette's row directly from a note; the real route is the field's Enter on the Graph page,
/// where the old dispatched action reached no handler and the page stayed on the Graph.
#[gpui::test]
fn open_settings_from_the_graph_by_the_palettes_enter(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, &long_note());
    draw(cx, &ws, (1440., 900.));
    ws.update(cx, |w, cx| {
        w.gx_open(crate::delu_graph::ui::Mode::Graph, cx)
    });
    draw(cx, &ws, (1440., 900.));
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| {
            w.open_search(window, cx);
            w.search.update(cx, |f, cx| f.set_text("Open settings", cx));
        });
    });
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    // the field's own Enter: the keymap's Submit, then the palette's run
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        ws.read_with(cx, |w, _| w.view),
        View::Settings,
        "the Graph's palette Enter opens Settings"
    );
}

/// Every way into Settings has the same close, and it returns to the same note with the caret,
/// the selection and the scroll where they were.
#[gpui::test]
fn settings_close_returns_to_the_same_note_from_every_entry(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, &long_note());
    draw(cx, &ws, (1440., 900.));
    ws.update(cx, |w, cx| {
        w.sidebar_open = true;
        w.sidebar_auto_hidden = false;
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    set_note_place(&ws, cx, "nobody checks the numbers", 4);
    draw(cx, &ws, (1440., 900.));
    let id = ws.read_with(cx, |w, _| w.current.clone().expect("a note is open"));
    let want = ws.read_with(cx, note_place);
    assert!(want.0.anchor != want.0.head, "the test sets a selection");
    for entry in 0..5 {
        open_settings_by(entry, &ws, cx);
        draw(cx, &ws, (1440., 900.));
        assert_eq!(
            ws.read_with(cx, |w, _| w.view),
            View::Settings,
            "entry {entry} opens Settings"
        );
        let b = cx
            .debug_bounds("settings-close")
            .unwrap_or_else(|| panic!("entry {entry}: the close is drawn"));
        assert!(f32::from(b.size.width) >= 28., "entry {entry}");
        cx.simulate_click(b.center(), gpui::Modifiers::none());
        draw(cx, &ws, (1440., 900.));
        draw(cx, &ws, (1440., 900.));
        assert_eq!(ws.read_with(cx, |w, _| w.view), View::Doc, "entry {entry}");
        assert_eq!(
            ws.read_with(cx, |w, _| w.current.clone()),
            Some(id.clone()),
            "entry {entry}"
        );
        let got = ws.read_with(cx, note_place);
        assert_eq!(got.0, want.0, "the selection, entry {entry}");
        assert_eq!(got.1, want.1, "the scroll, entry {entry}");
        assert!(
            editor_focused(&ws, cx),
            "entry {entry}: the caret has the focus again"
        );
    }
}

/// The sidebar toggle is in one place on every screen and width, open or closed, and it works
/// from both states. Screens: the note, the Graph, Table, a folder page, Trash, Settings, Home
/// and a Today page. (The palette is a modal layer over the screen, not a screen: its own close
/// is its top-left control, and the page's toggle is under it and unchanged when it closes.)
#[gpui::test]
fn the_sidebar_toggle_is_in_one_place_on_every_screen(cx: &mut TestAppContext) {
    let (ws, cx, _dir) = open_in_subfolder(cx);
    let (note, folder) = ws.read_with(cx, |w, _| {
        let note = w.current.clone().expect("the note is open");
        let folder = w
            .ancestors(&note)
            .into_iter()
            .find(|e| crate::shared_store::top_of_row(&e.id).is_none())
            .map(|e| e.id.clone())
            .expect("the folder above the note");
        (note, folder)
    });
    let screens = [
        "note", "graph", "table", "folder", "trash", "settings", "home", "today",
    ];
    // The toggle's box is read at rest, and a shell move runs on the real animation clock
    // (`design::motion::since`); a state change is drawn synchronously before the next read, so
    // waiting on wall time to settle it is a race with the clock, not a wait. Pin every move that
    // starts from here at its end (500 ms is past `SHEET`, the longest shell move): the drawer is
    // fully out on the frame that starts it, and the closed page bar's toggle is the same pixel.
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(500)));
    for (w, h) in [(1440., 900.), (1000., 900.), (390., 844.)] {
        // the layout is read from the window's size on the next draw
        draw(cx, &ws, (w, h));
        let layout = ws.read_with(cx, |_, cx| crate::delu_mobile::env(cx).layout);
        let docked = layout.docked();
        let mut at = None;
        for open in [false, true] {
            for screen in screens {
                if screen == "home" && layout.phone() {
                    // the phone's Home is the library screen itself: there is no drawer to toggle
                    continue;
                }
                ws.update_in(cx, |w, window, cx| {
                    if docked {
                        w.sidebar_open = open;
                        w.sidebar_auto_hidden = false;
                        w.mobile.drawer = false;
                    } else {
                        w.sidebar_open = false;
                        w.sidebar_auto_hidden = false;
                        w.mobile.drawer = open;
                    }
                    match screen {
                        "note" => w.open(&note, window, cx),
                        "graph" => w.gx_open(Mode::Graph, cx),
                        "table" => w.gx_open(Mode::Table, cx),
                        "folder" => w.open(&folder, window, cx),
                        "trash" => w.show_view(View::Trash, cx),
                        "settings" => {
                            w.open_settings(Page::General, cx);
                            if layout.phone() {
                                // the phone's Settings screen with a library sidebar is its list
                                crate::delu_settings::set_phone_list(true, cx);
                            }
                        }
                        "home" => w.show_view(View::Default, cx),
                        _ => w.show_view(View::List(crate::delu_shell::Quick::Today), cx),
                    }
                    cx.notify();
                });
                // the screen change's own frame has run; two more leave a cached region one
                // frame to catch up where a screen swaps one in
                draw(cx, &ws, (w, h));
                draw(cx, &ws, (w, h));
                let side = format!("{screen} at {w}, sidebar {open}");
                let b = cx
                    .debug_bounds("sidebar-toggle")
                    .unwrap_or_else(|| panic!("the toggle on {side}"));
                assert!(
                    b.origin.x >= px(0.) && b.right() <= px(w),
                    "the toggle inside the window on {side}: {b:?}"
                );
                match at {
                    None => at = Some(b.origin),
                    Some(origin) => {
                        let dx = (b.origin.x - origin.x).abs();
                        let dy = (b.origin.y - origin.y).abs();
                        // the x slot is one place, with a pixel of spring/border rounding on the
                        // phone's drawer; y may differ by the bar's rounding, and a phone's cached
                        // Graph bar can report one 6 px row lower
                        assert!(
                            dx < px(2.) && dy < px(8.),
                            "the toggle must not move between screens or states: {side}: {b:?} vs {origin:?}"
                        );
                    }
                }
                // closed, it opens; open, it closes; the same box works both ways
                let before = ws.read_with(cx, |w, _| {
                    if docked {
                        w.sidebar_open
                    } else {
                        w.mobile.drawer
                    }
                });
                cx.simulate_click(b.center(), gpui::Modifiers::none());
                draw(cx, &ws, (w, h));
                draw(cx, &ws, (w, h));
                let after = ws.read_with(cx, |w, _| {
                    if docked {
                        w.sidebar_open
                    } else {
                        w.mobile.drawer
                    }
                });
                // the same box works in both directions: closed opens, open closes. The arriving
                // sidebar is one frame from its final box, so the next click's hit is not asserted;
                // the closed iteration above is the reopen.
                assert_ne!(before, after, "the toggle did nothing on {side}");
            }
        }
    }
    crate::design::motion::freeze(None);
}

/// The note's crumb and title stay inside the top bar at the QA widths; the title is an
/// ellipsis, never a run past the bar (owner's overflow sweep).
#[gpui::test]
fn the_note_title_fits_its_bar(cx: &mut TestAppContext) {
    let (ws, cx, _dir) = open_in_subfolder(cx);
    for (w, h) in [(1440., 900.), (1100., 900.), (1000., 900.), (820., 1100.)] {
        draw(cx, &ws, (w, h));
        assert_inside(cx, "top-bar", "top-bar-title");
        if cx.debug_bounds("top-bar-crumb").is_some() {
            assert_inside(cx, "top-bar", "top-bar-crumb");
        }
    }
}

/// QA 57: at 390 the Graph's status line and the phone's footers ran off their bars (the line was
/// cut at the window edge, the library's footer under "New note"). A phone's strips and footers
/// keep their one line inside the box, the text ending in an ellipsis (`text_ellipsis`, as the
/// verified top-bar title does), never under the controls at their right.
#[gpui::test]
fn phone_strips_and_footers_truncate_inside_their_bars(cx: &mut TestAppContext) {
    let files = [
        (
            "A street is a room without a ceiling and a long title for the strip".to_owned(),
            "# A street\n\nOne two three.\n".to_owned(),
        ),
        ("Two".to_owned(), "# Two\n\nTwo.\n".to_owned()),
        ("Three".to_owned(), "# Three\n\nThree.\n".to_owned()),
    ];
    let (ws, cx) = open_files(cx, &files);
    let note = ws.read_with(cx, |w, _| w.current.clone().expect("a note is open"));
    draw(cx, &ws, (390., 844.));
    // the phone's Home is the library screen and its footer
    ws.update(cx, |w, cx| w.show_view(View::Default, cx));
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    let bar = cx.debug_bounds("lib-footer").expect("the library footer");
    assert_inside(cx, "lib-footer", "lib-foot-text");
    let text = cx
        .debug_bounds("lib-foot-text")
        .expect("the footer's words");
    let folder = cx.debug_bounds("lib-folder").expect("the folder button");
    let new = cx.debug_bounds("lib-new").expect("New note");
    assert!(
        text.right() <= folder.left() + px(0.5),
        "the footer's words run under the folder button: {text:?} vs {folder:?}"
    );
    assert!(
        text.right() <= new.left() + px(4.),
        "the footer's words run under New note: {text:?} vs {new:?}"
    );
    assert!(
        text.size.width > px(40.) && text.right() <= bar.right(),
        "a real run inside the bar: {text:?} in {bar:?}"
    );
    // the drawer's footer, over the note
    ws.update_in(cx, |w, window, cx| {
        w.open(&note, window, cx);
        w.mobile.drawer = true;
    });
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    assert_inside(cx, "sb-footer", "sb-foot-text");
    let text = cx.debug_bounds("sb-foot-text").expect("the drawer's words");
    let settings = cx
        .debug_bounds("sb-settings")
        .expect("the drawer's settings");
    assert!(
        text.right() <= settings.left() + px(0.5),
        "the drawer's words run under its controls: {text:?} vs {settings:?}"
    );
    // the Graph's strip, with the open note's long title in its focus line
    ws.update(cx, |w, cx| w.gx_open(Mode::Graph, cx));
    draw_graph_until_ready(cx, &ws, (390., 844.));
    assert_inside(cx, "gx-strip", "gx-strip-text");
    let strip = cx.debug_bounds("gx-strip").expect("the strip");
    let text = cx.debug_bounds("gx-strip-text").expect("the strip's words");
    assert!(
        text.right() <= strip.right(),
        "the strip's words run past it: {text:?} in {strip:?}"
    );
    assert!(
        text.size.width < strip.size.width,
        "the line is bounded by the strip, never the whole unbroken run: {text:?} in {strip:?}"
    );
}

/// QA 58 item 2: on Android the Graph's footer ran under the gesture bar. A phone's or tablet's
/// bottom bar adds the system's bottom inset below its line, as the note's status bar does
/// (design-notes 11.10): with a 24 px home indicator the strip is 52 px tall and its words end
/// above the 820 mark, and with no inset it is the same 28 px bar the desktop draws.
#[gpui::test]
fn the_graph_footer_clears_the_phone_gesture_bar(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    crate::delu_mobile::set_safe(crate::delu_mobile::Insets {
        top: 24.,
        right: 0.,
        bottom: 24.,
        left: 0.,
    });
    draw(cx, &ws, (390., 844.));
    ws.update(cx, |w, cx| w.gx_open(Mode::Graph, cx));
    draw_graph_until_ready(cx, &ws, (390., 844.));
    let strip = cx.debug_bounds("gx-strip").expect("the strip is drawn");
    let text = cx
        .debug_bounds("gx-strip-text")
        .expect("the strip's words are drawn");
    assert!(
        f32::from(strip.size.height) >= 52. - 0.5,
        "the strip takes the inset below its 28 px line: {strip:?}"
    );
    assert!(
        (f32::from(strip.bottom()) - 844.).abs() <= 0.5,
        "the strip's bar runs to the window's bottom edge: {strip:?}"
    );
    assert!(
        f32::from(text.bottom()) <= 844. - 24. + 0.5,
        "the footer's words sit above the gesture bar: {text:?}"
    );
    // No inset (a desktop, or a device without a gesture bar): the design's 28 px strip.
    crate::delu_mobile::clear_safe();
    draw(cx, &ws, (390., 844.));
    let strip = cx.debug_bounds("gx-strip").expect("the strip is drawn");
    assert!(
        (f32::from(strip.size.height) - 28.).abs() <= 0.5,
        "without an inset the strip is 28 px: {strip:?}"
    );
}

/// QA 57 item 4: a tap reaches the bar controls where they paint, after the sidebar's move has
/// settled, at 1440, 1100 and 390, with the sidebar open and closed. The page-bar glide moves the
/// leading cluster by a paint offset; a hit box left at the layout position would make Check me,
/// the menu and the toggle dead (the two clicks QA lost at 1440).
#[gpui::test]
fn bar_controls_answer_where_they_paint_after_a_move(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    let controls = [
        "sidebar-toggle",
        "reader-check",
        "reader-mode",
        "doc-more",
        "bb-search",
        "bb-notes",
        "bb-check",
    ];
    for (w, h) in [(1440., 900.), (1100., 900.), (390., 844.)] {
        for open in [false, true] {
            // 390 is a phone: its "open sidebar" is the drawer over the note, tested below
            if w <= 390. && open {
                continue;
            }
            // the state a user's toggle settles into: one draw to move the room, one to rest
            ws.update_in(cx, |w, _window, cx| {
                let docked = crate::delu_mobile::env(cx).layout.docked();
                w.sidebar_open = open && docked;
                w.sidebar_auto_hidden = false;
                w.sidebar_user = false;
                w.mobile.drawer = open && !docked;
                cx.notify();
            });
            draw(cx, &ws, (w, h));
            draw(cx, &ws, (w, h));
            let side = format!("{w}x{h}, sidebar {open}");
            let mut seen = 0;
            for sel in controls {
                let Some(b) = cx.debug_bounds(sel) else {
                    continue; // this width's bar hides it (the phone has no cadence control)
                };
                seen += 1;
                assert!(
                    b.origin.x >= px(0.) && b.right() <= px(w) + px(0.5),
                    "{sel} paints outside the window on {side}: {b:?}"
                );
                let hits = cx.update(|window, _| window.debug_hit(b.center()));
                assert!(
                    hits.iter().any(|hit| hit == sel),
                    "{sel} does not answer at its painted centre on {side}: {b:?} hits {hits:?}"
                );
            }
            assert!(seen >= 2, "the bar's controls are drawn on {side}");
        }
    }
    // the phone's drawer: its own controls answer where they paint
    draw(cx, &ws, (390., 844.));
    crate::design::motion::freeze(Some(std::time::Duration::ZERO));
    ws.update(cx, |w, cx| {
        w.mobile.drawer = true;
        cx.notify();
    });
    draw(cx, &ws, (390., 844.));
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(500)));
    draw(cx, &ws, (390., 844.));
    let settings = cx
        .debug_bounds("sb-settings")
        .expect("the drawer's settings");
    let hits = cx.update(|window, _| window.debug_hit(settings.center()));
    assert!(
        hits.iter().any(|h| h == "sb-settings"),
        "the drawer's control answers where it paints: {settings:?} {hits:?}"
    );
    ws.update(cx, |w, cx| {
        w.mobile.drawer = false;
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    // a real move, then the click QA lost: close the sidebar, settle it, press Check me
    crate::design::motion::freeze(Some(std::time::Duration::ZERO));
    ws.update_in(cx, |w, window, cx| {
        w.sidebar_open = false;
        w.sidebar_auto_hidden = false;
        w.sidebar_user = false;
        w.toggle_sidebar_key(window, cx);
    });
    draw(cx, &ws, (1440., 900.));
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(400)));
    draw(cx, &ws, (1440., 900.));
    assert_eq!(crate::delu_mobile::metrics::slide(), 0., "the move landed");
    let check = cx
        .debug_bounds("reader-check")
        .expect("Check me on the settled bar");
    let hits = cx.update(|window, _| window.debug_hit(check.center()));
    assert!(
        hits.iter().any(|h| h == "reader-check"),
        "the settled bar hits Check me: {check:?} {hits:?}"
    );
    cx.simulate_click(check.center(), gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    ws.read_with(cx, |w, _| {
        assert!(
            w.shell.check_at.get().is_some(),
            "the click ran Check me, as ⌘↵ does"
        )
    });
    crate::design::motion::freeze(None);
    // the Appearance switch QA could not hit: its box is a hit target, and a click flips the pref
    ws.update(cx, |w, cx| w.open_settings(Page::Appearance, cx));
    draw(cx, &ws, (1440., 900.));
    if let Some(fog) = cx.debug_bounds("pref-fog") {
        let hits = cx.update(|window, _| window.debug_hit(fog.center()));
        assert!(
            hits.iter().any(|h| h == "pref-fog"),
            "the switch answers where it paints: {fog:?} {hits:?}"
        );
        let before = crate::settings::paragraph_focus();
        cx.simulate_click(fog.center(), gpui::Modifiers::none());
        draw(cx, &ws, (1440., 900.));
        assert_ne!(
            crate::settings::paragraph_focus(),
            before,
            "a click on the switch flips paragraph fog"
        );
        ws.update(cx, |w, cx| w.set_paragraph_focus(before, false, cx));
    }
}

/// Settings' own column is a bar of controls too: every row answers where it paints, at 1440 (QA 57
/// lost taps on this screen).
#[gpui::test]
fn settings_nav_rows_answer_where_they_paint(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    ws.update(cx, |w, cx| w.open_settings(Page::General, cx));
    draw(cx, &ws, (1440., 900.));
    for (sel, page) in [
        ("settings-nav-Appearance", Page::Appearance),
        ("settings-nav-Graph", Page::Graph),
        ("settings-nav-About", Page::About),
    ] {
        let b = cx
            .debug_bounds(sel)
            .unwrap_or_else(|| panic!("the {sel} row"));
        let hits = cx.update(|window, _| window.debug_hit(b.center()));
        assert!(
            hits.iter().any(|hit| hit == sel),
            "{sel} does not answer at its painted centre: {b:?} hits {hits:?}"
        );
        cx.simulate_click(b.center(), gpui::Modifiers::none());
        draw(cx, &ws, (1440., 900.));
        assert_eq!(
            ws.read_with(cx, |w, _| w.settings_page),
            page,
            "the click opened {page:?} from {sel}"
        );
    }
}

/// QA 57 item 5: the zoom buttons move the camera and the readout follows, once the button's move
/// lands (the badge is drawn from the camera the canvas reports, not from the layout).
#[gpui::test]
fn the_graph_zoom_buttons_move_the_camera_and_the_readout(cx: &mut TestAppContext) {
    let files: Vec<(String, String)> = (0..8)
        .map(|i| {
            (
                format!("Note {i}"),
                format!(
                    "# Note {i}\n\nParking quotas. See [[Note {}]] and [[Note {}]].\n",
                    (i + 1) % 8,
                    (i + 3) % 8
                ),
            )
        })
        .collect();
    let (ws, cx) = open_files(cx, &files);
    ws.update(cx, |w, cx| w.gx_open(Mode::Graph, cx));
    draw_graph_until_ready(cx, &ws, (1440., 900.));
    draw(cx, &ws, (1440., 900.));
    draw(cx, &ws, (1440., 900.));
    // a picked note: a press on a zoom button is the button's, not the canvas's (it used to clear
    // the pick and refit, which hid the zoom it had just made)
    let path = ws.read_with(cx, |w, _| {
        w.gx.scene
            .as_ref()
            .and_then(|s| s.nodes.first().map(|n| n.key.as_str().to_owned()))
            .expect("a node")
    });
    ws.update(cx, |w, cx| {
        w.gx.selected = Some(path.clone());
        w.gx.picked = true;
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    draw(cx, &ws, (1440., 900.));
    // Off: the camera lands at once, as a reduced-motion system would
    crate::delu_graph::ui::canvas::force_camera_off(true);
    let zoom = ws.read_with(cx, |w, _| w.gx.cam.get().expect("fitted").zoom);
    let plus = cx.debug_bounds("z-in").expect("the zoom-in button");
    cx.simulate_click(plus.center(), gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    ws.read_with(cx, |w, _| {
        assert_eq!(
            w.gx.selected.as_deref(),
            Some(path.as_str()),
            "the zoom button's press never reaches the canvas"
        )
    });
    let zoomed = ws.read_with(cx, |w, _| w.gx.cam.get().expect("zoomed").zoom);
    assert!(
        (zoomed / zoom - 1.3).abs() < 0.01,
        "one press of + zooms by 1.3: {zoom} -> {zoomed}"
    );
    let badge = cx
        .debug_bounds("gx-zoom-pct")
        .expect("the zoom readout is drawn");
    assert!(
        badge.size.width > px(10.) && badge.right() < px(1440.),
        "the readout stands in the canvas: {badge:?}"
    );
    let minus = cx.debug_bounds("z-out").expect("the zoom-out button");
    cx.simulate_click(minus.center(), gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    let back = ws.read_with(cx, |w, _| w.gx.cam.get().expect("zoomed out").zoom);
    assert!(
        (back / zoomed - 1. / 1.3).abs() < 0.01,
        "one press of − undoes it: {zoomed} -> {back}"
    );
    crate::delu_graph::ui::canvas::force_camera_off(false);
}

/// Where a finger lands on the phone's Graph: the centre of its painted canvas (a pan), or the
/// first painted note in its last frame (a tap; the frame's points are canvas-local). Also the
/// canvas's window origin and width, so a test can check the point is inside it.
fn phone_graph_point(
    cx: &mut VisualTestContext,
    ws: &Entity<Workspace>,
    node: bool,
) -> (gpui::Point<gpui::Pixels>, gpui::Point<gpui::Pixels>, f32) {
    ws.read_with(cx, |w, _| {
        let origin = w.gx.origin.get();
        let size = w.gx.size.get();
        assert!(
            size[0] > 100. && size[1] > 100.,
            "the canvas was painted: {size:?}"
        );
        let at = if node {
            let f = w.gx.frame.borrow();
            let n = f
                .as_ref()
                .and_then(|f| f.nodes.iter().find(|n| !n.style.is_fold()))
                .expect("a painted note");
            gpui::point(px(origin[0] + n.p[0]), px(origin[1] + n.p[1]))
        } else {
            gpui::point(px(origin[0] + size[0] / 2.), px(origin[1] + size[1] / 2.))
        };
        (at, gpui::point(px(origin[0]), px(origin[1])), size[0])
    })
}

/// The owner's phone bug (APK 0.1.0+cf9daf7): one finger dragged across the Graph did nothing. Android sends the
/// drag as raw touches, GPUI's recognizer turns them into scroll steps (`ScrollSource::Touch`), and the canvas used
/// every scroll step as a zoom, so a horizontal drag was a zoom by 1. This is the phone route end to end: 390 wide,
/// touch chrome, a diagonal finger pans the camera on both axes at once (idea-visualisation §7.2; the canvas opts
/// out of the recognizer's axis lock) and the zoom stays put.
#[gpui::test]
fn a_one_finger_drag_pans_the_phone_graph(cx: &mut TestAppContext) {
    let files: Vec<(String, String)> = (0..8)
        .map(|i| {
            (
                format!("Note {i}"),
                format!(
                    "# Note {i}\n\nParking quotas. See [[Note {}]] and [[Note {}]].\n",
                    (i + 1) % 8,
                    (i + 3) % 8
                ),
            )
        })
        .collect();
    let (ws, cx) = open_files(cx, &files);
    ws.update(cx, |w, cx| w.gx_open(Mode::Graph, cx));
    draw_graph_until_ready(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    let (at, origin, width) = phone_graph_point(cx, &ws, false);
    assert!(
        at.x > origin.x && at.x < origin.x + px(width),
        "the drag starts inside the canvas: {at:?}"
    );
    crate::delu_graph::ui::canvas::force_camera_off(true);
    let before = ws.read_with(cx, |w, _| w.gx.cam.get().expect("fitted"));
    let touch = |phase, x: f32, y: f32| gpui::TouchEvent {
        id: gpui::TouchId(1),
        phase,
        position: gpui::point(px(x), px(y)),
        predicted_position: None,
        force: None,
    };
    let (x, y) = (f32::from(at.x), f32::from(at.y));
    cx.simulate_event(touch(gpui::TouchPhase::Started, x, y));
    cx.simulate_event(touch(gpui::TouchPhase::Moved, x + 60., y + 40.));
    cx.simulate_event(touch(gpui::TouchPhase::Moved, x + 120., y + 80.));
    draw(cx, &ws, (390., 844.));
    let after = ws.read_with(cx, |w, _| w.gx.cam.get().expect("panned"));
    assert!(
        (after.x - (before.x - 120. / before.zoom)).abs() < 0.01
            && (after.y - (before.y - 80. / before.zoom)).abs() < 0.01,
        "120 x 80 px of finger pan the camera: {before:?} -> {after:?}"
    );
    assert_eq!(after.zoom, before.zoom, "a one-finger drag is not a zoom");
    cx.simulate_event(touch(gpui::TouchPhase::Ended, x + 120., y + 80.));
    draw(cx, &ws, (390., 844.));
    crate::delu_graph::ui::canvas::force_camera_off(false);
}

/// A tap on a note in the phone's Graph still selects it and raises the peek sheet: the touch recognizer
/// synthesizes the press and the release, and the canvas's click route is the same as a mouse's
/// (idea-visualisation §7.2, "Tap | node | Select, raise the peek sheet").
#[gpui::test]
fn a_touch_tap_on_a_phone_graph_note_selects_it(cx: &mut TestAppContext) {
    let files: Vec<(String, String)> = (0..8)
        .map(|i| {
            (
                format!("Note {i}"),
                format!(
                    "# Note {i}\n\nParking quotas. See [[Note {}]] and [[Note {}]].\n",
                    (i + 1) % 8,
                    (i + 3) % 8
                ),
            )
        })
        .collect();
    let (ws, cx) = open_files(cx, &files);
    ws.update(cx, |w, cx| w.gx_open(Mode::Graph, cx));
    draw_graph_until_ready(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    let (at, _, _) = phone_graph_point(cx, &ws, true);
    let key = ws.read_with(cx, |w, _| {
        let f = w.gx.frame.borrow();
        let ix = f
            .as_ref()
            .and_then(|f| f.nodes.iter().find(|n| !n.style.is_fold()))
            .map(|n| n.ix)
            .expect("a painted note");
        w.gx.scene
            .as_ref()
            .map(|s| s.nodes[ix as usize].key.as_str().to_owned())
            .expect("the scene")
    });
    for phase in [gpui::TouchPhase::Started, gpui::TouchPhase::Ended] {
        cx.simulate_event(gpui::TouchEvent {
            id: gpui::TouchId(2),
            phase,
            position: at,
            predicted_position: None,
            force: None,
        });
    }
    draw(cx, &ws, (390., 844.));
    ws.read_with(cx, |w, _| {
        assert_eq!(
            w.gx.selected.as_deref(),
            Some(key.as_str()),
            "the tap selected the note"
        );
        assert!(w.gx.picked, "the tap raised the note's sheet");
    });
}

/// QA 57: the Graph's first-open card wraps its title inside the card, and the filter chips stay in
/// their row at every width the QA frames use (owner's screenshot, native, 6 Dec 2026).
#[gpui::test]
fn graph_text_stays_inside_its_boxes(cx: &mut TestAppContext) {
    let names: Vec<String> = (0..12).map(|i| format!("Note {i}")).collect();
    let refs: Vec<&str> = names.iter().map(String::as_str).collect();
    let (ws, cx) = open_library(cx, &refs);
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.graph.onboarded = false, cx);
        w.gx_open(Mode::Graph, cx);
    });
    for (w, h) in [
        (1440., 900.),
        (1100., 900.),
        (1000., 900.),
        (820., 1100.),
        (390., 844.),
    ] {
        draw_graph_until_ready(cx, &ws, (w, h));
        let card = cx.debug_bounds("gx-onboarding");
        let title = cx.debug_bounds("gx-onboarding-title");
        if card.is_some() && title.is_some() {
            assert_inside(cx, "gx-onboarding", "gx-onboarding-title");
        }
        let phone = ws.read_with(cx, |_, cx| crate::delu_mobile::env(cx).layout.phone());
        if phone {
            // the phone puts the same chips in its filter sheet
            assert!(cx.debug_bounds("gx-chips-row").is_none());
        } else {
            let row = cx
                .debug_bounds("gx-chips-row")
                .unwrap_or_else(|| panic!("the chips row at {w}"));
            assert!(
                row.origin.x >= px(0.) && row.right() <= px(w) + px(0.5),
                "the chips row runs past the window at {w}: {row:?}"
            );
        }
    }
}

/// The Perf HUD starts bottom-left, drags anywhere, stays inside on a resize and can be reset.
#[cfg(feature = "perf-hud")]
#[gpui::test]
fn the_perf_hud_drags_and_stays_inside(cx: &mut TestAppContext) {
    let _hud = crate::perf_hud::test_lock();
    use gpui::{MouseButton, point};
    let (ws, cx) = open_with_note(cx);
    ws.update(cx, |_, cx| {
        let mut p = crate::settings::prefs();
        p.developer_mode = true;
        p.perf_hud_pos = None;
        crate::settings::set_prefs_for_test(p);
        crate::perf_hud::developer_mode_changed(true, cx);
        cx.notify();
    });
    draw(cx, &ws, (1200., 800.));
    let b = cx.debug_bounds("perf-hud").expect("the HUD is drawn");
    assert!(
        b.origin.x < px(40.) && b.origin.y > px(400.),
        "the default corner is bottom-left: {b:?}"
    );
    assert_eq!(
        b.size,
        size(px(344.), px(128.)),
        "its natural size, not the size it painted: {b:?}"
    );
    // drag it by its body to the middle
    cx.simulate_mouse_down(b.center(), MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    cx.simulate_mouse_move(
        point(px(600.), px(400.)),
        Some(MouseButton::Left),
        gpui::Modifiers::none(),
    );
    // a second move follows too: the panel is under the pointer now, and the layer's hit test
    // must still reach it (the panel does not occlude during a drag)
    draw(cx, &ws, (1200., 800.));
    cx.simulate_mouse_move(
        point(px(700.), px(360.)),
        Some(MouseButton::Left),
        gpui::Modifiers::none(),
    );
    cx.simulate_mouse_up(
        point(px(600.), px(400.)),
        MouseButton::Left,
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1200., 800.));
    let moved = cx.debug_bounds("perf-hud").expect("the HUD after the drag");
    assert!(
        moved.origin.x > px(100.) && moved.origin.y < px(500.),
        "the HUD followed the pointer: {moved:?}"
    );
    assert_eq!(
        moved.origin,
        point(px(700. - 172.), px(360. - 64.)),
        "the second move followed the pointer: {moved:?}"
    );
    // released: a hover move no longer drags it
    cx.simulate_mouse_move(point(px(100.), px(100.)), None, gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    assert_eq!(
        cx.debug_bounds("perf-hud").expect("the HUD after release"),
        moved,
        "the release ended the drag"
    );
    // a smaller window re-clamps it
    draw(cx, &ws, (600., 420.));
    draw(cx, &ws, (600., 420.));
    let small = cx
        .debug_bounds("perf-hud")
        .expect("the HUD in the smaller window");
    assert!(
        small.right() <= px(600.) + px(0.5) && small.bottom() <= px(420.) + px(0.5),
        "the HUD stays inside the smaller window: {small:?}"
    );
    assert_eq!(
        small.size,
        size(px(344.), px(128.)),
        "a resize re-clamps the place, never the size: {small:?}"
    );
    ws.update(cx, |_, cx| {
        crate::perf_hud::developer_mode_changed(false, cx);
    });
}

#[gpui::test]
fn settings_close_is_drawn_at_every_width(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    for (w, h, sidebar) in [
        (1440., 900., true),
        (1100., 900., true),
        (1000., 900., false),
        (820., 1100., true),
        (390., 844., true),
    ] {
        ws.update(cx, |v, cx| {
            v.sidebar_open = sidebar;
            v.sidebar_auto_hidden = false;
            v.open_settings(Page::General, cx);
        });
        draw(cx, &ws, (w, h));
        let at = format!("{w} wide, sidebar {sidebar}");
        let b = cx
            .debug_bounds("settings-close")
            .unwrap_or_else(|| panic!("the close at {at}"));
        assert!(f32::from(b.size.width) >= 28., "a button at {at}");
        assert!(
            b.origin.x >= px(0.) && b.right() <= px(w),
            "in the window at {at}: {b:?}"
        );
        cx.simulate_click(b.center(), gpui::Modifiers::none());
        draw(cx, &ws, (w, h));
        assert_eq!(ws.read_with(cx, |v, _| v.view), View::Doc, "back at {at}");
    }
}

/// Esc in Settings is one layer at a time: a phone page goes to the page list, then Settings
/// leaves.
#[gpui::test]
fn settings_esc_goes_from_a_phone_page_to_the_list_then_out(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    ws.update(cx, |w, cx| {
        w.open_settings(Page::Editor, cx);
        w.sidebar_open = false;
        w.sidebar_auto_hidden = false;
        cx.notify();
    });
    draw(cx, &ws, (390., 844.));
    assert!(
        !cx.update(|_, cx| crate::delu_settings::phone_list_open(cx)),
        "a page, not the list"
    );
    cx.simulate_keystrokes("escape");
    draw(cx, &ws, (390., 844.));
    assert_eq!(ws.read_with(cx, |w, _| w.view), View::Settings);
    assert!(
        cx.update(|_, cx| crate::delu_settings::phone_list_open(cx)),
        "the first Esc goes to the list"
    );
    cx.simulate_keystrokes("escape");
    draw(cx, &ws, (390., 844.));
    assert_eq!(
        ws.read_with(cx, |w, _| w.view),
        View::Doc,
        "the second Esc leaves Settings"
    );
}

/// The tablet portrait's section list closes first; a second Esc leaves Settings.
#[gpui::test]
fn settings_esc_closes_the_tablet_section_list_first(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    ws.update(cx, |w, cx| {
        w.sidebar_open = true;
        w.sidebar_auto_hidden = false;
        w.open_settings(Page::General, cx);
    });
    draw(cx, &ws, (820., 1100.));
    let b = cx
        .debug_bounds("sidebar-toggle")
        .expect("the tablet's section button");
    cx.simulate_click(b.center(), gpui::Modifiers::none());
    draw(cx, &ws, (820., 1100.));
    assert!(
        cx.update(|_, cx| crate::delu_settings::pages_popup_open(cx)),
        "the list is open"
    );
    cx.simulate_keystrokes("escape");
    draw(cx, &ws, (820., 1100.));
    assert_eq!(ws.read_with(cx, |w, _| w.view), View::Settings);
    assert!(
        !cx.update(|_, cx| crate::delu_settings::pages_popup_open(cx)),
        "the first Esc closes the list"
    );
    cx.simulate_keystrokes("escape");
    draw(cx, &ws, (820., 1100.));
    assert_eq!(ws.read_with(cx, |w, _| w.view), View::Doc);
}

/// Settings opened from the Trash or the Graph closes back there, not to a note; the next close
/// (the Trash's or the Graph's own) goes to the note. The tooltip names that place.
#[gpui::test]
fn settings_closed_after_trash_or_graph_returns_there(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1440., 900.));
    for (what, open) in [("Trash", 0), ("Graph", 1)] {
        ws.update(cx, |w, cx| {
            if open == 0 {
                w.show_view(View::Trash, cx)
            } else {
                w.gx_open(Mode::Graph, cx)
            }
        });
        draw(cx, &ws, (1440., 900.));
        cx.update(|window, cx| {
            window.dispatch_action(Box::new(super::OpenSettings), cx);
        });
        draw(cx, &ws, (1440., 900.));
        assert_eq!(ws.read_with(cx, |w, _| w.view), View::Settings, "{what}");
        assert_eq!(
            ws.read_with(cx, |w, _| w.back_name()),
            what,
            "the tooltip names where the close goes"
        );
        let b = cx
            .debug_bounds("settings-close")
            .expect("the close is drawn");
        cx.simulate_click(b.center(), gpui::Modifiers::none());
        draw_until_view(
            cx,
            &ws,
            (1440., 900.),
            if open == 0 { View::Trash } else { View::Graph },
            &format!("back on the {what}"),
        );
        // its own close goes back to the note
        let probe = if open == 0 {
            "trash-close"
        } else {
            "graph-close"
        };
        let b = cx.debug_bounds(probe).expect("the surface's close");
        cx.simulate_click(b.center(), gpui::Modifiers::none());
        draw_until_view(
            cx,
            &ws,
            (1440., 900.),
            View::Doc,
            &format!("and on to the note from {what}"),
        );
        assert!(
            editor_focused(&ws, cx),
            "the caret has the focus after {what}"
        );
    }
}

/// The Trash's, the Graph's and a folder page's close are on screen on a phone too, not pushed
/// past the right edge by the controls that keep their place.
#[gpui::test]
fn surface_closes_are_on_screen_at_390(cx: &mut TestAppContext) {
    let (ws, cx) = open_files(
        cx,
        &[(
            "Project/Alpha".to_owned(),
            long_note().replace("# Parking", "# Alpha"),
        )],
    );
    let (note, folder) = ws.read_with(cx, |w, _| {
        (
            w.entries
                .iter()
                .find(|e| e.meta.folder.is_none())
                .map(|e| e.id.clone())
                .expect("the note"),
            w.entries
                .iter()
                .find(|e| e.meta.folder.is_some())
                .map(|e| e.id.clone())
                .expect("the folder"),
        )
    });
    cx.update(|window, cx| ws.update(cx, |w, cx| w.open(&note, window, cx)));
    draw(cx, &ws, (390., 844.));
    for (what, probe) in [
        ("trash", "trash-close"),
        ("graph", "graph-close"),
        ("folder", "folder-close"),
    ] {
        ws.update_in(cx, |w, window, cx| match what {
            "trash" => w.show_view(View::Trash, cx),
            "graph" => w.gx_open(Mode::Graph, cx),
            _ => w.open(&folder, window, cx),
        });
        draw(cx, &ws, (390., 844.));
        let b = cx
            .debug_bounds(probe)
            .unwrap_or_else(|| panic!("the close on {what}"));
        assert!(
            b.origin.x >= px(0.) && b.right() <= px(390.),
            "the close on {what} on screen: {b:?}"
        );
        // and it works from the phone
        cx.simulate_click(b.center(), gpui::Modifiers::none());
        draw(cx, &ws, (390., 844.));
        assert_eq!(
            ws.read_with(cx, |w, _| w.view),
            View::Doc,
            "back from {what}"
        );
    }
}

/// An overlay above the page takes the editor's hover handle and floating layers with it: the
/// deferred handle used to paint over the drawer and Settings (owner's screenshot). With either
/// open there is no handle to paint or to press.
#[gpui::test]
fn an_overlay_hides_the_editors_block_handle_and_its_press_area(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (390., 844.));
    // a hovered body block, as a pointer resting on it leaves
    ws.update(cx, |w, cx| {
        let ed = w.editor.clone().expect("the note is open");
        ed.update(cx, |e, cx| {
            let mut found = None;
            e.core.doc.for_each_block(|b| {
                if found.is_none() && b.kind.has_text() && !b.text.text.is_empty() {
                    found = Some(b.id);
                }
            });
            e.hover = Some(found.expect("a text block"));
            e.hover_clipped = false;
            e.typing = false;
            cx.notify();
        });
    });
    draw(cx, &ws, (390., 844.));
    let handle = cx
        .debug_bounds("block-handle")
        .expect("the handle is drawn on a hover");
    // the library drawer opens over the note
    let b = cx
        .debug_bounds("sidebar-toggle")
        .expect("the phone's sidebar control");
    cx.simulate_click(b.center(), gpui::Modifiers::none());
    std::thread::sleep(std::time::Duration::from_millis(400));
    draw(cx, &ws, (390., 844.));
    assert!(
        ws.read_with(cx, |w, _| w.mobile.drawer),
        "the drawer is open"
    );
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        assert!(e.covered, "the editor knows the drawer covers it");
        assert!(e.hover.is_none(), "a hover from before it opened goes");
    });
    assert!(
        cx.debug_bounds("block-handle").is_none(),
        "no handle paints over the drawer"
    );
    cx.simulate_click(handle.center(), gpui::Modifiers::none());
    draw(cx, &ws, (390., 844.));
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        assert!(
            e.menu.is_none(),
            "no block menu opened from under the drawer"
        );
        assert!(e.slash.is_none());
    });
    // and Settings covers the editor the same way
    ws.update(cx, |w, cx| {
        w.mobile.drawer = false;
        w.open_settings(Page::General, cx);
    });
    draw(cx, &ws, (390., 844.));
    assert!(
        ws.read_with(cx, |w, cx| w
            .editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .covered),
        "Settings covers the editor"
    );
    assert!(
        cx.debug_bounds("block-handle").is_none(),
        "no handle over Settings"
    );
}

/// Owner, 6 Dec 2026: tapping the side panel icon while typing closes the keyboard. The drawer
/// takes the keys as it opens (the editor blurs, the platform hides the IME), keeps the caret
/// and selection in the note, and leaves the keyboard down when it closes: only a tap in the
/// text asks for it again.
#[gpui::test]
fn the_phone_drawer_takes_the_keyboard_and_leaves_it_down(cx: &mut TestAppContext) {
    use delu_doc::editor::core::{Pos, Selection};
    // the owner's phone, with the IME up: the drawer still takes the whole height
    crate::delu_mobile::set_keyboard(320.);
    let (ws, cx) = open_with_text(cx, "# Parking\n\nCities copy the same parking quota.\n");
    draw(cx, &ws, (390., 844.));
    // a caret with a selection in the body, as a tap and a drag leaves it
    let sel = ws.update_in(cx, |w, window, cx| {
        let ed = w.editor.clone().expect("the note is open");
        let focus = ed.read(cx).focus.clone();
        window.focus(&focus, cx);
        let mut sel = None;
        ed.update(cx, |e, cx| {
            let block = e.core.units().last().expect("the body").id;
            let at = Selection {
                anchor: Pos::new(block, 0),
                head: Pos::new(block, 6),
            };
            e.core.sel = at;
            sel = Some(at);
            cx.notify();
        });
        sel.expect("the body")
    });
    draw(cx, &ws, (390., 844.));
    assert!(editor_focused(&ws, cx), "the note is being typed in");
    let hides = ws.read_with(cx, |w, _| w.mobile.keyboard_hides);
    // the tap on the side panel icon
    let b = cx
        .debug_bounds("sidebar-toggle")
        .expect("the phone's sidebar control");
    cx.simulate_click(b.center(), gpui::Modifiers::none());
    draw(cx, &ws, (390., 844.));
    ws.read_with(cx, |w, cx| {
        assert!(w.mobile.drawer, "the drawer opens");
        assert_eq!(
            w.mobile.keyboard_hides,
            hides + 1,
            "the IME-hide request fires"
        );
        let e = w.editor.as_ref().expect("the note").read(cx);
        assert_eq!(e.core.sel, sel, "the caret and selection stay in the note");
    });
    assert!(
        !editor_focused(&ws, cx),
        "the note lost the keys with the keyboard"
    );
    // the drawer uses the window's whole height, and the IME inset collapsing mid-slide
    // (the keyboard sliding away) moves nothing
    let out = cx
        .debug_bounds("mobile-drawer")
        .expect("the drawer is drawn");
    assert_eq!(
        f32::from(out.size.height),
        844.,
        "the drawer lays out at the full height"
    );
    assert_eq!(f32::from(out.origin.y), 0., "from the window's top edge");
    crate::delu_mobile::set_keyboard(0.);
    cx.update(|window, _| window.refresh());
    draw(cx, &ws, (390., 844.));
    let after = cx
        .debug_bounds("mobile-drawer")
        .expect("the drawer is still drawn");
    assert_eq!(
        (after.origin.y, after.size.height),
        (out.origin.y, out.size.height),
        "no jump as the keyboard goes"
    );
    // closing does not bring the keyboard back
    cx.simulate_click(gpui::point(px(350.), px(400.)), gpui::Modifiers::none());
    std::thread::sleep(std::time::Duration::from_millis(400));
    draw(cx, &ws, (390., 844.));
    assert!(
        !ws.read_with(cx, |w, _| w.mobile.drawer),
        "the scrim closes it"
    );
    assert!(
        !editor_focused(&ws, cx),
        "the keyboard stays down: nothing took the keys"
    );
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        assert_eq!(e.core.sel, sel, "the caret and selection are still there");
    });
    // a tap in the text gives the editor the keys back (and on Android the IME with them)
    let text = cx.debug_bounds("page-text").expect("the text column");
    cx.simulate_click(text.center(), gpui::Modifiers::none());
    draw(cx, &ws, (390., 844.));
    assert!(editor_focused(&ws, cx), "a tap on the text resumes typing");
    crate::delu_mobile::set_keyboard(0.);
}

/// Owner, 8 Dec 2026: after opening the sidebar and making a new note, the sidebar could not be
/// closed. A finger's vertical scroll over the drawer's list (to find the new note) left an
/// unclaimed pan in `DrawerFlow`; every later settle was then refused, so the drawer stayed on
/// screen while the app thought it was shut, and the next page drew it too.
#[gpui::test]
fn a_finger_scroll_over_the_phone_drawer_does_not_wedge_it_open(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(
        cx,
        "# Parking\n\nCities copy the same parking quota.\n\nAnd the cost lands on the rent.\n",
    );
    draw(cx, &ws, (390., 844.));
    // Pin the settle at its end: the close lands on the frame that starts it, so this test is
    // about the pan's bookkeeping, not the curve.
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(500)));
    ws.update(cx, |w, _| w.mobile.drawer = true);
    draw(cx, &ws, (390., 844.));
    assert!(
        cx.debug_bounds("mobile-drawer").is_some(),
        "the drawer is open"
    );
    // A finger pans the list up: scroll steps with no sideways movement, so the drawer never
    // claims them and they stay the list's.
    let pan = |phase| gpui::ScrollEvent {
        position: gpui::point(gpui::px(150.), gpui::px(500.)),
        delta: gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(-120.))),
        modifiers: gpui::Modifiers::none(),
        touch_phase: phase,
        source: gpui::ScrollSource::Touch,
    };
    for phase in [
        gpui::TouchPhase::Started,
        gpui::TouchPhase::Moved,
        gpui::TouchPhase::Ended,
    ] {
        cx.simulate_event(pan(phase));
        cx.run_until_parked();
    }
    // The close, through the toggle the owner tapped.
    let toggle = cx
        .debug_bounds("sidebar-toggle")
        .expect("the phone's sidebar control");
    cx.simulate_click(toggle.center(), gpui::Modifiers::none());
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    assert!(
        !ws.read_with(cx, |w, _| w.mobile.drawer),
        "the toggle shuts it after a scroll"
    );
    assert!(
        cx.debug_bounds("mobile-drawer").is_none(),
        "the drawer leaves the screen after a scroll"
    );
    crate::design::motion::freeze(None);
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

/// A render test's touch device: the phone shell, and whether a hardware keyboard has been seen
/// (a physical key pressed since the on-screen keyboard last opened, design-notes 11.9).
fn touch_device(cx: &mut TestAppContext, hardware_keyboard: bool) {
    cx.update(|cx| {
        crate::delu_mobile::set_touch_for_test(cx, true);
        if hardware_keyboard {
            let mut env = *cx.global::<crate::delu_mobile::Env>();
            env.input.physical_key();
            cx.set_global(env);
        }
    });
}

/// B3: key hints follow the platform, from one place (`shortcuts::key_hints`). A keyboardless
/// touch screen draws none — the palette's caps and footer, the library menu's rows and the
/// drawer's search hint; a phone with a hardware keyboard reads Ctrl+ off a Mac, never ⌘.
#[gpui::test]
fn key_hints_follow_the_platform(cx: &mut TestAppContext) {
    use crate::shortcuts::{KeyHints, set_key_hints_for_test};
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (390., 844.));
    touch_device(cx, false);
    draw(cx, &ws, (390., 844.));
    // the drawer's search hint
    ws.update(cx, |w, _| w.mobile.drawer = true);
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    assert!(
        cx.debug_bounds("sb-search-hint").is_none(),
        "a touch screen with no keyboard shows no key hint in the drawer"
    );
    // the library menu: Add folder and Settings carry none. Its trigger is in the drawer, which
    // slides in; open the menu the way the trigger does, from the bounds it recorded.
    assert!(
        ws.read_with(cx, |w, _| w.library_trigger_bounds())
            .is_some(),
        "the drawer's library switcher is laid out"
    );
    ws.update(cx, |w, _| w.shell.lib_open = true);
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    assert!(
        cx.debug_bounds("library-menu").is_some(),
        "the library menu opened"
    );
    for cap in ["menu-shortcut-Ctrl+,", "menu-shortcut-⌘,"] {
        assert!(
            cx.debug_bounds(cap).is_none(),
            "{cap}: no key hint without a keyboard"
        );
    }
    ws.update(cx, |w, _| w.shell.lib_open = false);
    draw(cx, &ws, (390., 844.));
    // the palette: no caps and no teaching footer
    ws.update_in(cx, |w, window, cx| {
        w.mobile.drawer = false;
        w.open_search(window, cx);
    });
    draw(cx, &ws, (390., 844.));
    assert!(
        cx.debug_bounds("pal-footer").is_none(),
        "no footer hints without a keyboard"
    );
    assert!(
        cx.debug_bounds("pal-cap-Ctrl").is_none() && cx.debug_bounds("pal-cap-⌘").is_none(),
        "no key caps without a keyboard"
    );

    // a hardware keyboard: the PC notation, in the palette and the menu alike
    touch_device(cx, true);
    set_key_hints_for_test(Some(KeyHints::Pc));
    draw(cx, &ws, (390., 844.));
    assert!(
        cx.debug_bounds("pal-cap-Ctrl").is_some(),
        "Ctrl+ in the palette"
    );
    assert!(cx.debug_bounds("pal-cap-⌘").is_none(), "no ⌘ off a Mac");
    assert!(
        cx.debug_bounds("pal-footer").is_some(),
        "the footer teaches the keys again"
    );
    ws.update_in(cx, |w, window, cx| {
        w.close_search(window, cx);
        w.mobile.drawer = true;
    });
    draw(cx, &ws, (390., 844.));
    ws.update(cx, |w, _| w.shell.lib_open = true);
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    assert!(
        cx.debug_bounds("menu-shortcut-Ctrl+,").is_some(),
        "Ctrl+, in the library menu"
    );
    assert!(
        cx.debug_bounds("menu-shortcut-⌘,").is_none(),
        "and no ⌘, on the same row"
    );
    assert!(
        cx.debug_bounds("sb-search-hint").is_some(),
        "the drawer's search hint comes back with the keyboard"
    );
    set_key_hints_for_test(None);
}

#[gpui::test]
fn trash_graph_and_folder_pages_close_back_to_the_note(cx: &mut TestAppContext) {
    let (ws, cx) = open_files(
        cx,
        &[(
            "Project/Alpha".to_owned(),
            long_note().replace("# Parking", "# Alpha"),
        )],
    );
    draw(cx, &ws, (1440., 900.));
    let (note, folder) = ws.read_with(cx, |w, _| {
        let note = w
            .entries
            .iter()
            .find(|e| e.meta.folder.is_none())
            .map(|e| e.id.clone())
            .expect("the note");
        let folder = w
            .entries
            .iter()
            .find(|e| e.meta.folder.is_some())
            .map(|e| e.id.clone())
            .expect("the folder");
        (note, folder)
    });
    cx.update(|window, cx| ws.update(cx, |w, cx| w.open(&note, window, cx)));
    draw(cx, &ws, (1440., 900.));
    set_note_place(&ws, cx, "nobody checks the numbers", 3);
    draw(cx, &ws, (1440., 900.));
    let want = ws.read_with(cx, note_place);
    let cases: [(&str, &str); 3] = [
        ("trash", "trash-close"),
        ("graph", "graph-close"),
        ("folder", "folder-close"),
    ];
    for (what, probe) in cases {
        ws.update_in(cx, |w, window, cx| match what {
            "trash" => w.show_view(View::Trash, cx),
            "graph" => w.gx_open(Mode::Graph, cx),
            _ => w.open(&folder, window, cx),
        });
        draw(cx, &ws, (1440., 900.));
        let b = cx
            .debug_bounds(probe)
            .unwrap_or_else(|| panic!("the close on {what}"));
        cx.simulate_click(b.center(), gpui::Modifiers::none());
        draw(cx, &ws, (1440., 900.));
        draw(cx, &ws, (1440., 900.));
        assert_eq!(ws.read_with(cx, |w, _| w.view), View::Doc, "{what}");
        assert_eq!(
            ws.read_with(cx, |w, _| w.current.clone()),
            Some(note.clone()),
            "{what}"
        );
        let got = ws.read_with(cx, note_place);
        assert_eq!(got.0, want.0, "the selection, {what}");
        assert_eq!(got.1, want.1, "the scroll, {what}");
        assert!(
            editor_focused(&ws, cx),
            "the caret has the focus after {what}"
        );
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
    let files: Vec<(String, String)> = names
        .iter()
        .map(|n| {
            (
                (*n).to_owned(),
                format!("# {n}\n\nCities copy the same parking quota.\n"),
            )
        })
        .collect();
    open_files(cx, &files)
}

/// [`open_with_note`] over a note of the given Markdown, named Parking.
fn open_with_text<'a>(
    cx: &'a mut TestAppContext,
    text: &str,
) -> (Entity<Workspace>, &'a mut VisualTestContext) {
    open_files(cx, &[("Parking".to_owned(), text.to_owned())])
}

/// A window over a temporary library of these notes (name, Markdown), the first one open.
fn open_files<'a>(
    cx: &'a mut TestAppContext,
    files: &[(String, String)],
) -> (Entity<Workspace>, &'a mut VisualTestContext) {
    open_files_with(cx, files, true)
}

/// [`open_files`], with the first note open or none (a window that landed on a page, as a reload does).
fn open_files_with<'a>(
    cx: &'a mut TestAppContext,
    files: &[(String, String)],
    open_first: bool,
) -> (Entity<Workspace>, &'a mut VisualTestContext) {
    crate::test_state::fresh(cx);
    let dir =
        std::env::temp_dir().join(format!("delu-voice-test-{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(&dir).expect("temp library");
    for (name, text) in files {
        // a name that starts with a dot is a library file as it is (`.delu/folder-order`)
        let path = if name.starts_with('.') || name.ends_with(".xml") {
            dir.join(name)
        } else {
            dir.join(format!("{name}.md"))
        };
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("folder");
        }
        std::fs::write(path, text).expect("note");
    }
    cx.update(|cx| {
        crate::input::bind_keys(cx);
        crate::editor::keymap::bind_keys(cx);
        super::bind_keys(cx);
        crate::regions::bind_keys(cx);
        crate::themes::load(&crate::settings::prefs().theme_id(), false, Vec::new);
        cx.set_global(SharedStore::with_top_folders(
            delu_doc::top_folders::TopFolders::transient(),
        ));
        cx.global::<SharedStore>().add_folder(&dir).expect("added");
    });
    let (ws, cx) = cx.add_window_view(Workspace::new);
    cx.run_until_parked();
    if open_first {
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
    }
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

/// A window coming forward catches up with an external edit even when the OS event stream missed
/// it; the stat stamp keeps an unchanged note from being read again on every focus.
#[gpui::test]
fn a_focus_refresh_reads_the_open_note_only_when_its_stamp_moves(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    let (path, blocks_before) = ws.read_with(cx, |w, cx| {
        let id = w.current.clone().expect("the note is open");
        let path = w.store.file_path(&id).expect("the note's file");
        let blocks = w
            .editor
            .as_ref()
            .expect("the editor")
            .read(cx)
            .core
            .doc
            .blocks
            .len();
        (path, blocks)
    });
    // The first focus records the stamp; a second one, with the file untouched, reads nothing.
    assert!(ws.update(cx, |w, cx| w.refresh_external_on_focus(None, cx)));
    assert!(ws.update(cx, |w, cx| w.refresh_external_on_focus(None, cx)));
    // Another program edits the file while the watcher is silent: the next focus takes it in.
    let mut edited = std::fs::read_to_string(&path).expect("the note");
    edited.push_str("\nAn outside paragraph.\n");
    std::fs::write(&path, edited).expect("written by another program");
    assert!(ws.update(cx, |w, cx| w.refresh_external_on_focus(None, cx)));
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        assert!(
            e.core.doc.blocks.len() > blocks_before,
            "the editor shows the outside paragraph"
        );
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

/// The Move dialog lists the folders as the sidebar does: the library's folder order, and not the folders it hides.
#[gpui::test]
fn the_move_dialog_follows_the_sidebars_folder_order(cx: &mut TestAppContext) {
    let f = |n: &str, t: &str| (n.to_owned(), t.to_owned());
    let files = [
        f("Archive/Old", "# Old\n\nOld.\n"),
        f("Essays/Parking", "# Parking\n\nCars.\n"),
        f("Journal/Today", "# Today\n\nHi.\n"),
        f(".delu/folder-order", "Journal\nEssays\n- Archive\n"),
    ];
    let (ws, cx) = open_files(cx, &files);
    // the saved preference may have the sidebar closed
    ws.update(cx, |w, _| w.sidebar_open = true);
    draw(cx, &ws, (1360., 900.));
    draw(cx, &ws, (1360., 900.));
    let (sidebar, moving): (Vec<String>, Vec<String>) = ws.read_with(cx, |w, _| {
        let sidebar = w
            .sidebar_model
            .rows
            .iter()
            .filter(|r| r.folder)
            .map(|r| r.title.to_string())
            .collect();
        let tree = crate::tree::Tree::new(&w.entries);
        // the dialog opens the library's own folder; its sub-folders are the sidebar's
        let open: std::collections::HashSet<String> = w
            .entries
            .iter()
            .filter(|e| e.meta.folder.is_some())
            .map(|e| e.id.clone())
            .collect();
        let moving = w
            .move_rows(&tree, &open)
            .into_iter()
            .filter(|(e, d)| *d == 1 && e.meta.folder.is_some() && e.note.is_none())
            .map(|(e, _)| e.title.to_string())
            .collect();
        (sidebar, moving)
    });
    let dbg = ws.read_with(cx, |w, _| {
        (
            w.sidebar_model.rows.len(),
            w.shell.order().map(|o| o.to_vec()),
            w.entries
                .iter()
                .map(|e| e.meta.rel.clone())
                .collect::<Vec<_>>(),
        )
    });
    assert_eq!(sidebar, ["Journal", "Essays"], "the sidebar {dbg:?}");
    assert_eq!(moving, sidebar, "the Move dialog");
}

/// The sidebar's open folders are kept by path: a reload opens them again.
#[gpui::test]
fn the_open_folders_come_back_after_a_reload(cx: &mut TestAppContext) {
    let f = |n: &str| (n.to_owned(), "# N\n\nText.\n".to_owned());
    let files = [f("Essays/Parking"), f("Journal/Today"), f("Top")];
    let (ws, cx) = open_files(cx, &files);
    ws.update(cx, |w, _| w.sidebar_open = true);
    draw(cx, &ws, (1360., 900.));
    let essays = |w: &Workspace| {
        w.entries
            .iter()
            .find(|e| e.meta.rel == "Essays" && e.meta.folder.is_some())
            .map(|e| e.id.clone())
            .expect("the Essays folder")
    };
    ws.update(cx, |w, cx| {
        w.expanded.clear();
        let id = essays(w);
        w.expanded.insert(id);
        cx.notify();
    });
    draw(cx, &ws, (1360., 900.));
    let saved = crate::settings::prefs()
        .open_folders
        .iter()
        .any(|(_, v)| v.iter().any(|r| r == "Essays") && !v.iter().any(|r| r == "Journal"));
    assert!(
        saved,
        "written by path: {:?}",
        crate::settings::prefs().open_folders
    );
    // the reload: nothing open, nothing remembered by the window
    ws.update(cx, |w, cx| {
        w.expanded.clear();
        w.shell.open_seen = None;
        cx.notify();
    });
    draw(cx, &ws, (1360., 900.));
    ws.read_with(cx, |w, _| {
        assert!(w.expanded.contains(&essays(w)), "Essays is open again");
        assert!(
            !w.entries
                .iter()
                .any(|e| e.meta.rel == "Journal" && w.expanded.contains(&e.id)),
            "Journal stays shut"
        );
    });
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
    open_in_subfolder_titled(cx, "Parking")
}

/// [`open_in_subfolder`] with a chosen title for the note in Essays.
fn open_in_subfolder_titled<'a>(
    cx: &'a mut TestAppContext,
    title: &str,
) -> (
    Entity<Workspace>,
    &'a mut VisualTestContext,
    std::path::PathBuf,
) {
    crate::test_state::fresh(cx);
    let dir =
        std::env::temp_dir().join(format!("delu-voice-test-{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(dir.join("Essays")).expect("temp library");
    // the title is the file's name in this library (a note's Markdown keeps no title in front
    // matter), so a long title means a long file name, as the demo library's fixture has
    std::fs::write(
        dir.join(format!("Essays/{title}.md")),
        format!("# {title}\n\nCities copy the same parking quota.\n"),
    )
    .expect("note");
    cx.update(|cx| {
        crate::input::bind_keys(cx);
        crate::editor::keymap::bind_keys(cx);
        super::bind_keys(cx);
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
                .find(|e| e.meta.rel.ends_with(&format!("/{title}.md")))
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

/// QA 54 B: Back is never greyed. On a fresh note (no place before it) it goes to the default
/// page, the library the button names ("Back to Notes"), instead of doing nothing.
#[gpui::test]
fn back_on_a_fresh_note_goes_to_the_library(cx: &mut TestAppContext) {
    use crate::nav_history::{Dir, Place};
    let (ws, cx) = open_with_note(cx);
    ws.update(cx, |w, cx| {
        // a window that opened on the note: one place, nothing behind it
        w.nav = Default::default();
        w.nav_here(cx);
        assert_eq!(w.nav_dest(Dir::Back), Some(Place::Default));
        assert_eq!(w.back_name(), "Notes");
    });
    draw(cx, &ws, (1440., 900.));
    assert!(
        cx.debug_bounds("nav-back").is_some(),
        "Back is drawn (never greyed) on a fresh note"
    );
}

/// Android's system back (spec 6.3 case 5 then 6): a note whose history is empty goes to the
/// library as a step, not a move, so the back stack stays empty and the next press is unhandled
/// and the system leaves the app. The button's `nav_dest` (always Some for Back) must not decide
/// it: that made every press "history", which bounced between the note and the library.
#[gpui::test]
fn android_back_from_a_fresh_note_leaves_after_the_library(cx: &mut TestAppContext) {
    use crate::nav_history::{BackStep, Dir, Place};
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (390., 844.));
    let note = ws.read_with(cx, |w, _| w.current.clone().expect("a note"));
    ws.update_in(cx, |w, window, cx| {
        // a window that opened on the note: one place, nothing behind it
        w.nav = Default::default();
        w.nav_here(cx);
        assert_eq!(w.android_back_step(window, cx), BackStep::Library);
        w.android_back(window, cx);
        assert_eq!(w.view, View::Default);
        assert!(
            w.nav.peek(Dir::Back, |_| true).is_none(),
            "Back added a back entry: the next press would return to the note"
        );
        assert_eq!(
            w.nav.peek(Dir::Forward, |_| true).cloned(),
            Some(Place::Note(note.clone())),
            "Forward returns to the note it left"
        );
        assert_eq!(w.android_back_step(window, cx), BackStep::Unhandled);
        // From here the press leaves: Android moves the task to the background, so nothing in the
        // app moves (the host test platform has no task to move).
        w.android_back(window, cx);
        assert_eq!(w.view, View::Default);
    });
}

/// The sidebar builds the rows in view, whatever the library's size, and its model is rebuilt
/// when the library or the unfolded folders change, not by a frame (perf-shell-plan.md, batch 3).
#[gpui::test]
fn the_sidebar_builds_the_rows_in_view_and_rebuilds_on_change(cx: &mut TestAppContext) {
    let files: Vec<(String, String)> = (0..400)
        .map(|i| {
            (
                format!("Area/Note {i:03}"),
                format!("# Note {i:03}\n\nA note.\n"),
            )
        })
        .chain((0..60).map(|i| {
            (
                format!("Folder {i:02}/Inside"),
                "# Inside\n\nx\n".to_owned(),
            )
        }))
        .collect();
    let (ws, cx) = open_files(cx, &files);
    // `open_files` opens the entry with the smallest id, and ids hash the (random) library path, so
    // which note that is changes per run: open one in "Area" from a clean tree instead
    ws.update_in(cx, |w, window, cx| {
        w.expanded.clear();
        let id = w
            .entries
            .iter()
            .find(|e| e.title == "Note 000")
            .map(|e| e.id.clone())
            .expect("an Area note");
        w.open(&id, window, cx);
    });
    cx.run_until_parked();
    // the saved preference may have the sidebar closed
    ws.update(cx, |w, _| w.sidebar_open = true);
    draw(cx, &ws, (1360., 900.));
    draw(cx, &ws, (1360., 900.));
    let (rows, built, rebuilds) = ws.read_with(cx, |w, _| {
        (
            w.sidebar_model.rows.len(),
            w.sidebar_model.built.get(),
            w.sidebar_model.rebuilds,
        )
    });
    // the open note unfolds its folder: 60 folders, "Area" and its 400 notes
    assert_eq!(rows, 461, "tree rows");
    // a 900 px window shows at most 900 / 29 rows; the list builds those and a couple more
    assert!(
        built > 0 && built <= 900 / 29 + 2,
        "{built} rows built of {rows}"
    );
    // frames at rest and a Workspace notify rebuild nothing
    for _ in 0..3 {
        draw(cx, &ws, (1360., 900.));
    }
    assert_eq!(ws.read_with(cx, |w, _| w.sidebar_model.rebuilds), rebuilds);
    // folding "Area" rebuilds the rows once
    ws.update(cx, |w, cx| {
        let id = w
            .entries
            .iter()
            .find(|e| e.title == "Area" && e.meta.folder.is_some())
            .map(|e| e.id.clone())
            .expect("the Area folder");
        w.expanded.remove(&id);
        cx.notify();
    });
    cx.run_until_parked();
    draw(cx, &ws, (1360., 900.));
    let (rows2, built2, rebuilds2) = ws.read_with(cx, |w, _| {
        (
            w.sidebar_model.rows.len(),
            w.sidebar_model.built.get(),
            w.sidebar_model.rebuilds,
        )
    });
    assert_eq!(rows2, rows - 400);
    assert_eq!(rebuilds2, rebuilds + 1);
    assert!(
        built2 > 0 && built2 <= 900 / 29 + 2,
        "{built2} rows built of {rows2}"
    );
}

/// A window over one top-level folder lists that library's notes and folders: the library's own
/// row goes and its contents take its place. (Dropping the depth-1 rows too emptied the whole
/// Notes list of a one-library window.)
#[gpui::test]
fn a_single_library_lists_its_notes(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_two_notes(cx);
    draw(cx, &ws, (1360., 900.));
    ws.read_with(cx, |w, _| {
        let names: Vec<&str> = w
            .sidebar_model
            .rows
            .iter()
            .map(|r| r.title.as_ref())
            .collect();
        assert!(
            names.contains(&"Newsletter") && names.contains(&"Parking"),
            "{names:?}"
        );
        assert!(
            w.sidebar_model
                .rows
                .iter()
                .all(|r| !r.id.starts_with("top:")),
            "the library's own row is not drawn: {names:?}"
        );
    });
}

/// The phone's library draws its notes from a virtual list: a frame builds the rows in view and
/// its overdraw, not the library (the sidebar's model supplies the rows, as for the desktop
/// `uniform_list`; `zed:crates/project_panel/src/project_panel.rs:7784`).
#[gpui::test]
fn the_phone_library_builds_only_the_rows_in_view(cx: &mut TestAppContext) {
    let files: Vec<(String, String)> = (0..200)
        .map(|i| (format!("Note {i}"), format!("# Note {i}\n\nx\n")))
        .collect();
    let (ws, cx) = open_files(cx, &files);
    // The layout has to be the phone's before the view changes: at a wider one the next frame
    // opens the note again (see the refused-file test).
    draw(cx, &ws, (390., 844.));
    ws.update(cx, |w, cx| {
        w.view = View::Default;
        w.mobile.drawer = false;
        w.sidebar_open = false;
        w.sidebar_auto_hidden = false;
        cx.notify();
    });
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    let (rows, items, built) = ws.read_with(cx, |w, _| {
        (
            w.sidebar_model.rows.len(),
            w.mobile.library_list.as_ref().map_or(0, |l| l.item_count()),
            w.mobile.library_built.get(),
        )
    });
    assert!(rows >= 200, "{rows} rows");
    assert_eq!(
        items,
        rows + 5,
        "the tree plus the four quick rows and the label"
    );
    assert!(
        built > 0 && built < 80,
        "{built} rows built of {items}: the list built the library"
    );
    println!("phone library: {items} items, {built} rows built in a frame");
}

/// A block's visual rows are built once and reused: a frame with nothing changed (a scroll, a
/// blink) does not walk every line of every visible block again; a width change does.
#[gpui::test]
fn an_unchanged_frame_reuses_the_blocks_rows(cx: &mut TestAppContext) {
    let text: String = (0..24)
        .map(|i| {
            format!(
                "Paragraph {i} with enough words to wrap at least once when the page is narrower than the window.\n\n"
            )
        })
        .collect();
    let (ws, cx) = open_with_text(cx, &text);
    draw(cx, &ws, (1280., 800.));
    draw(cx, &ws, (1280., 800.));
    let ed = ws
        .read_with(cx, |w, _| w.editor.clone())
        .expect("a note is open");
    let counters = |cx: &mut VisualTestContext| {
        ed.read_with(cx, |e, _| {
            let c = e.cache.borrow();
            (c.rows_built(), c.rows_reused())
        })
    };
    let (built, _) = counters(cx);
    assert!(built > 0, "the first frames built rows");
    // A frame is evidence only when the page had nothing to change. A frame with nothing changed
    // reuses the rows the block already has; in isolation every one does (14 rows, and 21 with
    // the editor invalidated by hand). The layout key includes the theme generation, which covers
    // theme, font and zoom changes, and those are process-wide: another test running in parallel
    // applies its own look (`settings::apply` on every setup), so one of our frames legitimately
    // shapes the blocks again. That frame is not evidence; the next one at the new look is. So a
    // frame counts only when the generation held still across it and across the frame before it,
    // a still frame that builds rows is a real miss, and 256 frames without one is a failure.
    let mut settled: Option<u64> = None;
    let mut again = built;
    let mut reused = 0;
    let mut frames = 0;
    let mut still_frames = 0;
    for _ in 0..256 {
        let look = crate::themes::generation();
        let before = counters(cx);
        draw(cx, &ws, (1280., 800.));
        let after = counters(cx);
        let held = crate::themes::generation();
        let still = held == look;
        let evidence = still && settled == Some(look);
        settled = still.then_some(look);
        frames += 1;
        again = after.0;
        if !evidence {
            still_frames += usize::from(still);
            continue;
        }
        assert_eq!(
            after.0, before.0,
            "an unchanged frame built rows again (frame {frames})"
        );
        reused = after.1 - before.1;
        break;
    }
    assert!(
        reused > 0,
        "{frames} frames ({still_frames} at a still look) reused no block's rows: {built} built, \
         {again} after"
    );
    draw(cx, &ws, (1000., 800.));
    let narrower = counters(cx).0;
    assert!(
        narrower > again,
        "a narrower page wraps again, so its rows are built again"
    );
    println!(
        "rows built: first frame {built}, unchanged frame {again} ({reused} blocks reused after {frames} frame(s)), narrower page {narrower}"
    );
}

/// The Delu sidebar's Rename opens an inline field in the row: typing and Enter rename the note,
/// Esc leaves the name as it was (QA 25, 29: the row menu's Rename did nothing).
#[gpui::test]
fn the_sidebar_rename_edits_the_row_in_place(cx: &mut TestAppContext) {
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
    let title = |ws: &Entity<Workspace>, cx: &mut VisualTestContext, id: &str| {
        ws.read_with(cx, |w, _| {
            w.entries
                .iter()
                .find(|e| e.id == id)
                .map(|e| e.title.clone())
        })
    };
    // Esc: the field closes and the name stays
    cx.update(|window, cx| ws.update(cx, |w, cx| w.start_rename(&id, window, cx)));
    draw(cx, &ws, (1360., 900.));
    assert!(
        ws.read_with(cx, |w, _| w.rename.is_some()),
        "the field opens"
    );
    let focused = cx.update(|window, cx| {
        ws.read(cx)
            .rename
            .as_ref()
            .is_some_and(|r| r.field.read(cx).is_focused(window))
    });
    assert!(focused, "the rename field takes the keys");
    cx.simulate_input("Scratch");
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(ws.read_with(cx, |w, _| w.rename.is_none()), "Esc closes it");
    assert_eq!(title(&ws, cx, &id).as_deref(), Some("Newsletter"));
    // Enter: the note takes the new name
    cx.update(|window, cx| ws.update(cx, |w, cx| w.start_rename(&id, window, cx)));
    draw(cx, &ws, (1360., 900.));
    cx.simulate_input("Gamma");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    draw(cx, &ws, (1360., 900.));
    assert!(
        ws.read_with(cx, |w, _| w.rename.is_none()),
        "Enter closes it"
    );
    assert_eq!(title(&ws, cx, &id).as_deref(), Some("Gamma"));
}

/// The ⋯ menu's Properties shows the note's front matter, read-only, and Esc closes it (QA 29).
#[gpui::test]
fn the_properties_sheet_lists_the_front_matter(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(
        cx,
        "---\ntitle: Parking\nstatus: draft\ntags: [cities]\n---\n\n# Parking\n\nBody.\n",
    );
    draw(cx, &ws, (1360., 900.));
    cx.update(|window, cx| ws.update(cx, |w, cx| w.open_doc_props(window, cx)));
    draw(cx, &ws, (1360., 900.));
    let rows = ws
        .read_with(cx, |w, _| w.doc_props.clone())
        .expect("the sheet is open");
    assert!(
        rows.contains(&("status".to_owned(), "draft".to_owned())),
        "{rows:?}"
    );
    assert!(
        rows.contains(&("tags".to_owned(), "cities".to_owned())),
        "{rows:?}"
    );
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(
        ws.read_with(cx, |w, _| w.doc_props.is_none()),
        "Esc closes it"
    );
}

/// "#" in the palette lists the library's tags with counts, not one note (QA 29).
#[gpui::test]
fn a_hash_in_the_palette_lists_the_tags(cx: &mut TestAppContext) {
    use crate::delu_palette::Row;
    let (ws, cx) = open_files(
        cx,
        &[
            (
                "One".to_owned(),
                "---\ntags: [cities, housing]\n---\n# One\n\nx\n".to_owned(),
            ),
            (
                "Two".to_owned(),
                "# Two\n\nAbout #cities and more.\n".to_owned(),
            ),
            ("Three".to_owned(), "# Three\n\nNo tags.\n".to_owned()),
        ],
    );
    let (tags, rows) = cx.update(|_, cx| {
        ws.update(cx, |w, cx| {
            w.search.update(cx, |f, cx| f.set_text("#", cx));
            (w.palette_tags(), w.palette_rows(cx))
        })
    });
    assert_eq!(
        tags.counts,
        [("cities".to_owned(), 2), ("housing".to_owned(), 1)]
    );
    assert!(
        rows.iter().all(|r| matches!(r, Row::Tag(_))),
        "{} rows",
        rows.len()
    );
    assert_eq!(rows.len(), 2);
    // "#hou" narrows the tags and lists the notes under them
    let rows = cx.update(|_, cx| {
        ws.update(cx, |w, cx| {
            w.search.update(cx, |f, cx| f.set_text("#hou", cx));
            w.palette_rows(cx)
        })
    });
    assert!(matches!(rows[0], Row::Tag(1)));
    assert!(rows.iter().skip(1).all(|r| matches!(r, Row::Note(_))) && rows.len() == 2);
}

/// A library row shows "+" (folders) and "…" on hover, and each opens its menu (QA 42).
#[gpui::test]
fn a_sidebar_folder_row_has_a_plus_and_a_more_button(cx: &mut TestAppContext) {
    let (ws, cx, _dir) = open_in_subfolder(cx);
    ws.update(cx, |w, cx| {
        w.sidebar_open = true;
        w.sidebar_auto_hidden = false;
        cx.notify();
    });
    for _ in 0..3 {
        draw(cx, &ws, (1360., 900.));
    }
    let essays = ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .find(|e| e.meta.folder.as_deref() == Some("Essays"))
            .map(|e| e.id.clone())
            .expect("the Essays folder")
    });
    let at = |cx: &mut VisualTestContext, slot: String| {
        ws.read_with(cx, |w, _| w.more_bounds.borrow().get(&slot).copied())
            .unwrap_or_else(|| panic!("{slot} was not drawn"))
            .center()
    };
    let click = |cx: &mut VisualTestContext, p| {
        let m = gpui::Modifiers::none();
        cx.simulate_mouse_move(p, None, m);
        cx.simulate_mouse_down(p, gpui::MouseButton::Left, m);
        cx.simulate_mouse_up(p, gpui::MouseButton::Left, m);
        cx.run_until_parked();
    };
    let p = at(cx, format!("add-doc-{essays}"));
    click(cx, p);
    assert!(
        ws.read_with(cx, |w, _| w.create_menu.is_some()),
        "the + opens the New menu"
    );
    draw(cx, &ws, (1360., 900.));
    let p = at(cx, format!("doc-{essays}"));
    click(cx, p);
    assert!(
        ws.read_with(cx, |w, _| w
            .row_menu
            .as_ref()
            .is_some_and(|m| m.id == essays)),
        "the … opens the row's menu"
    );
}

/// A deleted note leaves no chip or status words in the empty pane (QA 42).
#[gpui::test]
fn an_empty_pane_keeps_no_chip_of_the_deleted_note(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1360., 900.));
    cx.run_until_parked();
    assert!(ws.read_with(cx, |w, cx| w.reader.path.is_some()
        && w.gx_chip(cx).is_some()));
    for slot in ["status-saved", "status-words", "status-format"] {
        assert!(cx.debug_bounds(slot).is_some(), "{slot} with a note open");
    }
    ws.update(cx, |w, cx| {
        w.current = None;
        w.editor = None;
        cx.notify();
    });
    draw(cx, &ws, (1360., 900.));
    assert!(ws.read_with(cx, |w, cx| w.gx_chip(cx).is_none()), "no chip");
    // QA 45 item 5: no dangling "saved", "0 words" or "Markdown" with no note open
    for slot in ["status-saved", "status-words", "status-format"] {
        assert!(cx.debug_bounds(slot).is_none(), "{slot} after the delete");
    }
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
    ws.read_with(cx, |w, _| {
        assert_eq!(w.entries.len(), before + 1, "a note was made");
        assert!(w.current.is_some(), "and it is open");
    });
}

/// QA 47 item 2: "Open settings" from the Graph page, through the palette as it is used (⌘K, the
/// query typed, ↩), stayed on the Graph. The action is dispatched once the palette has closed and
/// the workspace root has the keys; the direct row call in the test above never typed the query.
#[gpui::test]
fn open_settings_from_the_graph_through_the_palettes_enter(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1360., 900.));
    ws.update(cx, |w, cx| w.gx_open(Mode::Graph, cx));
    draw(cx, &ws, (1360., 900.));
    ws.update_in(cx, |w, window, cx| w.open_search(window, cx));
    draw(cx, &ws, (1360., 900.));
    cx.simulate_input("Open settings");
    draw(cx, &ws, (1360., 900.));
    cx.simulate_keystrokes("enter");
    draw(cx, &ws, (1360., 900.));
    ws.read_with(cx, |w, _| {
        assert_eq!(
            w.view,
            View::Settings,
            "the palette's Enter opened Settings"
        );
        assert!(!w.search_open, "and closed the palette");
    });
}

/// Every palette command runs from the Trash, the Graph and Settings: closing the palette gives the
/// focus to the workspace root (not the hidden editor), so dispatched actions find their handlers.
#[gpui::test]
fn every_palette_command_runs_from_trash_graph_and_settings(cx: &mut TestAppContext) {
    use crate::delu_palette::{COMMANDS, Row};
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1360., 900.));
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
                    if cmd.ctx() == crate::delu_palette::CmdCtx::Note {
                        assert!(at.is_none(), "{} is a note command, from {page}", cmd.title);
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
        cx.update(|window, _| crate::design::menu_has_focus(window)),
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
    assert!(cx.update(|window, _| crate::design::menu_has_focus(window)));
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

/// A second press on a menu's trigger closes the menu, and the click that follows does not open it
/// again: the outside-press dismissal leaves the trigger's own press alone (`Popover::dismiss`).
fn second_press_closes(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    size: (f32, f32),
    trigger: impl Fn(&Workspace) -> Option<gpui::Bounds<gpui::Pixels>>,
    open: impl Fn(&Workspace) -> bool,
) {
    second_press_closes_by(ws, cx, size, |w, _| trigger(w), |w, _| open(w))
}

/// [`second_press_closes`] for a trigger whose state lives outside the Workspace (a global).
fn second_press_closes_by(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    size: (f32, f32),
    trigger: impl Fn(&Workspace, &gpui::App) -> Option<gpui::Bounds<gpui::Pixels>>,
    open: impl Fn(&Workspace, &gpui::App) -> bool,
) {
    // one resize, then frames at that size: a resize closes the model list (`close_model_menu`)
    draw(cx, ws, size);
    let frame = |cx: &mut VisualTestContext, ws: &Entity<Workspace>| {
        ws.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
    };
    let at = ws
        .read_with(cx, |w, cx| trigger(w, cx))
        .expect("the trigger was drawn")
        .center();
    // a frame between the press and the release, as a browser draws one
    let click = |cx: &mut VisualTestContext| {
        let m = gpui::Modifiers::none();
        cx.simulate_mouse_move(at, None, m);
        cx.simulate_mouse_down(at, gpui::MouseButton::Left, m);
        frame(cx, ws);
        cx.simulate_mouse_up(at, gpui::MouseButton::Left, m);
        frame(cx, ws);
    };
    click(cx);
    assert!(
        ws.read_with(cx, |w, cx| open(w, cx)),
        "one press opens it, and it is still open once the click is done"
    );
    click(cx);
    assert!(
        !ws.read_with(cx, |w, cx| open(w, cx)),
        "the second press closes it and the click does not reopen it"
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
    second_press_closes(
        &ws,
        cx,
        (1360., 900.),
        |w| w.theme_anchor.get(),
        |w| w.theme_menu.is_some(),
    );
    second_press_closes(
        &ws,
        cx,
        (1360., 900.),
        |w| w.font_anchors.borrow().get("ui").copied(),
        |w| w.font_menu_open(),
    );
    second_press_closes(
        &ws,
        cx,
        (1360., 900.),
        |w| w.font_anchors.borrow().get("doc").copied(),
        |w| w.font_menu_open(),
    );
}

/// QA 58 item 3: Settings › Appearance at 390 (the phone). The Interface font list is a 460 px
/// column on a desktop and ran off the right edge of the phone's window, clipping its samples;
/// it is now the window less its margins, and the Document font list with it. The theme list and
/// a General page picker stay inside the window too.
#[gpui::test]
fn phone_settings_menus_stay_inside_the_window(cx: &mut TestAppContext) {
    use crate::settings::FontTarget;
    let (ws, cx) = open_with_note(cx);
    let phone = (390., 844.);
    let inside = |cx: &mut VisualTestContext, selector: &'static str| {
        let b = cx
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("{selector} is drawn"));
        assert!(
            b.left() >= px(0.) && b.right() <= px(phone.0) + px(0.5),
            "{selector} runs off the phone's window: {b:?}"
        );
        assert!(
            b.top() >= px(0.) && b.bottom() <= px(phone.1) + px(0.5),
            "{selector} runs off the phone's window: {b:?}"
        );
        b
    };
    ws.update(cx, |w, cx| w.open_settings(Page::Appearance, cx));
    draw(cx, &ws, phone);
    for target in [FontTarget::Ui, FontTarget::Doc] {
        cx.update(|window, cx| ws.update(cx, |w, cx| w.toggle_font_menu(target, window, cx)));
        draw(cx, &ws, phone);
        let menu = inside(cx, "font-menu");
        assert!(
            f32::from(menu.size.width) <= phone.0 - 16. + 0.5,
            "{target:?}'s list keeps the window's margins: {menu:?}"
        );
        assert_inside(cx, "font-menu", "font-menu-search");
        cx.update(|window, cx| ws.update(cx, |w, cx| w.toggle_font_menu(target, window, cx)));
        draw(cx, &ws, phone);
    }
    // the Document theme list (220 wide) from its field, scrolled into view
    ws.update(cx, |w, cx| {
        w.settings_scroll.set_offset(point(px(0.), px(400.)));
        cx.notify();
    });
    draw(cx, &ws, phone);
    ws.update(cx, |w, cx| {
        w.theme_menu = Some(crate::settings::prefs().theme_id());
        cx.notify();
    });
    draw(cx, &ws, phone);
    inside(cx, "theme-menu");
    ws.update(cx, |w, cx| {
        w.theme_menu = None;
        w.settings_scroll.set_offset(point(px(0.), px(0.)));
        cx.notify();
    });
    // General's "Open links" picker (224 wide)
    ws.update(cx, |w, cx| w.open_settings(Page::General, cx));
    draw(cx, &ws, phone);
    let at = ws
        .read_with(cx, |w, _| {
            *w.pref_anchors
                .borrow()
                .get("browser")
                .expect("the Open links picker is drawn")
        })
        .center();
    cx.simulate_click(at, gpui::Modifiers::none());
    draw(cx, &ws, phone);
    inside(cx, "pref-menu");
}

/// QA 58 item 3, the sweep: every Settings page at 390 keeps its column inside the window, and
/// the Document theme preview's callout wraps inside the page instead of running off the edge
/// with its words clipped (two text runs on one flex row measured at full width).
#[gpui::test]
fn phone_settings_pages_and_the_preview_stay_inside_the_window(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    let phone = (390., 844.);
    for page in [
        Page::General,
        Page::Editor,
        Page::Appearance,
        Page::Shortcuts,
        Page::Library,
        Page::About,
        Page::Graph,
        Page::Voice,
    ] {
        ws.update(cx, |w, cx| w.open_settings(page, cx));
        draw(cx, &ws, phone);
        let column = cx
            .debug_bounds("settings-column")
            .unwrap_or_else(|| panic!("{page:?} draws its column"));
        assert!(
            column.left() >= px(0.) && column.right() <= px(phone.0) + px(0.5),
            "{page:?}'s column runs off the phone's window: {column:?}"
        );
    }
    // the sample page at the bottom of Appearance: its callout is inside the page's text column
    ws.update(cx, |w, cx| {
        w.open_settings(Page::Appearance, cx);
        w.settings_scroll.set_offset(point(px(0.), px(2000.)));
        cx.notify();
    });
    draw(cx, &ws, phone);
    draw(cx, &ws, phone);
    let page = cx
        .debug_bounds("settings-preview-page")
        .expect("the theme preview is drawn");
    let callout = cx
        .debug_bounds("settings-callout")
        .expect("the callout is drawn");
    let text = cx
        .debug_bounds("settings-callout-text")
        .expect("the callout's words are drawn");
    assert!(
        callout.right() <= page.right() + px(0.5),
        "the callout runs past its page: {callout:?} in {page:?}"
    );
    assert!(
        text.right() <= callout.right() + px(0.5),
        "the callout's words run past it: {text:?} in {callout:?}"
    );
    assert!(
        f32::from(callout.right()) <= phone.0 + 0.5,
        "the callout runs off the phone's window: {callout:?}"
    );
}

/// Settings › Delu: the model field opens its list, a second press closes it.
#[gpui::test]
fn a_second_press_on_the_model_field_closes_its_list(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    ws.update(cx, |w, cx| {
        w.set_pref(
            |p| p.reader.provider = crate::delu_settings::Provider::Anthropic,
            cx,
        );
        w.open_settings(Page::Reader, cx)
    });
    second_press_closes_by(
        &ws,
        cx,
        (1360., 900.),
        |_, cx| crate::delu_settings::model_trigger(cx).0,
        |_, cx| crate::delu_settings::model_trigger(cx).1,
    );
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

/// Check me with a provider that has no key opens Settings at the key field (QA 29).
#[gpui::test]
fn the_key_prompt_opens_settings_on_the_delu_page(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    cx.update(|window, cx| ws.update(cx, |w, cx| w.open_reader_settings(true, window, cx)));
    draw(cx, &ws, (1360., 900.));
    ws.read_with(cx, |w, _| {
        assert_eq!(w.view, View::Settings);
        assert_eq!(w.settings_page, Page::Reader);
    });
}

/// The harness's `row`, `hoverrow` and `clickrow` find the Delu sidebar's rows by their title.
#[cfg(feature = "devtools")]
#[gpui::test]
fn the_sidebar_rows_carry_row_probes(cx: &mut TestAppContext) {
    let (ws, cx) = open_files(
        cx,
        &[
            ("Project/Alpha".to_owned(), "# Alpha\n\nx\n".to_owned()),
            ("Project/Beta".to_owned(), "# Beta\n\nx\n".to_owned()),
        ],
    );
    ws.update(cx, |w, _| w.sidebar_open = true);
    draw(cx, &ws, (1360., 900.));
    // what `row` does: forget the rows, draw one refreshed frame, look
    let shown = cx.update(|window, cx| {
        crate::devtools::rows_begin(window);
        window.refresh();
        window.draw(cx).clear(cx);
        crate::devtools::shown_rows(window)
    });
    for title in [
        "Today", "Inbox", "Pinned", "Graph", "Project", "Alpha", "Beta",
    ] {
        assert!(shown.iter().any(|t| t == title), "{title}: {shown:?}");
    }
}

/// The cached regions fill their slots: the status bar and the top bar span the content (to the
/// window's right edge, from the sidebar's), at every window size, with the sidebar shown or
/// hidden; focus mode shows neither (QA entry 20, items 1 to 3).
#[gpui::test]
fn regions_fill_their_slots(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    for (w, h) in [(1440., 900.), (1000., 800.), (768., 1000.), (1152., 800.)] {
        for sidebar in [true, false] {
            ws.update(cx, |v, cx| {
                v.sidebar_open = sidebar;
                v.sidebar_auto_hidden = false;
                cx.notify();
            });
            for _ in 0..3 {
                draw(cx, &ws, (w, h));
            }
            let top = cx.debug_bounds("region-top-bar").expect("top bar drawn");
            let status = cx
                .debug_bounds("region-status-bar")
                .expect("status bar drawn");
            let at = format!("{w}x{h}, sidebar {sidebar}");
            for (name, b) in [("top bar", top), ("status bar", status)] {
                assert_eq!(f32::from(b.right()), w, "{name} right edge, {at}");
                assert!(
                    f32::from(b.left()) >= 0. && f32::from(b.size.width) > 0.,
                    "{name}, {at}"
                );
            }
            let title = cx.debug_bounds("top-bar-title").expect("title drawn");
            assert!(
                f32::from(title.size.width) >= 50.,
                "the title is not cut, {at}: {title:?}"
            );
            assert_eq!(top.left(), status.left(), "same left edge, {at}");
            let bar_h = crate::shell::chrome::bar_h();
            assert_eq!(f32::from(top.size.height), bar_h, "top bar height, {at}");
            assert_eq!(
                f32::from(status.bottom()),
                h,
                "status bar at the bottom, {at}"
            );
            let beside = ws.read_with(cx, |v, _| v.sidebar_open);
            if beside && w >= 1000. {
                assert!(
                    f32::from(top.left()) > 0.,
                    "the bars start after the sidebar, {at}"
                );
            }
        }
    }
    // focus mode hides the status bar (the focus strip replaces the top bar)
    ws.update(cx, |v, cx| v.enter_focus(cx));
    for _ in 0..3 {
        draw(cx, &ws, (1440., 900.));
    }
    assert!(
        ws.read_with(cx, |v, _| v.focus_mode.on()),
        "focus mode is on"
    );
    assert!(
        cx.debug_bounds("region-status-bar").is_none(),
        "no status bar in focus mode"
    );
    assert!(
        cx.debug_bounds("region-top-bar").is_none(),
        "no top bar in focus mode"
    );
}

/// What a press at `(x, y)` asks of the window: true when the strip starts a window move.
fn drags_at(cx: &mut VisualTestContext, x: f32, y: f32) -> bool {
    crate::ui::TITLE_BAR_ACTS.with(|a| a.borrow_mut().clear());
    let at = gpui::point(px(x), px(y));
    cx.simulate_mouse_move(at, None, Default::default());
    cx.simulate_mouse_down(at, gpui::MouseButton::Left, Default::default());
    crate::ui::TITLE_BAR_ACTS.with(|a| !a.borrow().is_empty())
}

fn open_page(ws: &Entity<Workspace>, cx: &mut VisualTestContext, name: &str, sidebar: bool) {
    ws.update(cx, |v, cx| {
        v.sidebar_open = sidebar;
        match name {
            "note" => v.show_view(View::Doc, cx),
            "folder" => v.show_view(View::Folder, cx),
            "trash" => v.show_view(View::Trash, cx),
            "settings" => v.open_settings(Page::General, cx),
            "graph" => v.gx_open(Mode::Graph, cx),
            "table" => v.gx_open(Mode::Table, cx),
            _ => v.gx_open(Mode::Tensions, cx),
        }
        cx.notify();
    });
}

/// The top strip of the window works like a native title bar on every page and at every layout:
/// a press on its empty space starts a window move (a double press zooms it). QA entry 33.
#[gpui::test]
fn the_top_strip_drags_the_window(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    for (w, h) in [(1214., 800.), (1440., 900.), (820., 1100.), (390., 844.)] {
        for sidebar in [true, false] {
            for page in [
                "note", "folder", "trash", "settings", "graph", "table", "tens",
            ] {
                open_page(&ws, cx, page, sidebar);
                // the resize, the page's first frame, and a settle frame: under load the bar's hit
                // areas can still be the previous size's after two (QA 49: 10 of 49 at 390 settings)
                draw(cx, &ws, (w, h));
                draw(cx, &ws, (w, h));
                draw(cx, &ws, (w, h));
                let at = format!("{w}x{h} {page} sidebar={sidebar}");
                let mut hits = 0;
                let mut n: usize = 0;
                let mut x = 2.;
                while x < w {
                    n += 1;
                    hits += usize::from(drags_at(cx, x, 10.5));
                    x += 8.;
                }
                // A phone's Settings bar is mostly controls: the exit row named after the place
                // it goes back to, the title and the close. Its empty strip is narrow by design,
                // so the share there is smaller (QA 49: 9 to 10 of 49 points at 390, under load).
                let need = if w <= 390. && page == "settings" {
                    6
                } else {
                    n.div_ceil(4)
                };
                assert!(
                    hits >= need,
                    "{at}: the strip drags at {hits} of {n} points"
                );
                // the strip over the library (the traffic lights' side) drags too
                if w >= 1000. && sidebar && !matches!(page, "settings") {
                    assert!(drags_at(cx, 150., 10.5), "{at}: sidebar strip");
                }
            }
        }
    }
}

/// Buttons on the strip keep their presses: no move, no zoom.
#[gpui::test]
fn buttons_on_the_top_strip_do_not_drag(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    for (w, h) in [(1214., 800.), (1440., 900.), (820., 1100.)] {
        for page in ["graph", "table", "tens"] {
            open_page(&ws, cx, page, true);
            draw(cx, &ws, (w, h));
            draw(cx, &ws, (w, h));
            let at = format!("{w}x{h} {page}");
            let mut seen = 0;
            for sel in ["gx-pill-tb-tens", "gx-pill-table", "gx-pill-tb-props"] {
                let Some(b) = cx.debug_bounds(sel) else {
                    continue;
                };
                seen += 1;
                let (cx_, cy) = (f32::from(b.center().x), f32::from(b.center().y));
                assert!(!drags_at(cx, cx_, cy), "{at}: {sel} starts a window move");
                // the air just left of the button is the strip's
                assert!(
                    drags_at(cx, f32::from(b.left()) - 3., cy),
                    "{at}: beside {sel} the strip drags"
                );
            }
            assert!(seen > 0, "{at}: no Graph button drawn");
        }
    }
}

/// The Graph's chip row sits under its top bar, never behind it, and no chip is cut at its top
/// or bottom (the bar's slot and the bar agree at every layout).
#[gpui::test]
fn the_graph_chip_row_clears_the_top_bar(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    let mut rows = 0;
    for (w, h) in [
        (1214., 800.),
        (1440., 900.),
        (1000., 800.),
        (820., 1100.),
        (1324., 800.),
    ] {
        for page in ["graph", "table"] {
            open_page(&ws, cx, page, true);
            draw(cx, &ws, (w, h));
            draw(cx, &ws, (w, h));
            let at = format!("{w}x{h} {page}");
            let top = cx.debug_bounds("gx-top").expect("graph top bar drawn");
            let Some(row) = cx.debug_bounds("gx-chips-row") else {
                continue;
            };
            rows += 1;
            assert!(
                row.top() >= top.bottom(),
                "{at}: the bar {top:?} covers the chip row {row:?}"
            );
            let chip = cx
                .debug_bounds("gx-chip-only")
                .expect("only-tensions chip drawn");
            assert!(
                chip.top() >= row.top() && chip.bottom() <= row.bottom(),
                "{at}: the chip {chip:?} leaves its row {row:?}"
            );
        }
    }
    assert!(rows > 0, "the chip row was never drawn");
}

/// A drawer opened on a tablet closes on Esc and on a change of layout.
#[gpui::test]
fn drawer_and_sheet_close(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (768., 1000.));
    ws.update_in(cx, |w, window, cx| w.toggle_sidebar_key(window, cx));
    assert!(
        ws.read_with(cx, |w, _| w.mobile.drawer),
        "the key opens the drawer at 768"
    );
    draw(cx, &ws, (768., 1000.));
    ws.update_in(cx, |w, window, cx| window.focus(&w.focus, cx));
    cx.simulate_keystrokes("escape");
    assert!(!ws.read_with(cx, |w, _| w.mobile.drawer), "Esc closes it");
    ws.update_in(cx, |w, window, cx| w.toggle_sidebar_key(window, cx));
    draw(cx, &ws, (1440., 900.));
    assert!(
        !ws.read_with(cx, |w, _| w.mobile.drawer),
        "a layout change closes it"
    );
    // Esc with the caret in the note: the drawer takes it, the paragraph behind is not selected
    draw(cx, &ws, (768., 1000.));
    ws.update_in(cx, |w, window, cx| {
        if let Some(ed) = w.editor.clone() {
            let f = ed.read(cx).focus.clone();
            window.focus(&f, cx);
        }
        w.mobile.drawer = true;
        cx.notify();
    });
    draw(cx, &ws, (768., 1000.));
    cx.simulate_keystrokes("escape");
    assert!(
        !ws.read_with(cx, |w, _| w.mobile.drawer),
        "Esc in the note closes the drawer"
    );
    let selected = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .is_some_and(|e| e.read(cx).core.in_block_mode())
    });
    assert!(!selected, "the paragraph behind was not block-selected");
    // the drawer shuts when the window crosses the dock threshold (999 to 1000)
    ws.update(cx, |w, cx| {
        w.mobile.drawer = true;
        cx.notify();
    });
    draw(cx, &ws, (999., 1000.));
    ws.update(cx, |w, cx| {
        w.mobile.drawer = true;
        cx.notify();
    });
    draw(cx, &ws, (1000., 1000.));
    assert!(
        !ws.read_with(cx, |w, _| w.mobile.drawer),
        "crossing 1000 closes it"
    );
}

/// QA 24 item 7: the top bar keeps the whole title at medium widths, sidebar shown or not.
#[gpui::test]
fn the_title_stays_whole_at_medium_widths(cx: &mut TestAppContext) {
    let name = "A street is a room without a ceiling";
    let (ws, cx) = open_files(
        cx,
        &[(
            name.to_owned(),
            format!("# {name}\n\nCities copy the parking quota.\n"),
        )],
    );
    for (w, sidebar) in [(1000., true), (900., false), (1000., false), (768., false)] {
        ws.update(cx, |v, cx| {
            v.sidebar_open = sidebar;
            v.sidebar_auto_hidden = false;
            cx.notify();
        });
        for _ in 0..3 {
            draw(cx, &ws, (w, 800.));
        }
        let title = cx.debug_bounds("top-bar-title").expect("title drawn");
        let need = 6. * name.chars().count() as f32;
        assert!(
            f32::from(title.size.width) >= need,
            "the title is cut at {w}, sidebar {sidebar}: {} < {need}",
            f32::from(title.size.width)
        );
    }
}

/// What the regions render on a caret blink and on a Workspace notify (perf-shell-plan.md, batch 2).
/// The counters exist in builds with the `devtools` feature only: `cargo test -p delu-pad --bin
/// delu-pad --features devtools regions_follow`.
#[cfg(feature = "devtools")]
mod region_counts {
    use super::*;

    fn count(map: &std::collections::BTreeMap<&'static str, u64>, name: &str) -> u64 {
        map.iter()
            .filter(|(k, _)| k.rsplit("::").next() == Some(name))
            .map(|(_, v)| *v)
            .sum()
    }

    #[gpui::test]
    fn regions_follow_the_workspace_and_not_the_editor(cx: &mut TestAppContext) {
        let (ws, cx) = open_with_note(cx);
        // the sidebar is shown whatever the machine's saved preference says
        ws.update(cx, |w, _| w.sidebar_open = true);
        draw(cx, &ws, (1360., 900.));
        // the note's arrival fade is over, and so is the first-draw settling
        // (it runs on the real clock: `motion::since`)
        std::thread::sleep(std::time::Duration::from_millis(400));
        draw(cx, &ws, (1360., 900.));
        draw(cx, &ws, (1360., 900.));
        let ed = ws
            .read_with(cx, |w, _| w.editor.clone())
            .expect("a note is open");

        // a caret blink notifies the editor: it renders, the regions replay
        let before = gpui::render_counts::snapshot();
        ed.update(cx, |e, cx| {
            e.caret_visible = !e.caret_visible;
            cx.notify();
        });
        cx.run_until_parked();
        let d = gpui::render_counts::snapshot().since(&before);
        assert!(count(&d.renders, "Editor") >= 1, "{d:?}");
        for region in ["Sidebar", "TopBar", "StatusBar"] {
            assert_eq!(count(&d.renders, region), 0, "{region} on a blink: {d:?}");
        }

        // the Workspace's own notify (a hover, a click) renders them again
        let before = gpui::render_counts::snapshot();
        ws.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        let d = gpui::render_counts::snapshot().since(&before);
        for region in ["Sidebar", "TopBar", "StatusBar"] {
            assert_eq!(
                count(&d.renders, region),
                1,
                "{region} on a Workspace notify: {d:?}"
            );
        }
        assert_eq!(count(&d.renders, "Editor"), 0, "{d:?}");
    }

    /// A hover in the sidebar notifies the sidebar: the folder page behind it, the biggest region
    /// of the window, is replayed (batch 5; it was laid out and painted on every hover frame).
    #[gpui::test]
    fn a_sidebar_hover_leaves_the_folder_page_as_drawn(cx: &mut TestAppContext) {
        let (ws, cx) = open_files(
            cx,
            &(0..12)
                .map(|i| (format!("Area/Note {i}"), format!("# Note {i}\n\nx\n")))
                .collect::<Vec<_>>(),
        );
        ws.update(cx, |w, _| w.sidebar_open = true);
        ws.update_in(cx, |w, window, cx| {
            let id = w
                .entries
                .iter()
                .find(|e| e.title == "Area" && e.meta.folder.is_some())
                .map(|e| e.id.clone())
                .expect("the Area folder");
            w.open_folder(&id, window, cx);
        });
        for _ in 0..2 {
            std::thread::sleep(std::time::Duration::from_millis(400));
            draw(cx, &ws, (1360., 900.));
        }
        assert_eq!(ws.read_with(cx, |w, _| w.view), View::Folder);
        let sidebar = ws
            .read_with(cx, |w, _| w.shell_views.sidebar.clone())
            .expect("the sidebar view");
        let before = gpui::render_counts::snapshot();
        sidebar.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        let d = gpui::render_counts::snapshot().since(&before);
        assert_eq!(count(&d.renders, "Sidebar"), 1, "{d:?}");
        for other in ["FolderView", "TopBar", "StatusBar", "Editor", "Palette"] {
            assert_eq!(count(&d.renders, other), 0, "{other}: {d:?}");
        }
        assert!(count(&d.reused, "FolderView") >= 1, "{d:?}");
        // the Workspace's own notify (a click, a menu) renders it: it follows what it shows
        let before = gpui::render_counts::snapshot();
        ws.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        let d = gpui::render_counts::snapshot().since(&before);
        assert_eq!(count(&d.renders, "FolderView"), 1, "{d:?}");
    }

    /// The phone library is a cached region: a scroll (the list notifies the view that built it)
    /// renders the library and its rows, not the Workspace's other regions.
    #[gpui::test]
    fn a_phone_library_scroll_renders_the_library_only(cx: &mut TestAppContext) {
        let files: Vec<(String, String)> = (0..40)
            .map(|i| (format!("Note {i}"), format!("# Note {i}\n\nx\n")))
            .collect();
        let (ws, cx) = open_files(cx, &files);
        draw(cx, &ws, (390., 844.));
        ws.update(cx, |w, cx| {
            w.view = View::Default;
            w.mobile.drawer = false;
            w.sidebar_open = false;
            w.sidebar_auto_hidden = false;
            cx.notify();
        });
        draw(cx, &ws, (390., 844.));
        draw(cx, &ws, (390., 844.));
        let view = ws
            .read_with(cx, |w, _| w.shell_views.mobile_library.clone())
            .expect("the phone library view");
        let before = gpui::render_counts::snapshot();
        view.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        let d = gpui::render_counts::snapshot().since(&before);
        assert_eq!(count(&d.renders, "MobileLibrary"), 1, "{d:?}");
        // The root renders as the notifying view's ancestor; the other regions replay.
        assert!(count(&d.renders, "Workspace") <= 1, "{d:?}");
        for other in ["Sidebar", "TopBar", "StatusBar", "Editor"] {
            assert_eq!(count(&d.renders, other), 0, "{other}: {d:?}");
        }
    }

    /// `window.refresh()` disables every cached region for the next draw (GPUI sets
    /// `refreshing`, and a cached view's check requires it to be false), so it is not a way to
    /// scroll without rendering the shell: the regions render and the Workspace root renders
    /// anyway. A scroll notifies the editor instead.
    #[gpui::test]
    fn a_window_refresh_rerenders_every_cached_region(cx: &mut TestAppContext) {
        let (ws, cx) = open_with_note(cx);
        ws.update(cx, |w, _| w.sidebar_open = true);
        draw(cx, &ws, (1360., 900.));
        std::thread::sleep(std::time::Duration::from_millis(400));
        draw(cx, &ws, (1360., 900.));
        let before = gpui::render_counts::snapshot();
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
        let d = gpui::render_counts::snapshot().since(&before);
        for region in ["Sidebar", "TopBar", "StatusBar"] {
            assert_eq!(count(&d.renders, region), 1, "{region}: {d:?}");
            assert_eq!(count(&d.reused, region), 0, "{region}: {d:?}");
        }
        assert!(count(&d.renders, "Workspace") >= 1, "{d:?}");
    }

    /// A key in the palette's field renders the palette and nothing else (batch 5): the selection
    /// step and a hover are the same.
    #[gpui::test]
    fn a_palette_keystroke_renders_the_palette_only(cx: &mut TestAppContext) {
        let (ws, cx) = open_with_note(cx);
        ws.update(cx, |w, _| w.sidebar_open = true);
        draw(cx, &ws, (1360., 900.));
        ws.update_in(cx, |w, window, cx| w.open_search(window, cx));
        for _ in 0..2 {
            std::thread::sleep(std::time::Duration::from_millis(400));
            draw(cx, &ws, (1360., 900.));
        }
        let search = ws.read_with(cx, |w, _| w.search.clone());
        let steps: [&dyn Fn(&mut gpui::VisualTestContext); 3] = [
            &|cx| search.update(cx, |s, cx| s.set_text("no", cx)),
            &|cx| ws.update(cx, |w, cx| w.move_search_sel(1, cx)),
            &|cx| {
                ws.update(cx, |w, cx| {
                    w.search_sel = Some(0);
                    w.notify_palette(cx)
                })
            },
        ];
        for (i, step) in steps.iter().enumerate() {
            let before = gpui::render_counts::snapshot();
            step(cx);
            cx.run_until_parked();
            let d = gpui::render_counts::snapshot().since(&before);
            assert_eq!(count(&d.renders, "Palette"), 1, "step {i}: {d:?}");
            for other in ["Sidebar", "TopBar", "StatusBar", "Editor"] {
                assert_eq!(count(&d.renders, other), 0, "{other}, step {i}: {d:?}");
            }
        }
    }

    /// A wheel step over the note renders the editor and nothing else: the page is one element
    /// inside the editor, not a list of views (`docs/plans/note-page-element.md`, phase 1).
    #[gpui::test]
    fn a_page_scroll_renders_the_editor_only(cx: &mut TestAppContext) {
        let text: String = (0..40)
            .map(|i| {
                format!(
                    "Paragraph {i}: cities keep copying the same parking quota from each other and nobody checks the numbers.\n\n"
                )
            })
            .collect();
        let (ws, cx) = open_with_text(cx, &text);
        ws.update(cx, |w, _| w.sidebar_open = true);
        draw(cx, &ws, (1360., 900.));
        draw(cx, &ws, (1360., 900.));
        let before = gpui::render_counts::snapshot();
        cx.simulate_event(gpui::ScrollEvent {
            position: point(px(600.), px(500.)),
            delta: gpui::ScrollDelta::Pixels(point(px(0.), px(-60.))),
            modifiers: gpui::Modifiers::none(),
            touch_phase: gpui::TouchPhase::Moved,
            source: gpui::ScrollSource::Pointer,
        });
        cx.run_until_parked();
        let d = gpui::render_counts::snapshot().since(&before);
        assert!(count(&d.renders, "Editor") >= 1, "{d:?}");
        for region in ["Sidebar", "TopBar", "StatusBar"] {
            assert_eq!(count(&d.renders, region), 0, "{region}: {d:?}");
        }
        // The page stood where the wheel put it, near the top of the note.
        let top = ws.read_with(cx, |w, cx| {
            w.editor.as_ref().expect("the note").read(cx).scroll_top()
        });
        assert!(top.is_some_and(|(ix, y)| ix > 0 || y > 0.), "{top:?}");
    }
}

/// The palette's placeholder is the design's phrase, not the legacy field label (B3-48).
#[gpui::test]
fn the_palette_placeholder_is_the_designs_phrase(cx: &mut TestAppContext) {
    let (ws, cx) = open(cx);
    ws.read_with(cx, |w, cx| {
        assert_eq!(
            w.search.read(cx).placeholder().as_ref(),
            "Search or jump to\u{2026}"
        )
    });
}

/// The note's own commands are offered on a note and nowhere else (B3-49): the Graph, Tensions,
/// Trash and Settings keep the commands that work there.
#[gpui::test]
fn the_palette_offers_note_commands_only_on_a_note(cx: &mut TestAppContext) {
    use crate::delu_palette::Row;
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1360., 900.));
    let titles = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| -> Vec<&'static str> {
        ws.update(cx, |w, cx| {
            w.search.update(cx, |f, cx| f.set_text("", cx));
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
    for t in ["Check me", "Turn block into to-do", "Add link"] {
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
        for t in ["Check me", "Turn block into to-do", "Add link"] {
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

/// B2-23: a `Folder/*` line still hides the notes it does not name, but the folder now ends with
/// "Show all n"; the click reveals them, and a reload hides them again. The count still says 3.
#[gpui::test]
fn a_folder_says_how_many_notes_it_hides(cx: &mut TestAppContext) {
    let (ws, cx) = open_files(
        cx,
        &[
            ("Essays/A".to_owned(), "# A\n\nOne.\n".to_owned()),
            ("Essays/B".to_owned(), "# B\n\nTwo.\n".to_owned()),
            ("Essays/C".to_owned(), "# C\n\nThree.\n".to_owned()),
            (
                ".delu/folder-order".to_owned(),
                "Essays\nEssays/*\nEssays/A.md\n".to_owned(),
            ),
        ],
    );
    let essays = ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .find(|e| e.meta.folder.is_some() && e.title.eq_ignore_ascii_case("Essays"))
            .map(|e| e.id.clone())
            .expect("the folder")
    });
    ws.update(cx, |w, cx| {
        w.sidebar_open = true;
        w.expanded.insert(essays.clone());
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    ws.read_with(cx, |w, _| {
        assert_eq!(w.sidebar_model.counts.get(&essays), Some(&3), "the count");
        let rows = &w.sidebar_model.rows;
        let more = rows
            .iter()
            .find(|r| r.hidden.is_some())
            .expect("a Show all row");
        assert_eq!(more.title.as_ref(), "Show all 2");
        let a = rows
            .iter()
            .position(|r| r.title == "A")
            .expect("A is listed");
        let at = rows
            .iter()
            .position(|r| r.hidden.is_some())
            .expect("the row");
        assert!(at > a, "the row sits at the folder's foot");
        assert!(!rows.iter().any(|r| r.title == "B" || r.title == "C"));
    });
    let b = cx.debug_bounds("dl-show-all").expect("the Show all row");
    cx.simulate_click(b.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    ws.read_with(cx, |w, _| {
        let rows = &w.sidebar_model.rows;
        assert!(rows.iter().all(|r| r.hidden.is_none()), "the row is gone");
        let names: Vec<&str> = rows.iter().map(|r| r.title.as_ref()).collect();
        assert!(names.contains(&"B") && names.contains(&"C"), "{names:?}");
        // A keeps its first place among the children
        let kids: Vec<&str> = rows
            .iter()
            .filter(|r| r.depth == 1)
            .map(|r| r.title.as_ref())
            .collect();
        assert_eq!(kids.first(), Some(&"A"), "{kids:?}");
    });
    // a reload: the window's reveal is gone (nothing is saved), the hiding returns, the count holds
    ws.update(cx, |w, cx| {
        w.show_all_folders.clear();
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    ws.read_with(cx, |w, _| {
        assert!(
            w.sidebar_model.rows.iter().any(|r| r.hidden == Some(2)),
            "hidden again"
        );
        assert_eq!(w.sidebar_model.counts.get(&essays), Some(&3));
    });
}

/// B2-12, B2-62: the 620 measure holds with the Connections panel open, and the panel falls back
/// to the sheet where a column would shrink it. The page spreads its air both sides with the
/// sidebar closed (B2-62).
#[gpui::test]
fn the_page_keeps_its_measure_beside_the_panel(cx: &mut TestAppContext) {
    use crate::delu_mobile::metrics::{MarginShape, current_shape};
    let (ws, cx) = open_with_note(cx);
    // 1440, sidebar closed: the composition is centred, not pinned 98 px from the left
    ws.update(cx, |w, _| w.sidebar_open = false);
    draw(cx, &ws, (1440., 900.));
    let text = cx.debug_bounds("page-text").expect("the text column");
    assert!((f32::from(text.origin.x) - 214.).abs() <= 1., "{text:?}");
    assert!((f32::from(text.size.width) - 620.).abs() <= 1., "{text:?}");
    // the sidebar open: the mockup's 98 px inset returns
    ws.update(cx, |w, _| w.sidebar_open = true);
    draw(cx, &ws, (1440., 900.));
    let text = cx.debug_bounds("page-text").expect("the text column");
    // the page starts after the sidebar, then the mockup's 98 px inset
    let inset = f32::from(text.origin.x) - crate::theme::SIDEBAR_WIDTH;
    assert!((inset - 98.).abs() <= 1., "{text:?}");
    assert!((f32::from(text.size.width) - 620.).abs() <= 1., "{text:?}");
    // the panel opens beside it: the measure does not move, the margin becomes the gutter
    ws.update(cx, |w, cx| {
        w.gx.panel = true;
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    let panel_text = cx.debug_bounds("page-text").expect("the text column");
    assert!(
        (f32::from(panel_text.size.width) - 620.).abs() <= 1.,
        "{panel_text:?}"
    );
    assert_eq!(current_shape(), MarginShape::Gutter);
    assert!(
        cx.debug_bounds("gx-panel-sheet").is_none(),
        "a column at 1440"
    );
    // 1000 with the sidebar pinned: the panel is the sheet, and the measure is what it was without it
    ws.update(cx, |w, cx| {
        w.gx.panel = false;
        cx.notify();
    });
    draw(cx, &ws, (1000., 900.));
    let before = cx.debug_bounds("page-text").expect("the text column");
    ws.update(cx, |w, cx| {
        w.gx.panel = true;
        cx.notify();
    });
    draw(cx, &ws, (1000., 900.));
    let after = cx.debug_bounds("page-text").expect("the text column");
    assert_eq!(
        f32::from(before.size.width),
        f32::from(after.size.width),
        "the panel takes nothing from the measure"
    );
    assert!(
        cx.debug_bounds("gx-panel-sheet").is_some(),
        "the sheet at 1000"
    );
}

/// Motion v2 step 3: the note's room changes once, when the sidebar's move lands. Until then the
/// page keeps the layout it had (the text column is never re-wrapped per frame) and only its paint
/// offset glides; the measure is the same in both rooms. The dev clock steps the move.
#[gpui::test]
fn the_sidebar_glides_the_page_without_relaying_it_out(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    ws.update(cx, |w, _| {
        w.sidebar_open = false;
        w.sidebar_auto_hidden = false;
        w.sidebar_user = false;
    });
    draw(cx, &ws, (1440., 900.));
    let closed = cx.debug_bounds("page-text").expect("the text column");
    assert!(
        (f32::from(closed.size.width) - 620.).abs() <= 1.,
        "{closed:?}"
    );
    // the user's toggle, frozen on its first frame
    eprintln!(
        "switch before toggle: {}",
        crate::design::motion::reflow_animates()
    );
    crate::design::motion::freeze(Some(std::time::Duration::ZERO));
    ws.update_in(cx, |w, window, cx| w.toggle_sidebar_key(window, cx));
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        cx.debug_bounds("page-text"),
        Some(closed),
        "the room has not changed on the first frame"
    );
    // mid-move (75 ms of the 300 ms spring): the measure is unchanged and the page has glided
    // toward the room by exactly the paint offset, so the layout was not run again
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(75)));
    draw(cx, &ws, (1440., 900.));
    let mid = cx.debug_bounds("page-text").expect("the text column");
    assert_eq!(mid.size, closed.size, "the measure never changes");
    let mid_slide = crate::delu_mobile::metrics::slide();
    assert!(
        mid_slide > 60. && mid_slide < 200.,
        "the page glides right: {mid_slide}"
    );
    assert!(
        (mid.origin.x - (closed.origin.x + px(mid_slide))).abs() <= px(1.),
        "the movement is the paint offset, not a relayout: {closed:?} -> {mid:?} at {mid_slide}"
    );
    assert_eq!(mid.origin.y, closed.origin.y);
    // it lands: one relayout, the offset is gone, and the measure is unchanged
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(400)));
    draw(cx, &ws, (1440., 900.));
    assert_eq!(crate::delu_mobile::metrics::slide(), 0.);
    let open = cx.debug_bounds("page-text").expect("the text column");
    assert!((f32::from(open.size.width) - 620.).abs() <= 1., "{open:?}");
    assert!(
        open.origin.x > closed.origin.x + px(100.),
        "the room moved the page right, not its wrap: {closed:?} -> {open:?}"
    );
    // and it is where the glide had already put it, within the one settle's own correction
    assert!(
        (open.origin.x - (closed.origin.x + px(124.))).abs() <= px(12.),
        "the settle is the glide's end: {closed:?} -> {open:?}"
    );
    crate::design::motion::freeze(None);
}

/// A second ⌘\\ during the move turns the room around from where it is; the page never jumps to
/// either end, and the room ends where the second toggle asked.
#[gpui::test]
fn a_second_sidebar_toggle_turns_the_room_around(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    ws.update(cx, |w, _| {
        w.sidebar_open = false;
        w.sidebar_auto_hidden = false;
        w.sidebar_user = false;
    });
    draw(cx, &ws, (1440., 900.));
    let closed = cx.debug_bounds("page-text").expect("the text column");
    crate::design::motion::freeze(Some(std::time::Duration::ZERO));
    ws.update_in(cx, |w, window, cx| w.toggle_sidebar_key(window, cx));
    draw(cx, &ws, (1440., 900.));
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(120)));
    draw(cx, &ws, (1440., 900.));
    let mid = crate::delu_mobile::metrics::slide();
    assert!(mid > 0., "on its way in: {mid}");
    // ⌘\\ again, mid-flight
    crate::design::motion::freeze(Some(std::time::Duration::ZERO));
    ws.update_in(cx, |w, window, cx| w.toggle_sidebar_key(window, cx));
    draw(cx, &ws, (1440., 900.));
    let turned = crate::delu_mobile::metrics::slide();
    assert!(
        turned > 0. && turned <= mid + 0.5,
        "it turns, it does not restart: {mid} -> {turned}"
    );
    assert_eq!(
        cx.debug_bounds("page-text").map(|b| b.size),
        Some(closed.size),
        "the measure is the same through the turn"
    );
    // it comes back to the closed room and stops
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(500)));
    draw(cx, &ws, (1440., 900.));
    assert_eq!(crate::delu_mobile::metrics::slide(), 0.);
    assert!(!ws.read_with(cx, |w, _| w.sidebar_open));
    assert_eq!(cx.debug_bounds("page-text"), Some(closed));
    crate::design::motion::freeze(None);
}

/// The owner's flicker: mid-open or mid-close the margin cards were drawn over the body text, and
/// on the landing frame the page sat a half-room off until a later notify. Frame by frame at
/// 1440×900: every card stays right of the text column, the text's left edge only moves one way,
/// and the landing frame is already the rest layout; the bar's title and the status bar's path
/// glide with the room and land with it, in both directions.
#[gpui::test]
fn the_sidebar_move_keeps_every_element_in_step(cx: &mut TestAppContext) {
    #[derive(Clone, Debug)]
    struct Snapshot {
        text: gpui::Bounds<gpui::Pixels>,
        title: gpui::Bounds<gpui::Pixels>,
        /// The folder word, when the fold plan shows it.
        crumb: Option<gpui::Bounds<gpui::Pixels>>,
        /// The reader status group (the words the crumb must never print over).
        status: gpui::Bounds<gpui::Pixels>,
        path: gpui::Bounds<gpui::Pixels>,
        cards: Vec<gpui::Bounds<gpui::Pixels>>,
    }
    let text = include_str!(
        "../../../../platforms/web/delu-library/Essays/Stop making cities build parking.md"
    );
    let (ws, cx) = open_with_text(cx, text);
    let mut prefs = crate::settings::prefs();
    prefs.reader.provider = crate::delu_settings::Provider::Mock;
    crate::settings::set_prefs_for_test(prefs);
    draw(cx, &ws, (1440., 900.));
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    for _ in 0..60 {
        cx.run_until_parked();
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(2));
    }
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    let cards: Vec<String> = ws.read_with(cx, |w, _| {
        w.reader
            .cards
            .iter()
            .map(|c| format!("mn-card-{}", c.id))
            .collect()
    });
    assert!(
        cards.len() >= 2,
        "a margin note to follow the text: {cards:?}"
    );
    // older than the arrival drift (D3): the move must not be confused with an entrance
    ws.update(cx, |w, _| {
        for c in &mut w.reader.cards {
            c.at -= 10_000;
        }
    });
    ws.update(cx, |w, _| {
        w.sidebar_open = false;
        w.sidebar_auto_hidden = false;
        w.sidebar_user = true;
    });
    draw(cx, &ws, (1440., 900.));
    let closed_rest = {
        let (t, title, crumb, status, path) = cx.update(|window, _| {
            (
                window.debug_bounds("page-text").expect("the text column"),
                window.debug_bounds("top-bar-title").expect("the title"),
                window.debug_bounds("top-bar-crumb"),
                window
                    .debug_bounds("reader-status")
                    .expect("the reader status"),
                window.debug_bounds("status-path").expect("the status path"),
            )
        });
        Snapshot {
            text: t,
            title,
            crumb,
            status,
            path,
            cards: Vec::new(),
        }
    };
    let one = |cx: &mut VisualTestContext| -> Snapshot {
        cx.update(|window, cx| {
            ws.update(cx, |_, cx| cx.notify());
            window.draw(cx).clear(cx);
        });
        cx.update(|window, _| {
            let get = |name: &str| {
                window
                    .debug_bounds(name)
                    .unwrap_or_else(|| panic!("{name} is drawn"))
            };
            Snapshot {
                text: get("page-text"),
                title: get("top-bar-title"),
                crumb: window.debug_bounds("top-bar-crumb"),
                status: get("reader-status"),
                path: get("status-path"),
                cards: cards.iter().map(|id| get(id)).collect(),
            }
        })
    };
    let in_step = |s: &Snapshot, what: &str| {
        // Web QA 63: the moving leading cluster must never print over the reader status.
        assert!(
            s.title.right() <= s.status.left(),
            "{what}: the title is over the status: title {:?}, status {:?}",
            s.title,
            s.status
        );
        if let Some(crumb) = s.crumb {
            assert!(
                crumb.right() <= s.status.left(),
                "{what}: the folder is over the status: {crumb:?}, status {:?}",
                s.status
            );
        }
        for (i, card) in s.cards.iter().enumerate() {
            assert!(
                card.left() >= s.text.right() - px(0.5),
                "{what}: card {i} is over the text: card {card:?}, text {:?}",
                s.text
            );
        }
        assert_eq!(s.cards.len(), cards.len(), "{what}: every card is drawn");
        // the cards and the text are one sheet: their distance never changes through the move
        let first = s.cards[0].left() - s.text.left();
        for (i, card) in s.cards.iter().enumerate() {
            assert!(
                (card.left() - s.text.left() - first).abs() <= px(1.),
                "{what}: card {i} left the text ({:?} vs {first:?})",
                card.left() - s.text.left()
            );
        }
    };
    // Opening: one frame at each step of the 300 ms move, then the landing.
    crate::design::motion::freeze(Some(std::time::Duration::ZERO));
    ws.update_in(cx, |w, window, cx| w.toggle_sidebar_key(window, cx));
    let mut frames = vec![one(cx)];
    assert_eq!(
        frames[0].text, closed_rest.text,
        "the first frame has not moved the page"
    );
    assert_eq!(
        frames[0].title.left(),
        closed_rest.title.left(),
        "nor the title"
    );
    assert_eq!(
        frames[0].path.left(),
        closed_rest.path.left(),
        "nor the status bar"
    );
    in_step(&frames[0], "open 0");
    for ms in (16..=320).step_by(16) {
        crate::design::motion::freeze(Some(std::time::Duration::from_millis(ms)));
        let now = one(cx);
        in_step(&now, &format!("open {ms}"));
        assert!(
            now.text.left() >= frames.last().expect("a frame").text.left() - px(0.01),
            "the text column went back at {ms} ms: {:?}",
            now.text
        );
        assert!(
            now.title.left() >= frames.last().expect("a frame").title.left() - px(0.01),
            "the title went back at {ms} ms: {:?}",
            now.title
        );
        assert!(
            now.path.left() >= frames.last().expect("a frame").path.left() - px(0.01),
            "the status path went back at {ms} ms: {:?}",
            now.path
        );
        frames.push(now);
    }
    crate::design::motion::freeze(None);
    draw(cx, &ws, (1440., 900.));
    let open_rest = one(cx);
    let landed = frames.last().expect("the last frame");
    for (name, at, rest) in [
        ("the text column", landed.text, open_rest.text),
        ("the title", landed.title, open_rest.title),
        ("the status path", landed.path, open_rest.path),
    ] {
        assert!(
            (at.left() - rest.left()).abs() <= px(1.),
            "{name} landed a jump away: {at:?} vs {rest:?}"
        );
    }
    assert!(
        open_rest.text.left() > closed_rest.text.left() + px(100.),
        "the room moved the page right: {:?} -> {:?}",
        closed_rest.text,
        open_rest.text
    );
    // Closing: the same, backwards.
    crate::design::motion::freeze(Some(std::time::Duration::ZERO));
    ws.update_in(cx, |w, window, cx| w.toggle_sidebar_key(window, cx));
    let mut frames = vec![one(cx)];
    assert_eq!(
        frames[0].text.left(),
        open_rest.text.left(),
        "the first frame has not moved"
    );
    for ms in (16..=320).step_by(16) {
        crate::design::motion::freeze(Some(std::time::Duration::from_millis(ms)));
        let now = one(cx);
        in_step(&now, &format!("close {ms}"));
        assert!(
            now.text.left() <= frames.last().expect("a frame").text.left() + px(0.01),
            "the text column went back at {ms} ms: {:?}",
            now.text
        );
        assert!(
            now.title.left() <= frames.last().expect("a frame").title.left() + px(0.01),
            "the title went back at {ms} ms: {:?}",
            now.title
        );
        assert!(
            now.path.left() <= frames.last().expect("a frame").path.left() + px(0.01),
            "the status path went back at {ms} ms: {:?}",
            now.path
        );
        frames.push(now);
    }
    crate::design::motion::freeze(None);
    draw(cx, &ws, (1440., 900.));
    let closed_again = one(cx);
    let landed = frames.last().expect("the last frame");
    for (name, at, rest) in [
        ("the text column", landed.text, closed_again.text),
        ("the title", landed.title, closed_again.title),
        ("the status path", landed.path, closed_again.path),
    ] {
        assert!(
            (at.left() - rest.left()).abs() <= px(1.),
            "{name} landed a jump away: {at:?} vs {rest:?}"
        );
    }
    assert!(
        (closed_again.text.left() - closed_rest.text.left()).abs() <= px(0.5),
        "closed is closed: {:?} vs {:?}",
        closed_again.text,
        closed_rest.text
    );
}

/// Web QA 63: during the desktop sidebar's opening the breadcrumb moved right of its place and
/// printed over the reader status ("Delu · read to ¶N · N notes"). The bar's leading cluster takes
/// its travel back as a right margin, so the crumb ends where the status starts. Frame by frame at
/// one width, both directions: the crumb row (folder, chevron and title), its words and the status
/// never share a pixel.
fn crumb_frames_keep_clear_of_the_status(cx: &mut TestAppContext, width: f32) {
    let text = include_str!(
        "../../../../platforms/web/delu-library/Essays/Stop making cities build parking.md"
    );
    let (ws, cx) = open_files(
        cx,
        &[(
            "Essays/Stop making cities build parking".to_owned(),
            text.to_owned(),
        )],
    );
    // the first entry of a library with a folder can be the folder's own page; open the note
    ws.update_in(cx, |w, window, cx| {
        let id = w
            .entries
            .iter()
            .find(|e| e.meta.rel.ends_with("/Stop making cities build parking.md"))
            .map(|e| e.id.clone())
            .expect("the note is listed");
        w.open(&id, window, cx);
    });
    cx.run_until_parked();
    let mut prefs = crate::settings::prefs();
    prefs.reader.provider = crate::delu_settings::Provider::Mock;
    crate::settings::set_prefs_for_test(prefs);
    let at = (width, 900.);
    draw(cx, &ws, at);
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    for _ in 0..60 {
        cx.run_until_parked();
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(2));
    }
    cx.run_until_parked();
    ws.update(cx, |w, _| {
        w.sidebar_open = false;
        w.sidebar_auto_hidden = false;
        w.sidebar_user = true;
    });
    draw(cx, &ws, at);
    struct BarFrame {
        bar: Option<gpui::Bounds<gpui::Pixels>>,
        row: Option<gpui::Bounds<gpui::Pixels>>,
        folder: Option<gpui::Bounds<gpui::Pixels>>,
        title: Option<gpui::Bounds<gpui::Pixels>>,
        status: Option<gpui::Bounds<gpui::Pixels>>,
    }
    let one = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            ws.update(cx, |_, cx| cx.notify());
            window.draw(cx).clear(cx);
        });
        cx.update(|window, _| {
            let get = |name: &str| window.debug_bounds(name);
            BarFrame {
                bar: get("top-bar"),
                row: get("top-bar-crumb-row"),
                folder: get("top-bar-crumb"),
                title: get("top-bar-title"),
                status: get("reader-status"),
            }
        })
    };
    let check = |f: &BarFrame, what: &str| {
        let (Some(row), Some(title), Some(status)) = (f.row, f.title, f.status) else {
            panic!(
                "{width} {what}: the bar's boxes are not all drawn: bar {:?}, crumb row {:?}, \
                 folder {:?}, title {:?}, status {:?}",
                f.bar, f.row, f.folder, f.title, f.status
            );
        };
        assert!(
            row.right() <= status.left(),
            "{width} {what}: the crumb is over the status: {row:?} vs {status:?}"
        );
        assert!(
            title.right() <= status.left(),
            "{width} {what}: the title is over the status: {title:?} vs {status:?}"
        );
        if let Some(folder) = f.folder {
            assert!(
                folder.right() <= status.left(),
                "{width} {what}: the folder is over the status: {folder:?} vs {status:?}"
            );
        }
    };
    check(&one(cx), "closed rest");
    crate::design::motion::freeze(Some(std::time::Duration::ZERO));
    ws.update_in(cx, |w, window, cx| w.toggle_sidebar_key(window, cx));
    for ms in (0..=304).step_by(16) {
        crate::design::motion::freeze(Some(std::time::Duration::from_millis(ms)));
        check(&one(cx), &format!("open {ms}"));
    }
    crate::design::motion::freeze(None);
    draw(cx, &ws, at);
    check(&one(cx), "open rest");
    crate::design::motion::freeze(Some(std::time::Duration::ZERO));
    ws.update_in(cx, |w, window, cx| w.toggle_sidebar_key(window, cx));
    for ms in (0..=304).step_by(16) {
        crate::design::motion::freeze(Some(std::time::Duration::from_millis(ms)));
        check(&one(cx), &format!("close {ms}"));
    }
    crate::design::motion::freeze(None);
    draw(cx, &ws, at);
    check(&one(cx), "closed again");
}

/// Web QA 63 at both desktop widths QA used (1440 and 1000): the breadcrumb and the reader status
/// keep their own pixels on every frame of the sidebar's opening and closing.
#[gpui::test]
fn the_crumb_never_prints_over_the_status_on_any_frame(cx: &mut TestAppContext) {
    for width in [1440., 1000.] {
        crumb_frames_keep_clear_of_the_status(cx, width);
    }
}

/// The bar's leading controls glide by the pane's own edge (the whole room, not the half a
/// centred page glides): the toggle never moves — it is one box at the design's inset, handed
/// between the bar and the sidebar's header — and the pair, the crumb and the title land exactly
/// where they already are, so nothing jumps on the landing frame.
#[gpui::test]
fn the_bar_glides_with_the_pane_and_hands_the_toggle_over_in_place(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    ws.update(cx, |w, _| {
        w.sidebar_open = false;
        w.sidebar_auto_hidden = false;
        w.sidebar_user = false;
    });
    draw(cx, &ws, (1440., 900.));
    let one = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            ws.update(cx, |_, cx| cx.notify());
            window.draw(cx).clear(cx);
        });
        let toggle = cx.update(|window, _| window.debug_bounds("sidebar-toggle"));
        let title = cx.update(|window, _| window.debug_bounds("top-bar-title"));
        (toggle.expect("the toggle"), title.expect("the title"))
    };
    let (closed_toggle, closed_title) = one(cx);
    // Opening: the toggle stays at its one box; the title glides right, and the landing is no step.
    crate::design::motion::freeze(Some(std::time::Duration::ZERO));
    ws.update_in(cx, |w, window, cx| w.toggle_sidebar_key(window, cx));
    let (a_toggle, a_title) = one(cx);
    assert_eq!(
        a_title, closed_title,
        "the bar has not moved on the first frame"
    );
    assert_eq!(a_toggle, closed_toggle, "nor has the toggle");
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(75)));
    let (mid_toggle, mid_title) = one(cx);
    assert_eq!(
        mid_title.size, closed_title.size,
        "the title does not re-wrap"
    );
    assert!(
        mid_title.left() > closed_title.left() + px(20.),
        "the title glides with the room: {closed_title:?} -> {mid_title:?}"
    );
    assert_eq!(mid_toggle, closed_toggle, "the toggle stands still");
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(299)));
    let (_, almost) = one(cx);
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(320)));
    let (open_toggle, open_title) = one(cx);
    assert!(
        (almost.left() - open_title.left()).abs() <= px(1.),
        "the title lands where it already was: {almost:?} -> {open_title:?}"
    );
    assert!(
        (open_toggle.left() - closed_toggle.left()).abs() <= px(1.),
        "the toggle is handed over at the same pixel: {closed_toggle:?} -> {open_toggle:?}"
    );
    assert_eq!(crate::delu_mobile::metrics::slide(), 0.);
    // Closing: the same, the other way.
    crate::design::motion::freeze(Some(std::time::Duration::ZERO));
    ws.update_in(cx, |w, window, cx| w.toggle_sidebar_key(window, cx));
    let (_, c_first) = one(cx);
    assert_eq!(
        c_first.left(),
        open_title.left(),
        "the bar has not moved on the first frame"
    );
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(299)));
    let (c_toggle, almost) = one(cx);
    assert!(
        (c_toggle.left() - closed_toggle.left()).abs() <= px(1.),
        "the toggle stands still through the close: {closed_toggle:?} -> {c_toggle:?}"
    );
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(320)));
    let (back_toggle, back_title) = one(cx);
    assert!(
        (almost.left() - back_title.left()).abs() <= px(1.),
        "the title lands where it already was: {almost:?} -> {back_title:?}"
    );
    assert!(
        (back_toggle.left() - closed_toggle.left()).abs() <= px(1.),
        "the toggle keeps its box: {closed_toggle:?} -> {back_toggle:?}"
    );
    assert!(
        (back_title.left() - closed_title.left()).abs() <= px(1.),
        "closed is where it started: {closed_title:?} -> {back_title:?}"
    );
    crate::design::motion::freeze(None);
}

/// One frame of the sidebar's move, from what the window painted: the panel (its background is
/// the panel's own box), the page's paper, the bar's leading items and the page's content.
#[derive(Clone, Debug)]
struct SideMoveFrame {
    panel: Option<gpui::Bounds<gpui::Pixels>>,
    page: Option<gpui::Bounds<gpui::Pixels>>,
    /// The bar's controls and the page's content, by selector (the toggle has its own field).
    /// The flag says the item sits in the top bar, where the traffic lights are.
    items: Vec<(&'static str, gpui::Bounds<gpui::Pixels>, bool)>,
    toggle: Option<gpui::Bounds<gpui::Pixels>>,
    /// The bar's title, for the landing check.
    title: Option<gpui::Bounds<gpui::Pixels>>,
    p: f32,
    sb_w: f32,
    beside: bool,
    moving: bool,
}

/// The owner's native close (6 Dec 2026): the sidebar's grey room stayed at full width while its
/// contents slid off and were clipped, the page's title and table printed on that grey, and the
/// page's bar (the pair and the title) slid into the traffic lights. Frame by frame at 1440 and
/// 1000, on the Today page and on a note, opening and closing in 16 ms steps:
/// - the panel's painted right edge is the drawer's edge: it moves with the move's progress, and
///   the panel's background is that box (not a surface left behind);
/// - the page's paper starts at or left of that edge and ends at the window's right (the freed
///   room is paper, never the window's grey);
/// - no item of the bar or the page paints left of the panel's edge, and every one of them stays
///   at or right of the traffic lights' inset, at rest collapsed too;
/// - the toggle sits at the lights' inset on every frame;
/// - the bar's title lands where it already painted: no step on the landing frame.
#[gpui::test]
fn the_sidebar_panel_and_the_page_move_as_one_surface(cx: &mut TestAppContext) {
    for width in [1440., 1000.] {
        for quick in [true, false] {
            sidebar_frames_keep_their_edge(cx, width, quick);
        }
    }
}

/// [`the_sidebar_panel_and_the_page_move_as_one_surface`] at one width: the Today page (`quick`)
/// or a note, the sidebar open then closed then opened, the dev clock stepped 16 ms at a time.
fn sidebar_frames_keep_their_edge(cx: &mut TestAppContext, width: f32, quick: bool) {
    let (ws, cx) = open_with_two_notes(cx);
    ws.update(cx, |w, cx| {
        w.sidebar_open = true;
        w.sidebar_auto_hidden = false;
        w.sidebar_user = true;
        if quick {
            w.show_view(View::List(crate::delu_shell::Quick::Today), cx);
        }
    });
    cx.run_until_parked();
    draw(cx, &ws, (width, 900.));
    let at = (width, 900.);
    // (selector, in the bar where the traffic lights are)
    let selectors: &[(&'static str, bool)] = if quick {
        &[
            ("quick-heading", false),
            ("quick-cols", false),
            ("page-title", true),
            ("nav-back", true),
            ("nav-fwd", true),
        ]
    } else {
        &[
            ("page-text", false),
            ("top-bar-title", true),
            ("top-bar-crumb-row", true),
            ("reader-status", true),
            ("nav-back", true),
            ("nav-fwd", true),
        ]
    };
    let title_selector = if quick { "page-title" } else { "top-bar-title" };
    let one = |cx: &mut VisualTestContext| -> SideMoveFrame {
        cx.update(|window, cx| {
            ws.update(cx, |_, cx| cx.notify());
            window.draw(cx).clear(cx);
        });
        let (p, sb_w, beside, moving) = (
            crate::delu_mobile::metrics::sidebar_p(),
            crate::delu_mobile::metrics::sidebar_w(),
            crate::delu_mobile::metrics::beside(),
            crate::delu_mobile::metrics::sidebar_moving(),
        );
        let get = |cx: &mut VisualTestContext, name: &str| {
            cx.update(|window, _| window.debug_bounds(name))
        };
        let items = selectors
            .iter()
            .filter_map(|(name, bar)| get(cx, name).map(|b| (*name, b, *bar)))
            .collect();
        SideMoveFrame {
            panel: get(cx, "sidebar-panel"),
            page: get(cx, "page"),
            items,
            toggle: get(cx, "sidebar-toggle"),
            title: get(cx, title_selector),
            p,
            sb_w,
            beside,
            moving,
        }
    };
    let label = |what: &str| format!("{width} {what} ({})", if quick { "Today" } else { "note" });
    let check = |f: &SideMoveFrame, what: &str| {
        let inset = crate::design::chrome::leading_inset();
        if let Some(panel) = f.panel {
            assert!(
                (f32::from(panel.size.width) - f.sb_w).abs() <= 1.5,
                "{}: the panel is not its width: {panel:?} vs {}",
                label(what),
                f.sb_w
            );
            // The drawer's edge: the panel's own background moves with the move's progress.
            let edge = if f.beside {
                f.sb_w * (1. - f.p)
            } else {
                f.sb_w * f.p
            };
            assert!(
                (f32::from(panel.right()) - edge).abs() <= 1.5,
                "{}: the panel's background is not the drawer's edge: {panel:?} against {edge:.1} (p {:.3}, beside {})",
                label(what),
                f.p,
                f.beside
            );
        }
        let page = f
            .page
            .unwrap_or_else(|| panic!("{}: the page", label(what)));
        assert!(
            (f32::from(page.right()) - width).abs() <= 1.5,
            "{}: the page ends at {page:?}, the window at {width}",
            label(what)
        );
        if let Some(panel) = f.panel {
            assert!(
                page.left() <= panel.right() + px(1.),
                "{}: the window's grey shows between the panel and the page: panel {panel:?}, page {page:?}",
                label(what)
            );
        }
        for (name, b, bar) in &f.items {
            if *bar {
                assert!(
                    f32::from(b.left()) >= inset - 0.5,
                    "{}: {name} is in the traffic lights: {b:?}, inset {inset}",
                    label(what)
                );
            }
            if let Some(panel) = f.panel {
                assert!(
                    b.left() >= panel.right() - px(0.5),
                    "{}: {name} paints over the sidebar: {b:?}, panel {panel:?}",
                    label(what)
                );
            }
        }
        if let Some(toggle) = f.toggle {
            assert!(
                (f32::from(toggle.left()) - inset).abs() <= 1.,
                "{}: the toggle left the lights' inset: {toggle:?} vs {inset}",
                label(what)
            );
        }
    };
    let walk = |cx: &mut VisualTestContext, what: &str, out: bool| {
        let mut frames: Vec<SideMoveFrame> = Vec::new();
        for ms in (0..=304).step_by(16) {
            crate::design::motion::freeze(Some(std::time::Duration::from_millis(ms)));
            let f = one(cx);
            check(&f, &format!("{what} {ms}"));
            if let Some(now) = f.title
                && let Some(before) = frames.last().and_then(|last| last.title)
            {
                if out {
                    assert!(
                        now.left() <= before.left() + px(0.01),
                        "{}: the title went back at {ms} ms: {before:?} -> {now:?}",
                        label(what)
                    );
                } else {
                    assert!(
                        now.left() >= before.left() - px(0.01),
                        "{}: the title went back at {ms} ms: {before:?} -> {now:?}",
                        label(what)
                    );
                }
            }
            frames.push(f);
        }
        frames
    };
    // At rest, open: the panel is the sidebar, the page starts at its edge.
    let open_rest = one(cx);
    check(&open_rest, "open rest");
    assert!(
        open_rest.panel.is_some(),
        "the open sidebar is drawn: {:?}",
        open_rest.panel
    );
    // Closing, then the landing.
    crate::design::motion::freeze(Some(std::time::Duration::ZERO));
    ws.update_in(cx, |w, window, cx| w.toggle_sidebar_key(window, cx));
    let closing = walk(cx, "close", true);
    crate::design::motion::freeze(None);
    draw(cx, &ws, at);
    let closed_rest = one(cx);
    check(&closed_rest, "closed rest");
    assert_eq!(closed_rest.panel, None, "the sidebar is gone at rest");
    assert_eq!(
        closing[0].title,
        open_rest.title,
        "{}: the close moved the bar on its first frame",
        label("close 0")
    );
    let landed = closing
        .iter()
        .rev()
        .find(|f| f.moving)
        .expect("a moving frame");
    assert!(
        (landed.title.unwrap().left() - closed_rest.title.unwrap().left()).abs() <= px(1.),
        "{}: the bar's title stepped on the landing frame: {:?} -> {:?}",
        label("close"),
        landed.title,
        closed_rest.title
    );
    // Opening: the same, backwards, from where the close landed.
    crate::design::motion::freeze(Some(std::time::Duration::ZERO));
    ws.update_in(cx, |w, window, cx| w.toggle_sidebar_key(window, cx));
    let opening = walk(cx, "open", false);
    crate::design::motion::freeze(None);
    draw(cx, &ws, at);
    let open_again = one(cx);
    check(&open_again, "open rest again");
    assert_eq!(
        opening[0].title,
        closed_rest.title,
        "{}: the open moved the bar on its first frame",
        label("open 0")
    );
    let landed = opening
        .iter()
        .rev()
        .find(|f| f.moving)
        .expect("a moving frame");
    assert!(
        (landed.title.unwrap().left() - open_again.title.unwrap().left()).abs() <= px(1.),
        "{}: the bar's title stepped on the landing frame: {:?} -> {:?}",
        label("open"),
        landed.title,
        open_again.title
    );
    assert_eq!(
        open_again.title,
        open_rest.title,
        "{}: opened is where it started",
        label("open")
    );
    assert_eq!(
        open_again.panel.map(|p| p.size),
        open_rest.panel.map(|p| p.size),
        "{}: the panel is back at its place and size",
        label("open")
    );
}

/// The owner's phone complaint: the drawer bounced in. It now flows: no overshoot in either
/// direction at any level (the settle is critically damped), a plain end at Off, and the liquid
/// edge is drawn while it moves and gone at rest. The drawer's offset follows the same number, so
/// this is the offset too.
#[gpui::test]
fn the_phone_drawer_flows_without_overshoot_at_every_level(cx: &mut TestAppContext) {
    use crate::design::motion::{self, Level};
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (768., 1000.));
    let one = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            ws.update(cx, |_, cx| cx.notify());
            window.draw(cx).clear(cx);
        });
    };
    let p_now = |cx: &mut VisualTestContext| ws.read_with(cx, |w, _| w.mobile.drawer_flow.p());
    let edge = |cx: &mut VisualTestContext| {
        cx.update(|window, _| window.debug_bounds("drawer-edge").is_some())
    };
    for level in [Level::Playful, Level::Gentle, Level::Off] {
        ws.update(cx, |w, _| {
            w.mobile.drawer = false;
            w.mobile.drawer_flow = w.mobile.drawer_flow.forced_level(level);
            w.mobile.drawer_flow.snap(false);
        });
        draw(cx, &ws, (768., 1000.));
        // Opening: tapped, so it flows in by itself.
        motion::freeze(Some(std::time::Duration::ZERO));
        ws.update_in(cx, |w, window, cx| w.toggle_sidebar_key(window, cx));
        assert!(ws.read_with(cx, |w, _| w.mobile.drawer), "{level:?}: open");
        let mut last = 0.;
        let mut bowed = false;
        for ms in (0..=400).step_by(16) {
            motion::freeze(Some(std::time::Duration::from_millis(ms)));
            one(cx);
            let p = p_now(cx);
            assert!(
                (0. ..=1.).contains(&p),
                "{level:?} opened past its ends at {ms} ms: {p}"
            );
            assert!(
                p >= last - 1e-4,
                "{level:?} bounced at {ms} ms: {last} -> {p}"
            );
            last = p;
            bowed |= edge(cx);
        }
        assert_eq!(last, 1., "{level:?}: it lands open");
        if level == Level::Off {
            assert!(!bowed, "Off draws no edge");
        } else {
            assert!(bowed, "{level:?}: the edge bows while it moves");
        }
        assert!(!edge(cx), "{level:?}: straight at rest");
        // Closing: the same flow out, and it is gone at 0.
        motion::freeze(Some(std::time::Duration::ZERO));
        ws.update(cx, |w, cx| {
            w.mobile.drawer = false;
            cx.notify()
        });
        let mut last = 1.;
        let mut bowed = false;
        for ms in (0..=320).step_by(16) {
            motion::freeze(Some(std::time::Duration::from_millis(ms)));
            one(cx);
            let p = p_now(cx);
            assert!(
                (0. ..=1.).contains(&p),
                "{level:?} closed past its ends at {ms} ms: {p}"
            );
            assert!(
                p <= last + 1e-4,
                "{level:?} bounced out at {ms} ms: {last} -> {p}"
            );
            last = p;
            bowed |= edge(cx);
        }
        assert_eq!(last, 0., "{level:?}: it lands shut");
        if level == Level::Off {
            assert!(!bowed, "Off draws no edge");
        } else {
            assert!(bowed, "{level:?}: the edge bows on the way out");
        }
        assert!(
            !cx.update(|window, _| window.debug_bounds("drawer-scrim").is_some()),
            "{level:?}: nothing of the drawer is left at rest"
        );
    }
    motion::freeze(None);
}

/// The liquid edge's budget: one path (the fill and its 1 px rule) per moving frame, nothing at
/// rest. The frame ring's scene counts are the probe: the same frame with the drawer's edge adds
/// two paths, not a path per row. `perf-hud` (as the frame-ring test above) brings the ring.
#[cfg(feature = "perf-hud")]
#[gpui::test]
fn the_drawer_edge_costs_two_paths_a_frame_and_none_at_rest(cx: &mut TestAppContext) {
    use crate::design::motion;
    use gpui::render_counts::{FrameSample, copy_frames, set_frame_recording};
    // the frame ring is one global ring: the HUD tests take turns with it
    let _hud = crate::perf_hud::test_lock();
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (768., 1000.));
    let sample = |cx: &mut VisualTestContext| -> (usize, FrameSample) {
        draw(cx, &ws, (768., 1000.));
        cx.update(|window, _| window.present_if_needed());
        let mut frames = [FrameSample::default(); gpui::render_counts::FRAME_SAMPLES];
        let n = copy_frames(&mut frames);
        (n, frames[..n].last().copied().expect("a presented frame"))
    };
    set_frame_recording(true);
    motion::freeze(Some(std::time::Duration::ZERO));
    ws.update_in(cx, |w, window, cx| w.toggle_sidebar_key(window, cx));
    motion::freeze(Some(std::time::Duration::from_millis(600)));
    let (n_rest, rest) = sample(cx);
    assert!(
        cx.update(|window, _| window.debug_bounds("drawer-edge").is_none()),
        "straight at rest"
    );
    // closing: a frame 16 ms in, the edge bowed, the drawer 10 % out (its rows still drawn)
    motion::freeze(Some(std::time::Duration::ZERO));
    ws.update(cx, |w, cx| {
        w.mobile.drawer = false;
        cx.notify()
    });
    motion::freeze(Some(std::time::Duration::from_millis(16)));
    let (n_moving, moving) = sample(cx);
    assert!(
        cx.update(|window, _| window.debug_bounds("drawer-edge").is_some()),
        "the edge is drawn mid-move"
    );
    eprintln!(
        "drawer edge: frames {n_rest}/{n_moving}, paths {} -> {}, quads {} -> {}, \
         paint {} -> {} ns",
        rest.scene.paths,
        moving.scene.paths,
        rest.scene.quads,
        moving.scene.quads,
        rest.paint_ns,
        moving.paint_ns
    );
    let extra = moving.scene.paths.saturating_sub(rest.scene.paths);
    assert!(
        (1..=4).contains(&extra),
        "the edge is one path and its rule, not a path per row: {} -> {} (quads {} -> {})",
        rest.scene.paths,
        moving.scene.paths,
        rest.scene.quads,
        moving.scene.quads
    );
    set_frame_recording(false);
    motion::freeze(None);
}

/// QA 52 F4: Esc closes the phone's Connections sheet, the top layer, before it clears the note's
/// block selection underneath.
#[gpui::test]
fn escape_closes_the_phone_connections_sheet(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (390., 844.));
    ws.update(cx, |w, cx| {
        w.gx.panel = true;
        w.reader.selected = Some("qa-52-block".into());
        cx.notify();
    });
    draw(cx, &ws, (390., 844.));
    assert!(
        cx.debug_bounds("gx-panel-sheet").is_some(),
        "the sheet at 390"
    );
    cx.simulate_keystrokes("escape");
    draw(cx, &ws, (390., 844.));
    assert!(
        cx.debug_bounds("gx-panel-sheet").is_none(),
        "Esc closed the sheet"
    );
    ws.read_with(cx, |w, _| {
        assert!(
            w.reader.selected.is_some(),
            "the selection underneath is the next layer, not this one"
        )
    });
    cx.simulate_keystrokes("escape");
    draw(cx, &ws, (390., 844.));
    ws.read_with(cx, |w, _| {
        assert!(w.reader.selected.is_none(), "then the selection clears")
    });
}

/// QA 54 F: Esc closes the Connections panel at 1440 too, where it takes the margin's place,
/// as the top layer before the note's block selection (the spec's "close (Esc)").
#[gpui::test]
fn escape_closes_the_connections_panel_at_1440(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1440., 900.));
    ws.update(cx, |w, cx| {
        w.gx.panel = true;
        w.reader.selected = Some("qa-54-block".into());
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    assert!(
        cx.debug_bounds("gx-panel-sheet").is_none(),
        "the margin's place, not the sheet"
    );
    assert!(ws.read_with(cx, |w, _| w.gx.panel), "the panel is open");
    cx.simulate_keystrokes("escape");
    draw(cx, &ws, (1440., 900.));
    ws.read_with(cx, |w, _| {
        assert!(!w.gx.panel, "Esc closed the panel");
        assert!(
            w.reader.selected.is_some(),
            "the note's selection underneath is the next layer"
        );
    });
}

/// QA 54 G: Esc on the gutter's block menu closes it and deselects the block (the tan
/// selection stayed behind after the B2 fix).
#[gpui::test]
fn escape_on_the_block_menu_closes_it_and_deselects(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1440., 900.));
    ws.update_in(cx, |w, window, cx| {
        let ed = w.editor.clone().expect("the note is open");
        let block = ed.read_with(cx, |e, _| {
            let mut found = None;
            e.core.doc.for_each_block(|b| {
                if found.is_none() && b.kind.has_text() && !b.text.text.is_empty() {
                    found = Some(b.id);
                }
            });
            found.expect("a text block")
        });
        ed.update(cx, |e, cx| e.open_block_menu(block, false, window, cx));
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        assert!(e.menu.is_some(), "the block menu is open");
        assert!(e.core.in_block_mode(), "and its block is selected");
    });
    cx.simulate_keystrokes("escape");
    draw(cx, &ws, (1440., 900.));
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        assert!(e.menu.is_none(), "Esc closed the menu");
        assert!(!e.core.in_block_mode(), "and deselected the block");
    });
}

/// B2-42: the Connections pill is 26 high and shows its open state as an inset outline.
#[gpui::test]
fn the_connections_pill_is_the_designs(cx: &mut TestAppContext) {
    // a note in Essays: the crumb is a folder's name, not a temporary library's long path
    let (ws, cx, _dir) = open_in_subfolder(cx);
    ws.update(cx, |w, cx| {
        // connections to draw a chip for
        w.gx.panel = false;
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    let chip = cx
        .debug_bounds("tb-conn")
        .expect("the reader's Connections chip");
    assert!((f32::from(chip.size.height) - 26.).abs() <= 1., "{chip:?}");
    assert!(cx.debug_bounds("tb-conn-open").is_none(), "closed");
    ws.update(cx, |w, cx| {
        w.gx.panel = true;
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    let chip = cx.debug_bounds("tb-conn").expect("the chip while open");
    assert!((f32::from(chip.size.height) - 26.).abs() <= 1., "{chip:?}");
    assert!(
        cx.debug_bounds("tb-conn-open").is_some(),
        "the inset outline marks it open"
    );
}

/// QA 55 D2 / QA 56 P3-3: at 820 the folder leaves the crumb by design, so it must take no room;
/// the Connections pill then shows its words when they fit and its count when they do not — never
/// a bare glyph (idea-visualisation §6.13).
#[gpui::test]
fn a_narrow_bar_does_not_drop_to_a_bare_connection_glyph(cx: &mut TestAppContext) {
    let (ws, cx, _dir) = open_in_subfolder_titled(cx, "Parking");
    draw(cx, &ws, (820., 1180.));
    let chip = cx
        .debug_bounds("tb-conn")
        .expect("the Connections pill is drawn");
    // the count is ~46 wide and the bare glyph ~33; either the words or the count is showing
    assert!(
        cx.debug_bounds("tb-conn-count").is_some() || f32::from(chip.size.width) > 40.,
        "the pill shows its count or its words, not the bare glyph"
    );
}

/// B2-10: the cadence picked in the top bar's menu is saved, and the bridge follows the saved
/// setting; a reload reads it back.
#[gpui::test]
fn the_cadence_menu_saves_its_choice(cx: &mut TestAppContext) {
    use crate::delu_settings::Cadence;
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1360., 900.));
    ws.update(cx, |w, cx| {
        w.shell.cadence_open = true;
        cx.notify();
    });
    draw(cx, &ws, (1360., 900.));
    ws.update(cx, |w, cx| w.select_cadence(Cadence::OnAsk, cx));
    cx.run_until_parked();
    ws.read_with(cx, |w, _| {
        assert!(!w.shell.cadence_open, "the menu closes");
        assert_eq!(
            crate::settings::prefs().reader.cadence,
            Cadence::OnAsk,
            "the choice is saved"
        );
        if let Some(b) = &w.reader.bridge {
            assert_eq!(b.mode(), delu_ai::Mode::Manual, "the live bridge follows");
        }
        assert_eq!(
            w.shell_mode_label(),
            Cadence::OnAsk.label(),
            "the button reads it"
        );
    });
    // a reload: the same saved settings
    crate::settings::load();
    assert_eq!(crate::settings::prefs().reader.cadence, Cadence::OnAsk);
    // back to the demo's cadence
    ws.update(cx, |w, cx| w.select_cadence(Cadence::Paragraph, cx));
}

/// B2-25: Today, Inbox and Pinned are pages: the sidebar row moves to a place with a header and a
/// list of notes, nothing unfolds under the nav, and Back returns to the note.
#[gpui::test]
fn today_is_a_page_not_a_disclosure_row(cx: &mut TestAppContext) {
    use crate::delu_shell::Quick;
    let (ws, cx) = open_with_note(cx);
    let note = ws.read_with(cx, |w, _| w.current.clone().expect("a note is open"));
    draw(cx, &ws, (1440., 900.));
    let tree = ws.read_with(cx, |w, _| w.sidebar_model.rows.len());
    let b = cx.debug_bounds("dl-quick-Today").expect("the Today row");
    cx.simulate_click(b.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    ws.read_with(cx, |w, _| {
        assert_eq!(w.view, View::List(Quick::Today));
        assert_eq!(
            w.sidebar_model.rows.len(),
            tree,
            "no note rows unfold under the nav"
        );
        assert!(!w.sidebar_model.quick[0].is_empty(), "Today has notes");
    });
    // the page draws its notes
    assert!(
        cx.debug_bounds("quick-row").is_some(),
        "the page lists notes"
    );
    // Back returns to the note
    cx.simulate_keystrokes("cmd-[");
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    ws.read_with(cx, |w, _| {
        assert_eq!(w.view, View::Doc);
        assert_eq!(w.current, Some(note));
    });
}

/// The three pages' routes: `#/today`, `#/inbox`, `#/pinned`, each a place with a name.
#[gpui::test]
fn the_quick_pages_are_history_places(cx: &mut TestAppContext) {
    use crate::delu_shell::Quick;
    use crate::nav_history::{Place, Route, hash_for, route_from_hash};
    let _ = open(cx);
    for (q, place, hash) in [
        (Quick::Today, Place::Today, "#/today"),
        (Quick::Inbox, Place::Inbox, "#/inbox"),
        (Quick::Pinned, Place::Pinned, "#/pinned"),
    ] {
        assert_eq!(hash_for(&place, "general"), hash);
        assert_eq!(
            route_from_hash(hash, |_| true),
            Route::Open(place.clone()),
            "{hash}"
        );
        assert_eq!(q.slug(), hash.trim_start_matches("#/"));
    }
}

/// B2-25 on a phone: the drawer closes on the tap, the page fills the pane, and Back returns.
#[gpui::test]
fn the_phone_drawer_opens_the_today_page(cx: &mut TestAppContext) {
    use crate::delu_shell::Quick;
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (390., 844.));
    let b = cx
        .debug_bounds("sidebar-toggle")
        .expect("the sidebar control");
    cx.simulate_click(b.center(), gpui::Modifiers::none());
    std::thread::sleep(std::time::Duration::from_millis(400));
    draw(cx, &ws, (390., 844.));
    assert!(ws.read_with(cx, |w, _| w.mobile.drawer));
    let row = cx
        .debug_bounds("tr-quick-Today")
        .expect("Today in the drawer");
    cx.simulate_click(row.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    draw(cx, &ws, (390., 844.));
    ws.read_with(cx, |w, _| {
        assert!(!w.mobile.drawer, "the drawer closed under the page");
        assert_eq!(w.view, View::List(Quick::Today));
    });
    assert!(
        cx.debug_bounds("quick-row").is_some(),
        "the page fills the pane"
    );
    cx.simulate_keystrokes("cmd-[");
    cx.run_until_parked();
    draw(cx, &ws, (390., 844.));
    ws.read_with(cx, |w, _| assert_eq!(w.view, View::Doc));
}

/// The editor's text as Markdown, as the reader's mirror gets it.
fn note_markdown(w: &Workspace, cx: &gpui::App) -> String {
    w.reader_note(cx).expect("a note is open").1
}

/// Puts the caret (or the selection) of the open editor on `words` of the body block that holds
/// them, by the editor's own block ids.
fn select_words(ws: &Entity<Workspace>, cx: &mut VisualTestContext, words: &str) {
    use delu_doc::editor::core::{Pos, Selection};
    ws.update(cx, |w, cx| {
        let ed = w.editor.clone().expect("editor");
        ed.update(cx, |e, cx| {
            let mut at = None;
            e.core.doc.for_each_block(|b| {
                if let Some(i) = b.text.text.find(words) {
                    at = Some((b.id, i));
                }
            });
            let (id, i) = at.expect("the words are in a block");
            e.core.sel = Selection {
                anchor: Pos::new(id, i),
                head: Pos::new(id, i + words.len()),
            };
            cx.notify();
        });
    });
}

/// Backspace at the start of the first paragraph merges it into the title (with that setting
/// on); Undo brings the text back, and the highlight and the margin note on it with it: the
/// annotations of a byte-identical text sit where they sat, however the edit got there.
#[gpui::test]
fn undo_after_merging_a_paragraph_into_the_title_brings_the_marks_back(cx: &mut TestAppContext) {
    use delu_doc::editor::core::{Pos, Selection};
    let (ws, cx) = open_with_text(
        cx,
        include_str!(
            "../../../../platforms/web/delu-library/Essays/Stop making cities build parking.md"
        ),
    );
    let mut prefs = crate::settings::prefs();
    prefs.backspace_to_title = true;
    prefs.reader.provider = crate::delu_settings::Provider::Mock;
    crate::settings::set_prefs_for_test(prefs);
    draw(cx, &ws, (1360., 900.));
    // a highlight on some words and a margin note of the author's on others
    select_words(
        &ws,
        cx,
        "everyone pays for parking whether or not they drive",
    );
    cx.update(|window, cx| ws.update(cx, |w, cx| w.reader_highlight(window, cx)));
    select_words(&ws, cx, "folklore, copied from one city");
    cx.update(|window, cx| ws.update(cx, |w, cx| w.reader_margin_note(window, cx)));
    ws.update(cx, |w, cx| {
        w.reader
            .note_field
            .update(cx, |f, cx| f.set_text("mine", cx));
        w.reader_note_submit(cx);
    });
    cx.run_until_parked();
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    for _ in 0..60 {
        cx.run_until_parked();
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(2));
    }
    cx.run_until_parked();
    let (before, shape) = ws.read_with(cx, |w, cx| (note_markdown(w, cx), shape_of(w)));
    let shape_before = shape;
    assert_eq!(shape.0, 1, "a highlight");
    assert_eq!(shape.2, 0, "none detached");
    assert!(
        shape.1 >= 3,
        "a note and a Delu card on each paragraph: {shape:?}"
    );
    let quotes_before = quotes_of(&ws, cx);

    // the caret at the start of the first paragraph, and the real Backspace
    ws.update(cx, |w, cx| {
        let ed = w.editor.clone().expect("editor");
        ed.update(cx, |e, _| {
            let mut first = None;
            e.core.doc.for_each_block(|b| {
                first = first.or(Some(b.id));
            });
            e.core.sel = Selection::caret(Pos::new(first.expect("a paragraph"), 0));
        });
    });
    cx.update(|window, cx| {
        let f = ws
            .read(cx)
            .editor
            .as_ref()
            .expect("editor")
            .read(cx)
            .focus
            .clone();
        window.focus(&f, cx);
    });
    cx.dispatch_action(crate::editor::keymap::Backspace);
    cx.run_until_parked();
    let merged = ws.read_with(cx, note_markdown);
    assert_ne!(
        merged, before,
        "Backspace merged the paragraph into the title"
    );

    for _ in 0..8 {
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(2));
        cx.run_until_parked();
    }
    assert!(
        ws.read_with(cx, |w, _| shape_of(w).2) >= 3,
        "the marks on the merged paragraph wait in the detached list"
    );
    // the save ran between the two edits: the file is named after the title, so it was renamed
    cx.dispatch_action(crate::editor::keymap::Undo);
    for _ in 0..8 {
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(2));
        cx.run_until_parked();
    }
    let (after, shape) = ws.read_with(cx, |w, cx| (note_markdown(w, cx), shape_of(w)));
    assert_eq!(after, before, "Undo brings the text back byte for byte");
    assert_eq!(
        shape, shape_before,
        "and the highlight and the note with it"
    );

    // Redo and Undo again: the round trip holds
    cx.dispatch_action(crate::editor::keymap::Redo);
    for _ in 0..8 {
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(2));
        cx.run_until_parked();
    }
    cx.dispatch_action(crate::editor::keymap::Undo);
    for _ in 0..8 {
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(2));
        cx.run_until_parked();
    }
    let (after, shape) = ws.read_with(cx, |w, cx| (note_markdown(w, cx), shape_of(w)));
    assert_eq!(after, before);
    assert_eq!(shape, shape_before, "after Redo and Undo again");
    assert_eq!(
        quotes_of(&ws, cx),
        quotes_before,
        "every note on the words it was on"
    );
}

/// What each annotation of the open note quotes, in a fixed order.
fn quotes_of(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<(String, String)> {
    ws.read_with(cx, |w, _| {
        let path = w.reader.path.clone().expect("a note is open");
        let mut q: Vec<_> = w
            .reader
            .bridge
            .as_ref()
            .expect("bridge")
            .annotations(&path)
            .into_iter()
            .map(|a| (a.id.to_string(), a.anchor.exact))
            .collect();
        q.sort();
        q
    })
}

/// (highlights drawn, cards in the margin, detached) of the open note.
fn shape_of(w: &Workspace) -> (usize, usize, usize) {
    (
        w.reader.highlights.len(),
        w.reader.cards.len(),
        w.reader.detached.len(),
    )
}

/// A burst of keys schedules a save each time. Only the first changes what the shell shows
/// ("saving…"), so only it notifies the Workspace: the top bar and status bar do not render per key.
#[gpui::test]
fn save_scheduling_notifies_the_shell_once_per_burst(cx: &mut TestAppContext) {
    let (ws, cx) = open(cx);
    draw(cx, &ws, (1360., 900.));
    let hits = std::rc::Rc::new(std::cell::Cell::new(0usize));
    let seen = hits.clone();
    cx.update(|_, cx| {
        cx.observe(&ws, move |_, _| seen.set(seen.get() + 1))
            .detach();
    });
    for _ in 0..5 {
        ws.update_in(cx, |w, window, cx| w.schedule_save(window, cx));
    }
    assert_eq!(hits.get(), 1, "one notify for five keys");
    // a save lands: the next key shows "saving…" again
    ws.update(cx, |w, _| {
        w.unsaved = false;
        w.status = super::SaveStatus::Saved;
    });
    ws.update_in(cx, |w, window, cx| w.schedule_save(window, cx));
    assert_eq!(hits.get(), 2);
}

/// P0 (web QA log, entry 21): with 退格键回到标题 on, Backspace at the start of a long first
/// paragraph joined it into the title, and the file name (120 bytes at most) took the title's
/// place on a reload: the rest of the paragraph was in neither the title nor the body. The title
/// keeps every character, saved and loaded back from the disk; only the file name is shortened.
#[gpui::test]
fn backspace_joining_a_long_paragraph_into_the_title_loses_no_text(cx: &mut TestAppContext) {
    use delu_doc::editor::core::{Pos, Selection};
    let text = include_str!(
        "../../../../platforms/web/delu-library/Essays/Stop making cities build parking.md"
    );
    let (_, body) = delu_doc::markdown::front_matter(text);
    let first = body.split("\n\n").next().expect("a first paragraph").trim();
    let rest = body
        .split("\n\n")
        .nth(1)
        .expect("a second block")
        .trim_start_matches('#')
        .trim();
    assert!(first.chars().count() > 300, "a long first paragraph");
    let (ws, cx) = open_with_text(cx, text);
    let mut prefs = crate::settings::prefs();
    prefs.backspace_to_title = true;
    prefs.reader.provider = crate::delu_settings::Provider::Mock;
    crate::settings::set_prefs_for_test(prefs);
    draw(cx, &ws, (1360., 900.));
    ws.update(cx, |w, cx| {
        let ed = w.editor.clone().expect("editor");
        ed.update(cx, |e, _| {
            let mut first = None;
            e.core.doc.for_each_block(|b| {
                first = first.or(Some(b.id));
            });
            e.core.sel = Selection::caret(Pos::new(first.expect("a paragraph"), 0));
        });
    });
    cx.update(|window, cx| {
        let f = ws
            .read(cx)
            .editor
            .as_ref()
            .expect("editor")
            .read(cx)
            .focus
            .clone();
        window.focus(&f, cx);
    });
    cx.dispatch_action(crate::editor::keymap::Backspace);
    cx.run_until_parked();
    for _ in 0..8 {
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(2));
        cx.run_until_parked();
    }
    ws.update(cx, |w, cx| w.flush(cx));
    cx.run_until_parked();
    // what the editor holds, and what a fresh library read of the folder holds
    let (shown, dir) = ws.read_with(cx, |w, cx| {
        let id = w.current.clone().expect("open");
        let dir = w
            .store
            .file_path(&id)
            .and_then(|p| p.parent().map(std::path::Path::to_path_buf))
            .expect("a folder");
        let title = w
            .editor
            .as_ref()
            .expect("editor")
            .read(cx)
            .core
            .doc
            .title
            .text
            .clone();
        (title, dir)
    });
    let want = format!("Parking{first}");
    assert_eq!(shown, want, "the editor's title holds the whole paragraph");
    let mut store = delu_doc::store::Store::open_at(dir).expect("reopened");
    let all = store.list();
    assert_eq!(all.len(), 1, "one note");
    let doc = store.load(&all[0].id).expect("loaded");
    assert_eq!(
        doc.title.text, want,
        "after a reload the title still holds every character"
    );
    assert!(
        doc.plain_text().contains(rest),
        "and the body is the rest: {:?}",
        doc.plain_text()
    );
    // the file name is the shortened slug; the whole title is in the file
    let path = store.file_path(&all[0].id).expect("a file");
    let stem = path
        .file_stem()
        .expect("a name")
        .to_string_lossy()
        .into_owned();
    assert!(stem.len() <= 120, "a shortened file name: {stem}");
    let on_disk = std::fs::read_to_string(&path).expect("read");
    assert!(on_disk.contains(&want), "the title is in the file");
    assert!(
        on_disk.contains("tags: [cities, housing]"),
        "the properties stay"
    );
}

/// The autosave writes off the window's thread, one save at a time and in the order of the edits: text typed
/// while one is on its way is not written by it, is not marked saved, and goes out in the next.
#[gpui::test]
fn a_background_save_lands_in_order_with_the_edits_typed_meanwhile(cx: &mut TestAppContext) {
    use delu_doc::editor::core::{Pos, Selection};
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1360., 900.));
    fn type_text(ws: &Entity<Workspace>, cx: &mut VisualTestContext, text: &str) {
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
                e.core.insert_text(text);
            });
            w.schedule_save(window, cx);
        });
    }
    let path = ws.read_with(cx, |w, _| {
        let id = w.current.clone().expect("open");
        w.store.file_path(&id).expect("a file")
    });
    type_text(&ws, cx, "AAA");
    ws.update_in(cx, |w, _window, cx| {
        w.autosave(cx);
        assert!(w.autosave.is_some(), "the save is on its way");
    });
    // typed while it is written
    type_text(&ws, cx, "BBB");
    cx.run_until_parked();
    let first = std::fs::read_to_string(&path).expect("read");
    assert!(first.contains("AAA") && !first.contains("BBB"), "{first}");
    ws.read_with(cx, |w, _| {
        assert!(w.autosave.is_none(), "it landed");
        assert!(w.unsaved, "the later edit is not saved yet");
        assert!(w.save_task.is_some(), "and the next save is due");
    });
    for _ in 0..4 {
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(2));
        cx.run_until_parked();
    }
    let second = std::fs::read_to_string(&path).expect("read");
    assert!(second.contains("AAABBB"), "{second}");
    ws.read_with(cx, |w, _| {
        assert!(!w.unsaved && w.autosave.is_none());
        assert_eq!(w.status, super::SaveStatus::Saved);
    });
    // what the library holds is what the file says: a save from the window again changes nothing
    ws.update(cx, |w, cx| assert!(w.flush(cx)));
    assert_eq!(std::fs::read_to_string(&path).expect("read"), second);
}

/// Two windows on one note (#488): the first has a background save on its way holding the text so far, types
/// more (which the second shows), and the second saves that before the first one's write is made. The older
/// text must not be written over the newer, neither window may read as saved while the disk is stale, and
/// quitting then loses nothing.
#[gpui::test]
async fn a_background_save_never_writes_older_text_over_a_sibling_windows_newer_save(
    cx: &mut TestAppContext,
) {
    use delu_doc::editor::core::{Pos, Selection};
    let (a, cx) = open_with_note(cx);
    draw(cx, &a, (1360., 900.));
    let id = a.read_with(cx, |w, _| w.current.clone().expect("open"));
    let path = a.read_with(cx, |w, _| w.store.file_path(&id).expect("a file"));
    // the second window, on the same note
    let b = cx
        .update(|_window, app| {
            app.open_window(gpui::WindowOptions::default(), |window, app| {
                gpui::AppContext::new(app, |cx| Workspace::new(window, cx))
            })
        })
        .await
        .expect("a second window");
    b.update(cx, |w, window, cx| w.open(&id, window, cx))
        .expect("opened");
    cx.run_until_parked();
    let type_text = |cx: &mut VisualTestContext, text: &str| {
        a.update_in(cx, |w, window, cx| {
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
                e.core.insert_text(text);
            });
            w.schedule_save(window, cx);
            w.sync_document(window, cx);
        });
    };
    type_text(cx, "AAA");
    a.update_in(cx, |w, _window, cx| {
        w.autosave(cx);
        assert!(w.autosave.is_some(), "the save is on its way");
    });
    // typed while it is on its way, and shown in the second window
    type_text(cx, "BBB");
    // the second window saves it first
    b.update(cx, |w, _window, cx| {
        assert!(w.unsaved, "the second window holds the edit");
        assert!(w.flush(cx));
    })
    .expect("flushed");
    assert!(
        std::fs::read_to_string(&path)
            .expect("read")
            .contains("AAABBB"),
        "the second window wrote it"
    );
    a.read_with(cx, |w, _| {
        assert!(
            w.unsaved,
            "a window whose own save is on its way is not made clean by a sibling's"
        );
    });
    cx.run_until_parked();
    let text = std::fs::read_to_string(&path).expect("read");
    assert!(
        text.contains("AAABBB"),
        "the older text was written over the newer: {text}"
    );
    for _ in 0..4 {
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(2));
        cx.run_until_parked();
    }
    assert!(
        std::fs::read_to_string(&path)
            .expect("read")
            .contains("AAABBB"),
        "still the newer text"
    );
    a.read_with(cx, |w, _| {
        assert!(!w.unsaved && w.autosave.is_none(), "settled");
        assert_eq!(w.status, super::SaveStatus::Saved);
    });
    // quitting writes nothing older either
    a.update(cx, |w, cx| assert!(w.flush(cx)));
    b.update(cx, |w, _window, cx| assert!(w.flush(cx)))
        .expect("flushed");
    assert!(
        std::fs::read_to_string(&path)
            .expect("read")
            .contains("AAABBB"),
        "after both windows closed their saves"
    );
}

/// Typing in a paragraph leaves the outline, the heading numbers and the cursor units as they were; a heading
/// edit or a new block moves them (`catalogue::structure_key`).
#[gpui::test]
fn typing_in_a_paragraph_keeps_the_structure_and_a_heading_edit_moves_it(cx: &mut TestAppContext) {
    use delu_doc::editor::core::{Pos, Selection};
    let (ws, cx) = open_with_text(
        cx,
        "# Parking\n\n## Quota\n\nCities copy the quota.\n\nSecond one.\n",
    );
    draw(cx, &ws, (1360., 900.));
    let ed = ws.read_with(cx, |w, _| w.editor.clone().expect("editor"));
    let gen_of = |cx: &mut VisualTestContext| ed.read_with(cx, |e, _| e.struct_gen());
    let before = gen_of(cx);
    let at = |cx: &mut VisualTestContext, heading: bool| {
        ed.update(cx, |e, cx| {
            let mut pick = None;
            e.core.doc.for_each_block(|b| {
                let is_heading = matches!(b.kind, delu_doc::model::BlockKind::Heading { .. });
                if is_heading == heading {
                    pick = Some((b.id, b.text.len()));
                }
            });
            let (id, n) = pick.expect("a block");
            e.core.sel = Selection::caret(Pos::new(id, n));
            e.core.insert_text("x");
            cx.notify();
        });
    };
    at(cx, false);
    draw(cx, &ws, (1360., 900.));
    assert_eq!(gen_of(cx), before, "a paragraph edit keeps the structure");
    at(cx, true);
    draw(cx, &ws, (1360., 900.));
    assert!(gen_of(cx) > before, "a heading edit moves it");
}

/// A window that lands on the Graph with no note open (a reload on #/graph) has not given the graph its
/// library yet: the Graph opens it, and fills once the index is built (QA 26, "Nothing to draw yet").
#[gpui::test]
fn the_graph_opened_before_any_note_fills_when_the_index_arrives(cx: &mut TestAppContext) {
    let files: Vec<(String, String)> = ["Parking", "Newsletter", "Cities"]
        .iter()
        .map(|n| {
            (
                (*n).to_owned(),
                format!("# {n}\n\nSee [[Parking]] and [[Cities]] for the quota.\n"),
            )
        })
        .collect();
    let (ws, cx) = open_files_with(cx, &files, false);
    ws.update(cx, |w, cx| w.gx_open(Mode::Graph, cx));
    draw(cx, &ws, (1360., 900.));
    cx.run_until_parked();
    draw(cx, &ws, (1360., 900.));
    let notes = ws.read_with(cx, |w, cx| w.graph.read(cx).status().notes);
    assert_eq!(notes, 3, "the graph read the library");
    // the reader's contradictions (the graph's tensions) do not wait for a note to be opened
    assert!(
        ws.read_with(cx, |w, _| w.reader.bridge.is_some()),
        "the reader's bridge covers the library, so the tensions are the same as through a note"
    );
    let drawn = ws.update(cx, |w, cx| w.gx_scene(cx).map_or(0, |s| s.nodes.len()));
    assert_eq!(drawn, 3, "the Graph has every note to draw");
}

/// Table, Tensions and the Graph are places in the history: Back steps through them in order (QA 26).
#[gpui::test]
fn back_steps_through_the_graph_views_in_order(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1360., 900.));
    ws.update(cx, |w, cx| w.gx_open(Mode::Graph, cx));
    draw(cx, &ws, (1360., 900.));
    ws.update(cx, |w, cx| w.gx_set_mode(Mode::Table, cx));
    ws.update(cx, |w, cx| w.gx_set_mode(Mode::Tensions, cx));
    draw(cx, &ws, (1360., 900.));
    let back = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| {
        ws.update_in(cx, |w, window, cx| {
            w.go(crate::nav_history::Dir::Back, window, cx)
        });
        draw(cx, ws, (1360., 900.));
    };
    back(&ws, cx);
    ws.read_with(cx, |w, _| {
        assert_eq!((w.view, w.gx.mode), (View::Graph, Mode::Table));
    });
    back(&ws, cx);
    ws.read_with(cx, |w, _| {
        assert_eq!((w.view, w.gx.mode), (View::Graph, Mode::Graph));
    });
    back(&ws, cx);
    ws.read_with(cx, |w, _| {
        assert_eq!(w.view, View::Doc, "the note it came from")
    });
}

/// Back into the Graph again and again keeps the zoom to the digit: the layout is not run again for a
/// library that has not changed, so the camera has nothing to follow (QA 26: 196, 192, 188, 184 %).
#[gpui::test]
fn graph_back_keeps_the_zoom_over_round_trips(cx: &mut TestAppContext) {
    use crate::delu_graph::ui::scene::Camera;
    let files: Vec<(String, String)> = (0..8)
        .map(|i| {
            (
                format!("Note {i}"),
                format!(
                    "# Note {i}\n\nParking quotas. See [[Note {}]] and [[Note {}]].\n",
                    (i + 1) % 8,
                    (i + 3) % 8
                ),
            )
        })
        .collect();
    let (ws, cx) = open_files(cx, &files);
    draw(cx, &ws, (1360., 900.));
    let id = ws.read_with(cx, |w, _| w.current.clone().expect("a note"));
    ws.update(cx, |w, cx| w.gx_open(Mode::Graph, cx));
    draw(cx, &ws, (1360., 900.));
    cx.run_until_parked();
    draw(cx, &ws, (1360., 900.));
    let start = Camera {
        x: 12.,
        y: -7.,
        zoom: 1.96,
    };
    ws.update(cx, |w, cx| {
        w.gx.touched.set(true);
        w.gx.cam.set(Some(start));
        cx.notify();
    });
    for trip in 0..4 {
        ws.update_in(cx, |w, window, cx| w.open(&id, window, cx));
        draw(cx, &ws, (1360., 900.));
        ws.update_in(cx, |w, window, cx| {
            w.go(crate::nav_history::Dir::Back, window, cx)
        });
        draw(cx, &ws, (1360., 900.));
        cx.run_until_parked();
        draw(cx, &ws, (1360., 900.));
        let c = ws.read_with(cx, |w, _| w.gx.cam.get().expect("a camera"));
        assert!(
            (c.zoom - start.zoom).abs() < 1e-4,
            "trip {trip}: zoom {} (was {})",
            c.zoom,
            start.zoom
        );
    }
}

/// A tablet window shrunk to a phone: the Graph that was never panned is fitted to the new size, and a tap on a
/// note selects it and opens its sheet (QA 26, at 390: not fitted, a tap did nothing).
#[gpui::test]
fn the_graph_fits_a_phone_and_a_tap_picks_a_note(cx: &mut TestAppContext) {
    let files: Vec<(String, String)> = (0..8)
        .map(|i| {
            (
                format!("Note {i}"),
                format!(
                    "# Note {i}\n\nParking quotas. See [[Note {}]] and [[Note {}]].\n",
                    (i + 1) % 8,
                    (i + 3) % 8
                ),
            )
        })
        .collect();
    let (ws, cx) = open_files(cx, &files);
    draw(cx, &ws, (1360., 900.));
    ws.update(cx, |w, cx| w.gx_open(Mode::Graph, cx));
    draw(cx, &ws, (1360., 900.));
    cx.run_until_parked();
    draw(cx, &ws, (1360., 900.));
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    let (cam, fit) = ws.update(cx, |w, cx| {
        let s = w.gx_scene(cx).expect("a scene");
        let size = w.gx.size.get();
        (w.gx.cam.get().expect("a camera"), s.fit(size, 72.))
    });
    assert!(
        (cam.zoom - fit.zoom).abs() < 1e-4 && (cam.x - fit.x).abs() < 1e-3,
        "fitted to the phone: {cam:?} against {fit:?}"
    );
    // a tap on a note
    let (at, canvas) = ws.read_with(cx, |w, _| {
        let f = w.gx.frame.borrow();
        let n = f
            .as_ref()
            .and_then(|f| f.nodes.first())
            .expect("a drawn note");
        let o = w.gx.origin.get();
        (
            [n.p[0] + o[0], n.p[1] + o[1]],
            w.gx.canvas.clone().expect("the canvas"),
        )
    });
    canvas.update(cx, |c, cx| {
        c.pointer_down(at);
        c.pointer_up(gpui::point(px(at[0]), px(at[1])), cx);
    });
    cx.run_until_parked();
    ws.read_with(cx, |w, _| {
        assert!(w.gx.selected.is_some(), "the tap picked a note");
        assert!(w.gx.picked, "and its sheet is up");
    });
}

/// A Hugo-style note: the author's `title: My Post` is theirs. Joining a long first paragraph
/// into the title keeps every character through a reload (in Delu's own `delu-title:` key, as the
/// file name is cut), leaves `title: My Post` and `date:` as they were, and Undo restores the
/// file's exact bytes.
#[gpui::test]
fn a_long_title_beside_an_authors_title_key_keeps_every_character_and_undoes_exactly(
    cx: &mut TestAppContext,
) {
    use delu_doc::editor::core::{Pos, Selection};
    let para = "Almost every new building in an American city arrives with a legal quota of parking spaces attached, and the numbers look like engineering, though they are closer to folklore. "
        .repeat(2);
    let para = para.trim();
    let text = format!("---\ntitle: My Post\ndate: 2024-01-01\n---\n\n{para}\n\nSecond block.\n");
    let (ws, cx) = open_with_text(cx, &text);
    let mut prefs = crate::settings::prefs();
    prefs.backspace_to_title = true;
    prefs.reader.provider = crate::delu_settings::Provider::Mock;
    crate::settings::set_prefs_for_test(prefs);
    draw(cx, &ws, (1360., 900.));
    let path_now = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| {
        ws.read_with(cx, |w, _| {
            let id = w.current.clone().expect("open");
            w.store.file_path(&id).expect("a file")
        })
    };
    let settle = |cx: &mut VisualTestContext| {
        for _ in 0..8 {
            cx.executor()
                .advance_clock(std::time::Duration::from_secs(2));
            cx.run_until_parked();
        }
    };
    assert_eq!(
        std::fs::read_to_string(path_now(&ws, cx)).expect("read"),
        text,
        "the file as the author wrote it"
    );
    ws.update(cx, |w, cx| {
        let ed = w.editor.clone().expect("editor");
        ed.update(cx, |e, _| {
            let mut first = None;
            e.core.doc.for_each_block(|b| {
                first = first.or(Some(b.id));
            });
            e.core.sel = Selection::caret(Pos::new(first.expect("a paragraph"), 0));
        });
    });
    cx.update(|window, cx| {
        let f = ws
            .read(cx)
            .editor
            .as_ref()
            .expect("editor")
            .read(cx)
            .focus
            .clone();
        window.focus(&f, cx);
    });
    cx.dispatch_action(crate::editor::keymap::Backspace);
    cx.run_until_parked();
    settle(cx);
    ws.update(cx, |w, cx| w.flush(cx));
    cx.run_until_parked();
    let want = format!("Parking{para}");
    let path = path_now(&ws, cx);
    let dir = path.parent().expect("a folder").to_path_buf();
    let on_disk = std::fs::read_to_string(&path).expect("read");
    assert!(
        on_disk.contains("\ntitle: My Post\n"),
        "the author's key: {on_disk}"
    );
    assert!(on_disk.contains("\ndate: 2024-01-01\n"), "{on_disk}");
    let mut store = delu_doc::store::Store::open_at(dir).expect("reopened");
    let all = store.list();
    assert_eq!(all.len(), 1, "one note");
    let doc = store.load(&all[0].id).expect("loaded");
    assert_eq!(doc.title.text, want, "every character, after a reload");
    drop(store);

    // Undo: the title and the file are as they were, byte for byte
    cx.dispatch_action(crate::editor::keymap::Undo);
    settle(cx);
    ws.update(cx, |w, cx| w.flush(cx));
    cx.run_until_parked();
    assert_eq!(
        std::fs::read_to_string(path_now(&ws, cx)).expect("read"),
        text,
        "Undo restores the exact bytes"
    );
}

/// The phone's top-left control opens the library as a drawer over the note (owner's change, 5 Dec
/// 2026): the note stays open, the scrim, Esc and the control shut it, and a picked note opens.
#[gpui::test]
fn the_phone_sidebar_control_opens_the_library_drawer(cx: &mut TestAppContext) {
    use gpui::{Modifiers, point};
    let files: Vec<(String, String)> = (0..6)
        .map(|i| (format!("Note {i}"), format!("# Note {i}\n\nWords {i}.\n")))
        .collect();
    let (ws, cx) = open_files(cx, &files);
    draw(cx, &ws, (390., 844.));
    let here = ws.read_with(cx, |w, _| (w.view, w.current.clone()));
    assert_eq!(here.0, View::Doc);
    let center = |cx: &mut VisualTestContext, name: &'static str| {
        let b = cx
            .debug_bounds(name)
            .unwrap_or_else(|| panic!("{name} drawn"));
        point(
            b.origin.x + b.size.width / 2.,
            b.origin.y + b.size.height / 2.,
        )
    };
    let open = |cx: &mut VisualTestContext| ws.read_with(cx, |w, _| w.mobile.drawer);
    // no Back chevron any more: the sidebar control is there
    assert!(cx.debug_bounds("sidebar-toggle").is_some());
    assert!(cx.debug_bounds("phone-back").is_none());
    assert!(!open(cx));

    // the control opens it, and the note stays open underneath
    let at = center(cx, "sidebar-toggle");
    cx.simulate_click(at, Modifiers::none());
    draw(cx, &ws, (390., 844.));
    assert!(open(cx));
    assert_eq!(ws.read_with(cx, |w, _| (w.view, w.current.clone())), here);
    // the current note's row is drawn in the drawer, highlighted by its place
    let cur = here.1.clone().expect("a note is open");
    assert!(
        cx.debug_bounds(Box::leak(format!("tr-doc-{cur}").into_boxed_str()))
            .is_some()
    );

    // Esc shuts it
    cx.simulate_keystrokes("escape");
    draw(cx, &ws, (390., 844.));
    assert!(!open(cx));
    assert_eq!(ws.read_with(cx, |w, _| (w.view, w.current.clone())), here);

    // the scrim shuts it: a tap right of the drawer
    ws.update(cx, |w, cx| w.toggle_drawer(cx));
    draw(cx, &ws, (390., 844.));
    assert!(open(cx));
    cx.simulate_click(point(px(380.), px(400.)), Modifiers::none());
    draw(cx, &ws, (390., 844.));
    assert!(!open(cx));
    assert_eq!(ws.read_with(cx, |w, _| (w.view, w.current.clone())), here);

    // the control toggles
    ws.update(cx, |w, cx| w.toggle_drawer(cx));
    assert!(open(cx));
    ws.update(cx, |w, cx| w.toggle_drawer(cx));
    assert!(!open(cx));

    // picking another note opens it and shuts the drawer
    ws.update(cx, |w, cx| w.toggle_drawer(cx));
    draw(cx, &ws, (390., 844.));
    let other = ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .find(|e| {
                !(e.meta.folder.is_some() && e.note.is_none()) && Some(&e.id) != w.current.as_ref()
            })
            .map(|e| e.id.clone())
            .expect("another note")
    });
    let name: &'static str = Box::leak(format!("tr-doc-{other}").into_boxed_str());
    // let the drawer finish sliding in (the motion clock is real time)
    std::thread::sleep(std::time::Duration::from_millis(500));
    draw(cx, &ws, (390., 844.));
    let at = center(cx, name);
    cx.simulate_click(at, Modifiers::none());
    cx.run_until_parked();
    draw(cx, &ws, (390., 844.));
    assert!(!open(cx));
    assert_eq!(ws.read_with(cx, |w, _| w.current.clone()), Some(other));
}

/// Opening the phone drawer and closing it again keeps the caret where it was, on every way of
/// closing it (QA 35: the caret jumped to the end of the note). The keys do not come back with
/// it (owner, 6 Dec 2026): the keyboard stays down until a tap in the text.
#[gpui::test]
fn the_drawer_keeps_the_caret_and_leaves_the_keys_down_on_every_close(cx: &mut TestAppContext) {
    use crate::editor::core::{Pos, Selection, TITLE};
    use gpui::{Modifiers, point};
    let files = vec![(
        "Note".to_string(),
        "# Note\n\nAlmost every new building is overblown. And then some more words.\n".to_string(),
    )];
    let (ws, cx) = open_files(cx, &files);
    draw(cx, &ws, (390., 844.));
    let place = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            ws.update(cx, |w, cx| {
                let ed = w.editor.clone().expect("an editor");
                ed.update(cx, |e, cx| {
                    let id = e
                        .core
                        .units()
                        .into_iter()
                        .find(|u| u.text && u.id != TITLE)
                        .expect("a paragraph")
                        .id;
                    e.core.sel = Selection::caret(Pos::new(id, 5));
                    window.focus(&e.focus, cx);
                });
            })
        });
        draw(cx, &ws, (390., 844.));
    };
    let state = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            let ed = ws.read(cx).editor.clone().expect("an editor");
            let e = ed.read(cx);
            (e.core.sel, e.focus.is_focused(window))
        })
    };
    let paths: [(&str, fn(&mut VisualTestContext, &Entity<Workspace>)); 4] = [
        ("button", |cx, ws| {
            ws.update(cx, |w, cx| w.toggle_drawer(cx));
        }),
        ("esc", |cx, _| cx.simulate_keystrokes("escape")),
        ("scrim", |cx, _| {
            cx.simulate_click(point(px(380.), px(400.)), Modifiers::none())
        }),
        ("layer", |cx, ws| {
            ws.update(cx, |w, cx| {
                w.mobile.drawer = false;
                cx.notify()
            });
        }),
    ];
    for (name, close) in paths {
        place(cx);
        let before = state(cx);
        assert!(before.1, "{name}: the editor has the focus to begin with");
        ws.update(cx, |w, cx| w.toggle_drawer(cx));
        draw(cx, &ws, (390., 844.));
        assert!(ws.read_with(cx, |w, _| w.mobile.drawer));
        close(cx, &ws);
        draw(cx, &ws, (390., 844.));
        assert!(!ws.read_with(cx, |w, _| w.mobile.drawer), "{name}: closed");
        let after = state(cx);
        assert_eq!(after.0, before.0, "{name}: the caret comes back exactly");
        assert!(
            !after.1,
            "{name}: the keys stay down; a tap in the text takes them"
        );
    }
}

/// The Graph's zoom is the same with the drawer open over it: the drawer overlays, it never refits.
#[gpui::test]
fn the_drawer_over_the_graph_keeps_its_zoom(cx: &mut TestAppContext) {
    let files: Vec<(String, String)> = (0..8)
        .map(|i| {
            (
                format!("Note {i}"),
                format!(
                    "# Note {i}\n\nSee [[Note {}]] and [[Note {}]].\n",
                    (i + 1) % 8,
                    (i + 3) % 8
                ),
            )
        })
        .collect();
    let (ws, cx) = open_files(cx, &files);
    draw(cx, &ws, (390., 844.));
    ws.update(cx, |w, cx| w.gx_open(Mode::Graph, cx));
    for _ in 0..3 {
        draw(cx, &ws, (390., 844.));
        cx.run_until_parked();
    }
    let zoom = |cx: &mut VisualTestContext| {
        ws.read_with(cx, |w, _| {
            (w.gx.cam.get().map(|c| (c.x, c.y, c.zoom)), w.gx.size.get())
        })
    };
    let before = zoom(cx);
    assert!(before.0.is_some(), "a camera");
    ws.update(cx, |w, cx| w.toggle_drawer(cx));
    for _ in 0..3 {
        draw(cx, &ws, (390., 844.));
        cx.run_until_parked();
    }
    assert!(ws.read_with(cx, |w, _| w.mobile.drawer));
    assert_eq!(
        zoom(cx),
        before,
        "the drawer open: same camera, same canvas"
    );
    // the canvas changes size under the open drawer (a keyboard, a rotation within the phone class): no refit
    draw(cx, &ws, (400., 844.));
    draw(cx, &ws, (400., 844.));
    assert_eq!(
        ws.read_with(cx, |w, _| w.gx.cam.get().map(|c| (c.x, c.y, c.zoom))),
        before.0,
        "no refit while the drawer is open"
    );
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    ws.update(cx, |w, cx| w.toggle_drawer(cx));
    draw(cx, &ws, (390., 844.));
    assert_eq!(
        zoom(cx),
        before,
        "the drawer shut: same camera, same canvas"
    );
}

/// Trash at 390: its header ends inside the window, and its sidebar control opens the same drawer.
#[gpui::test]
fn the_trash_header_fits_a_phone_and_opens_the_drawer(cx: &mut TestAppContext) {
    use gpui::{Modifiers, point};
    let (ws, cx) = open(cx);
    draw(cx, &ws, (390., 844.));
    ws.update(cx, |w, cx| w.show_view(View::Trash, cx));
    draw(cx, &ws, (390., 844.));
    let head = cx.debug_bounds("page-header").expect("the header is drawn");
    assert!(
        head.origin.x + head.size.width <= px(390.) + px(0.5),
        "header {head:?}"
    );
    for id in ["trash-days-box", "trash-tools", "trash-search-box"] {
        if let Some(b) = cx.debug_bounds(id) {
            assert!(
                b.origin.x + b.size.width <= px(390.) + px(0.5),
                "{id} {b:?} runs off the right edge"
            );
        }
    }
    let b = cx
        .debug_bounds("sidebar-toggle")
        .expect("the sidebar control");
    cx.simulate_click(
        point(
            b.origin.x + b.size.width / 2.,
            b.origin.y + b.size.height / 2.,
        ),
        Modifiers::none(),
    );
    draw(cx, &ws, (390., 844.));
    assert!(ws.read_with(cx, |w, _| w.mobile.drawer && w.view == View::Trash));
}

/// A folder crumb opens that folder's page (QA 36): the library's own crumb and each folder's.
#[gpui::test]
fn a_folder_crumb_opens_the_folders_page(cx: &mut TestAppContext) {
    let (ws, cx, _dir) = open_in_subfolder(cx);
    draw(cx, &ws, (1360., 900.));
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| {
            let top = w
                .entries
                .iter()
                .find(|e| crate::shared_store::top_of_row(&e.id).is_some())
                .map(|e| e.id.clone())
                .expect("the library's row");
            let essays = w
                .entries
                .iter()
                .find(|e| e.meta.folder.as_deref() == Some("Essays"))
                .map(|e| e.id.clone())
                .expect("the Essays folder");
            for id in [essays, top] {
                w.open(&id, window, cx);
                assert!(w.current.is_none(), "a folder page, not a note");
                assert_eq!(w.folder_current.as_deref(), Some(id.as_str()));
            }
        })
    });
}

/// The top bar's folder crumb is a button: a press opens that folder's page (QA 42).
#[gpui::test]
fn clicking_the_top_bars_folder_crumb_opens_the_folder(cx: &mut TestAppContext) {
    let (ws, cx, _dir) = open_in_subfolder(cx);
    draw(cx, &ws, (1360., 900.));
    draw(cx, &ws, (1360., 900.));
    let essays = ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .find(|e| e.meta.folder.as_deref() == Some("Essays"))
            .map(|e| e.id.clone())
            .expect("the Essays folder")
    });
    let at = cx
        .debug_bounds("top-bar-crumb")
        .expect("the folder crumb is drawn")
        .center();
    let m = gpui::Modifiers::none();
    cx.simulate_mouse_move(at, None, m);
    cx.simulate_mouse_down(at, gpui::MouseButton::Left, m);
    cx.simulate_mouse_up(at, gpui::MouseButton::Left, m);
    cx.run_until_parked();
    ws.read_with(cx, |w, _| {
        assert!(w.current.is_none(), "a folder page, not a note");
        assert_eq!(w.folder_current.as_deref(), Some(essays.as_str()));
    });
}

/// QA 47 item 7: deleting the open note left its crumb, `saved`, `0 words` and `Markdown` in the
/// bar and the status bar (and the editor gone): the window was between notes. A neighbour opens
/// and the bars are its own.
#[gpui::test]
fn deleting_the_open_note_opens_a_neighbour_without_leftovers(cx: &mut TestAppContext) {
    let files = [
        (
            "Umbrella".to_owned(),
            "# Umbrella\n\nOne two three.\n".to_owned(),
        ),
        ("Two".to_owned(), "# Two\n\nTwo.\n".to_owned()),
        ("Three".to_owned(), "# Three\n\nThree.\n".to_owned()),
    ];
    let (ws, cx) = open_files(cx, &files);
    draw(cx, &ws, (1360., 900.));
    let id = ws.read_with(cx, |w, _| w.current.clone().expect("a note is open"));
    ws.update_in(cx, |w, window, cx| {
        w.delete_docs(std::slice::from_ref(&id), window, cx)
    });
    cx.run_until_parked();
    draw(cx, &ws, (1360., 900.));
    let (now, editor, in_entries) = ws.read_with(cx, |w, _| {
        (
            w.current.clone(),
            w.editor.is_some(),
            w.current
                .as_ref()
                .is_some_and(|c| w.entries.iter().any(|e| &e.id == c)),
        )
    });
    assert!(editor, "a note is open after the delete");
    assert!(
        now.as_deref() != Some(id.as_str()) && in_entries,
        "the neighbour is open, not the deleted id: {now:?}"
    );
    for slot in ["status-saved", "status-words", "status-format"] {
        assert!(cx.debug_bounds(slot).is_some(), "{slot} with the neighbour");
    }
    assert!(
        cx.debug_bounds("top-bar-title").is_some(),
        "the neighbour's title is drawn"
    );
    let title_w = cx
        .debug_bounds("top-bar-title")
        .map_or(0., |b| f32::from(b.size.width));
    assert!(title_w > 10., "not an empty title: {title_w}");
}

/// QA 47 item 8: a root note's Trash row said it would go back to "My documents" instead of the
/// library's own name. The row reads the live parent when there is one, else the library.
#[gpui::test]
fn a_root_notes_trash_row_names_the_library(cx: &mut TestAppContext) {
    let files = [
        ("Umbrella".to_owned(), "# Umbrella\n\nOne.\n".to_owned()),
        ("Two".to_owned(), "# Two\n\nTwo.\n".to_owned()),
    ];
    let (ws, cx) = open_files(cx, &files);
    let (id, library) = ws.read_with(cx, |w, _| {
        (
            w.current.clone().expect("a note is open"),
            w.front_top_name(),
        )
    });
    assert!(
        !library.is_empty() && library != "My documents",
        "the library has a name of its own: {library:?}"
    );
    ws.update_in(cx, |w, window, cx| {
        w.delete_docs(std::slice::from_ref(&id), window, cx)
    });
    // The row goes at once; the Trash list is read back after the store's file task has moved the
    // file and synced the move. Wait for the list itself, not a count of parked passes or a wall
    // clock: a loaded disk takes as long as it takes, and this list is not a timeout. The bound
    // only keeps a broken delete from hanging the suite, and its failure says which gate held it.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        cx.run_until_parked();
        if ws.read_with(cx, |w, _| w.trash.iter().any(|t| t.id == id)) {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the note is in the Trash within 30 s: listed={}, trash={}, file task busy={}, \
             history busy={}, tree writes={}",
            ws.read_with(cx, |w, _| w.entries.iter().any(|e| e.id == id)),
            ws.read_with(cx, |w, _| w.trash.len()),
            ws.read_with(cx, |w, _| w.store.file_task_busy()),
            ws.read_with(cx, |w, _| w.file_history.busy),
            ws.read_with(cx, |w, _| w.tree_writes_pending()),
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let (row, at) = ws.read_with(cx, |w, _| {
        let t = w
            .trash
            .iter()
            .find(|t| t.id == id)
            .expect("the note is in the Trash");
        (w.trash_location(t), t.parent.clone())
    });
    assert_eq!(at, None, "a root note's parent is the library itself");
    assert_eq!(row, library, "the row names the library, not My documents");
}

/// QA 47 item 6: the contradiction card on *In defence of boring software* named its source
/// *Why I quit tracking habits* without its date. Both live in `Essays/`; the library lookup
/// filtered `meta.folder.is_none()`, so every note in a folder was skipped and the card fell back
/// to the mirror's copy, which had no `created`. The source's date comes from its library file.
#[gpui::test]
fn a_sources_date_comes_from_its_library_file_inside_a_folder(cx: &mut TestAppContext) {
    let files = [
        (
            "Essays/In defence of boring software".to_owned(),
            "# In defence of boring software\n\nPick the dull tool and keep it.\n".to_owned(),
        ),
        (
            "Essays/Why I quit tracking habits".to_owned(),
            "---\nid: 01SRCDATE\ncreated: 2026-09-19\n---\n# Why I quit tracking habits\n\nI kept the tool for six weeks.\n".to_owned(),
        ),
    ];
    let (ws, cx) = open_files(cx, &files);
    let got = ws.read_with(cx, |w, _| w.library_title_of("01SRCDATE"));
    assert_eq!(
        got,
        Some((
            "Why I quit tracking habits".to_owned(),
            Some("19 Sep".to_owned())
        )),
        "a note in Essays/ is looked up like one at the root"
    );
}

/// The folder crumb is drawn whenever it fits, and the title is cut before the folder goes
/// (QA 45 item 1: it was dropped at 1440 and 1100 with room to spare).
#[gpui::test]
fn the_folder_crumb_stays_at_1440_and_1100(cx: &mut TestAppContext) {
    // the demo's fixture title (QA 47: "for everyone" was never in its display title)
    let (ws, cx, _dir) = open_in_subfolder_titled(cx, "Stop making cities build parking");
    for (w, sidebar) in [(1440., true), (1440., false), (1100., true), (1100., false)] {
        ws.update(cx, |v, cx| {
            v.sidebar_open = sidebar;
            v.sidebar_auto_hidden = false;
            cx.notify();
        });
        for _ in 0..3 {
            draw(cx, &ws, (w, 900.));
        }
        let at = format!("{w}, sidebar {sidebar}");
        assert!(cx.debug_bounds("top-bar-crumb").is_some(), "crumb at {at}");
        let title = cx.debug_bounds("top-bar-title").expect("title drawn");
        assert!(f32::from(title.size.width) >= 50., "title at {at}");
    }
}

/// QA 45 item 2: a drawer row has a "..." that is always drawn (no hover on touch), and it opens
/// the row menu; a second press closes it.
#[gpui::test]
fn a_drawer_row_has_an_always_drawn_more_button(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (390., 844.));
    let b = cx
        .debug_bounds("sidebar-toggle")
        .expect("the sidebar control");
    cx.simulate_click(b.center(), gpui::Modifiers::none());
    draw(cx, &ws, (390., 844.));
    // the drawer's 160 ms presence runs on the wall clock (design::motion), not the test clock
    std::thread::sleep(std::time::Duration::from_millis(400));
    draw(cx, &ws, (390., 844.));
    let id = ws.read_with(cx, |w, _| w.current.clone().expect("a note is open"));
    let slot = format!("touch-more-{id}");
    let more = ws
        .read_with(cx, |w, _| w.more_bounds.borrow().get(&slot).copied())
        .expect("the row's more button is drawn without hover");
    assert!(f32::from(more.size.width) >= 32., "a touch target");
    cx.simulate_click(more.center(), gpui::Modifiers::none());
    draw(cx, &ws, (390., 844.));
    ws.read_with(cx, |w, _| {
        assert_eq!(
            w.row_menu.as_ref().map(|m| m.id.as_str()),
            Some(id.as_str())
        );
    });
    cx.simulate_click(more.center(), gpui::Modifiers::none());
    ws.read_with(cx, |w, _| {
        assert!(w.row_menu.is_none(), "a second press closes it")
    });
}

/// QA 47 item 4: a click on a sidebar row gives the tree the arrow keys and the row its ring, on
/// a touch tap (the web's route) as with a mouse: the key handlers need the window's own focus.
#[gpui::test]
fn a_touch_tap_on_a_folder_row_puts_arrows_on_the_tree(cx: &mut TestAppContext) {
    let (ws, cx, _dir) = open_in_subfolder(cx);
    ws.update(cx, |v, cx| {
        v.sidebar_open = true;
        v.sidebar_auto_hidden = false;
        cx.notify();
    });
    for _ in 0..3 {
        draw(cx, &ws, (1440., 900.));
    }
    let (essays, row) = ws.read_with(cx, |w, _| {
        let id = w
            .entries
            .iter()
            .find(|e| e.meta.folder.as_deref() == Some("Essays"))
            .map(|e| e.id.clone())
            .expect("the Essays folder");
        let b = w
            .more_bounds
            .borrow()
            .get(&format!("doc-{id}"))
            .copied()
            .expect("the row is drawn");
        (id, b)
    });
    let at = gpui::point(row.left() - px(60.), row.center().y);
    // the tap the browser sends: a touch start and end, which the recognizer turns into a click
    for phase in [gpui::TouchPhase::Started, gpui::TouchPhase::Ended] {
        cx.simulate_event(gpui::TouchEvent {
            id: gpui::TouchId(7),
            phase,
            position: at,
            predicted_position: None,
            force: None,
        });
    }
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    let focused = cx.update(|window, cx| ws.read_with(cx, |w, _| w.focus.is_focused(window)));
    assert!(focused, "the tap gave the window's own keys back");
    cx.simulate_keystrokes("down");
    draw(cx, &ws, (1440., 900.));
    let (lit, cursor) = ws.read_with(cx, |w, _| (w.tree_lit.clone(), w.tree_cursor.clone()));
    assert!(lit.is_some(), "the cursor row is ringed: {cursor:?}");
    assert_eq!(lit, cursor);
    assert!(cursor.is_some(), "why {essays}");
}

/// QA 47 item 3: in the 390 drawer a long press and a right-click both open the row's menu. The
/// route is the real one: a touch start (the gesture recognizer's 500 ms timer) and a right mouse
/// down, not a call into the row.
#[gpui::test]
fn a_drawer_rows_menu_opens_by_long_press_and_right_click(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (390., 844.));
    let b = cx
        .debug_bounds("sidebar-toggle")
        .expect("the sidebar control");
    cx.simulate_click(b.center(), gpui::Modifiers::none());
    draw(cx, &ws, (390., 844.));
    // the drawer's 160 ms presence runs on the wall clock (design::motion), not the test clock
    std::thread::sleep(std::time::Duration::from_millis(400));
    draw(cx, &ws, (390., 844.));
    let id = ws.read_with(cx, |w, _| w.current.clone().expect("a note is open"));
    let slot = format!("touch-more-{id}");
    let more = ws
        .read_with(cx, |w, _| w.more_bounds.borrow().get(&slot).copied())
        .expect("the row is drawn");
    let at = gpui::point(more.left() - px(40.), more.center().y);
    // a long press, from the touch the browser sends to the timer the recognizer sets
    cx.simulate_event(gpui::TouchEvent {
        id: gpui::TouchId(1),
        phase: gpui::TouchPhase::Started,
        position: at,
        predicted_position: None,
        force: None,
    });
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(600));
    cx.run_until_parked();
    draw(cx, &ws, (390., 844.));
    ws.read_with(cx, |w, _| {
        assert_eq!(
            w.row_menu.as_ref().map(|m| m.id.as_str()),
            Some(id.as_str()),
            "a long press opens the row menu"
        );
    });
    // the menu's own commands are elsewhere; close it and try the right button on the row
    ws.update(cx, |w, cx| {
        w.row_menu = None;
        cx.notify();
    });
    draw(cx, &ws, (390., 844.));
    cx.simulate_mouse_down(at, gpui::MouseButton::Right, gpui::Modifiers::none());
    cx.run_until_parked();
    draw(cx, &ws, (390., 844.));
    ws.read_with(cx, |w, _| {
        assert_eq!(
            w.row_menu.as_ref().map(|m| m.id.as_str()),
            Some(id.as_str()),
            "a right-click opens the row menu"
        );
    });
}

/// QA 46: the browser's longPress probe opens a drawer row's menu without taking the keys. A focus
/// from a script is no tap: the mobile browser zooms the page in on one (the app redrew at a third
/// of its width at DPR 3), so the probe's opener leaves the focus where it was.
#[gpui::test]
fn the_long_press_probe_opens_the_menu_without_taking_the_keys(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (390., 844.));
    let b = cx
        .debug_bounds("sidebar-toggle")
        .expect("the sidebar control");
    cx.simulate_click(b.center(), gpui::Modifiers::none());
    draw(cx, &ws, (390., 844.));
    // the drawer's 160 ms presence runs on the wall clock (design::motion), not the test clock
    std::thread::sleep(std::time::Duration::from_millis(400));
    draw(cx, &ws, (390., 844.));
    let id = ws.read_with(cx, |w, _| w.current.clone().expect("a note is open"));
    let slot = format!("touch-more-{id}");
    let more = ws
        .read_with(cx, |w, _| w.more_bounds.borrow().get(&slot).copied())
        .expect("the row is drawn");
    let at = gpui::point(more.left() - px(40.), more.center().y);
    // opening the drawer took the keys (the owner's rule): the probe must leave that as it is
    assert!(
        !editor_focused(&ws, cx),
        "the drawer is open and has the keys"
    );
    ws.update_in(cx, |w, window, cx| {
        w.open_touch_row_menu_at(&id, at, gpui::Anchor::TopLeft, false, window, cx);
    });
    draw(cx, &ws, (390., 844.));
    ws.read_with(cx, |w, _| {
        assert_eq!(
            w.row_menu.as_ref().map(|m| m.id.as_str()),
            Some(id.as_str()),
            "the probe's long press opens the row's menu"
        );
    });
    assert!(!editor_focused(&ws, cx), "the probe takes no keys either");
}

/// QA 45 item 3: the arrow keys walk the sidebar's rows, and the row the keys are on is lit (its
/// ring and its buttons).
#[gpui::test]
fn arrows_light_a_sidebar_row(cx: &mut TestAppContext) {
    let (ws, cx, _dir) = open_in_subfolder(cx);
    ws.update(cx, |v, cx| {
        v.sidebar_open = true;
        v.sidebar_auto_hidden = false;
        cx.notify();
    });
    for _ in 0..3 {
        draw(cx, &ws, (1440., 900.));
    }
    ws.update_in(cx, |w, window, cx| {
        let n = w.sidebar_model.rows.len();
        assert!(
            w.enter_tree(window, cx),
            "the keys go to the tree: {n} rows, open {}",
            w.sidebar_open
        );
    });
    draw(cx, &ws, (1440., 900.));
    let first = ws.read_with(cx, |w, _| w.tree_lit.clone());
    assert!(first.is_some(), "the cursor row is lit after F6");
    cx.simulate_keystrokes("down");
    draw(cx, &ws, (1440., 900.));
    let (lit, cursor) = ws.read_with(cx, |w, _| (w.tree_lit.clone(), w.tree_cursor.clone()));
    assert!(lit.is_some() && lit == cursor, "{lit:?} {cursor:?}");
}

/// QA 45 item 3: a click puts the keyboard's cursor on the row, and ↓ then moves it without F6.
#[gpui::test]
fn clicking_a_folder_row_puts_arrows_on_the_tree(cx: &mut TestAppContext) {
    let (ws, cx, _dir) = open_in_subfolder(cx);
    ws.update(cx, |w, cx| {
        w.sidebar_open = true;
        w.sidebar_auto_hidden = false;
        cx.notify();
    });
    for _ in 0..3 {
        draw(cx, &ws, (1440., 900.));
    }
    let essays = ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .find(|e| e.meta.folder.as_deref() == Some("Essays"))
            .map(|e| e.id.clone())
            .expect("the Essays folder")
    });
    let slot = format!("doc-{essays}");
    let more = ws
        .read_with(cx, |w, _| w.more_bounds.borrow().get(&slot).copied())
        .expect("the Essays row is drawn");
    let at = gpui::point(more.left() - px(60.), more.center().y);
    cx.simulate_click(at, gpui::Modifiers::none());
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    // the name opens the folder's page and unfolds it (navigation spec §14 Q1), so ↓ has a row
    ws.read_with(cx, |w, _| {
        assert_eq!(w.view, crate::app::View::Folder);
        assert_eq!(w.folder_current.as_deref(), Some(essays.as_str()));
        assert!(w.expanded.contains(&essays), "the folder unfolded");
    });
    let before = ws.read_with(cx, |w, _| w.tree_cursor.clone());
    assert_eq!(before.as_deref(), Some(essays.as_str()));
    cx.simulate_keystrokes("down");
    draw(cx, &ws, (1440., 900.));
    let (lit, after) = ws.read_with(cx, |w, _| (w.tree_lit.clone(), w.tree_cursor.clone()));
    assert!(
        after.is_some() && after != before,
        "↓ moved: {before:?} {after:?}"
    );
    assert_eq!(lit, after, "the row the keys are on is ringed");
}

/// QA 45 item 5: the ⋯ has the mockup's gap from the title, not its last glyph.
#[gpui::test]
fn a_sidebar_rows_more_button_keeps_its_gap(cx: &mut TestAppContext) {
    let (ws, cx, _dir) = open_in_subfolder(cx);
    ws.update(cx, |w, cx| {
        w.sidebar_open = true;
        w.sidebar_auto_hidden = false;
        cx.notify();
    });
    for _ in 0..3 {
        draw(cx, &ws, (1440., 900.));
    }
    let id = ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .find(|e| e.meta.folder.as_deref() == Some("Essays"))
            .map(|e| e.id.clone())
            .expect("the Essays folder")
    });
    let slot = format!("doc-{id}");
    ws.update_in(cx, |w, window, cx| {
        w.tree_cursor = Some(id.clone());
        crate::design::focus::show(window);
        window.focus(&w.focus.clone(), cx);
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    let label = cx
        .debug_bounds("sidebar-label-focused")
        .expect("the focused row's title is measured");
    let more = ws
        .read_with(cx, |w, _| w.more_bounds.borrow().get(&slot).copied())
        .expect("the more button is drawn");
    assert!(
        f32::from(more.left()) - f32::from(label.right()) >= 6.,
        "a gap, not {:.1} px: {label:?} {more:?}",
        f32::from(more.left()) - f32::from(label.right())
    );
}

/// QA 45 aside: a folder hidden from the sidebar by `.delu/folder-order` is hidden from its page too.
#[gpui::test]
fn the_root_folder_page_uses_the_sidebars_folder_rule(cx: &mut TestAppContext) {
    let files = [
        ("Archive/Old".to_owned(), "# Old\n\nOld.\n".to_owned()),
        (
            "Essays/Parking".to_owned(),
            "# Parking\n\nCars.\n".to_owned(),
        ),
        (
            ".delu/folder-order".to_owned(),
            "Essays\n- Archive\n".to_owned(),
        ),
    ];
    let (ws, cx) = open_files(cx, &files);
    ws.update(cx, |w, cx| {
        w.sidebar_open = true;
        w.sidebar_auto_hidden = false;
        cx.notify();
    });
    for _ in 0..3 {
        draw(cx, &ws, (1360., 900.));
    }
    let (sidebar, page): (Vec<String>, Vec<String>) = ws.read_with(cx, |w, _| {
        let root = w
            .entries
            .iter()
            .find(|e| crate::shared_store::top_of_row(&e.id).is_some())
            .map(|e| e.id.clone())
            .expect("the library's root row");
        (
            w.sidebar_model
                .rows
                .iter()
                .filter(|r| r.folder)
                .map(|r| r.title.to_string())
                .collect(),
            w.level_entries(Some(&root))
                .iter()
                .filter(|e| e.meta.folder.is_some() && e.note.is_none())
                .map(|e| e.title.clone())
                .collect(),
        )
    });
    assert_eq!(sidebar, ["Essays"], "the sidebar {sidebar:?}");
    assert_eq!(page, sidebar, "the root folder page {page:?}");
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
    std::thread::sleep(std::time::Duration::from_millis(400));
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
            w.delete_docs(std::slice::from_ref(&other), window, cx)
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

/// The Graph's strip says what the scope keeps ("scope: Journal · 1 note"), and "Near this note" has a count.
#[gpui::test]
fn the_graph_strip_names_the_scope_and_its_notes(cx: &mut TestAppContext) {
    use crate::delu_graph::ui::scope::Scope;
    let (ws, cx) = open_files(
        cx,
        &[
            ("Essays/Parking".to_owned(), "# Parking\n\nx\n".to_owned()),
            ("Essays/Kerbs".to_owned(), "# Kerbs\n\nx\n".to_owned()),
            ("Journal/Monday".to_owned(), "# Monday\n\nx\n".to_owned()),
        ],
    );
    ws.update(cx, |w, cx| w.gx_open(Mode::Graph, cx));
    draw(cx, &ws, (1360., 900.));
    ws.read_with(cx, |w, _| {
        assert_eq!(w.gx_scope_line(), None, "all notes say nothing")
    });
    ws.update(cx, |w, cx| {
        w.gx.scope.scope = Scope::Folder("Essays".into());
        cx.notify();
    });
    draw(cx, &ws, (1360., 900.));
    ws.read_with(cx, |w, _| {
        assert_eq!(
            w.gx_scope_line().as_deref(),
            Some("scope: Essays \u{b7} 2 notes")
        );
        assert!(w.gx_near_count().is_some(), "Near this note has a count");
    });
    ws.update(cx, |w, cx| {
        w.gx.scope.scope = Scope::Folder("Journal".into());
        cx.notify();
    });
    draw(cx, &ws, (1360., 900.));
    ws.read_with(cx, |w, _| {
        assert_eq!(
            w.gx_scope_line().as_deref(),
            Some("scope: Journal \u{b7} 1 note")
        )
    });
}

/// Esc with the library menu open in the phone drawer shuts the menu first, then the drawer (QA 41).
#[gpui::test]
fn escape_shuts_the_library_menu_before_the_drawer(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (390., 844.));
    let b = cx
        .debug_bounds("sidebar-toggle")
        .expect("the sidebar control");
    cx.simulate_click(b.center(), gpui::Modifiers::none());
    std::thread::sleep(std::time::Duration::from_millis(400));
    draw(cx, &ws, (390., 844.));
    ws.update(cx, |w, cx| {
        w.shell.lib_open = true;
        cx.notify();
    });
    draw(cx, &ws, (390., 844.));
    cx.simulate_keystrokes("escape");
    draw(cx, &ws, (390., 844.));
    ws.read_with(cx, |w, _| {
        assert!(!w.shell.lib_open, "the menu is the top layer");
        assert!(w.mobile.drawer, "the drawer stays");
    });
    cx.simulate_keystrokes("escape");
    draw(cx, &ws, (390., 844.));
    assert!(
        !ws.read_with(cx, |w, _| w.mobile.drawer),
        "a second Esc shuts the drawer"
    );
}

/// A press outside the library menu in the phone drawer shuts the menu and goes no further (QA 41).
#[gpui::test]
fn a_press_outside_a_menu_in_the_drawer_does_not_reach_the_row_under_it(cx: &mut TestAppContext) {
    let files: Vec<(String, String)> = (0..8)
        .map(|i| (format!("Note {i}"), format!("# Note {i}\n\nWords {i}.\n")))
        .collect();
    let (ws, cx) = open_files(cx, &files);
    draw(cx, &ws, (390., 844.));
    let b = cx
        .debug_bounds("sidebar-toggle")
        .expect("the sidebar control");
    cx.simulate_click(b.center(), gpui::Modifiers::none());
    std::thread::sleep(std::time::Duration::from_millis(400));
    draw(cx, &ws, (390., 844.));
    ws.update(cx, |w, cx| {
        w.shell.lib_open = true;
        cx.notify();
    });
    draw(cx, &ws, (390., 844.));
    let (here, other) = ws.read_with(cx, |w, _| {
        let here = w.current.clone().expect("a note is open");
        let other = w
            .entries
            .iter()
            .map(|e| e.id.clone())
            .find(|id| *id != here);
        (here, other.expect("another note"))
    });
    let row = cx
        .debug_bounds(Box::leak(format!("tr-doc-{other}").into_boxed_str()))
        .expect("the row is drawn in the drawer");
    cx.simulate_click(row.center(), gpui::Modifiers::none());
    draw(cx, &ws, (390., 844.));
    ws.read_with(cx, |w, _| {
        assert!(!w.shell.lib_open, "the press shuts the menu");
        assert_eq!(
            w.current.as_deref(),
            Some(here.as_str()),
            "and opens nothing"
        );
        assert!(w.mobile.drawer, "the drawer stays");
    });
}

/// QA 47 item 5: at 1000 the top bar cut the title while keeping the folder crumb (`Essays ›
/// Stop making cities build pa…`). The title keeps its whole width first: it is measured in the
/// bar's own font, so the plan cannot be wrong about a string the web shapes differently, and the
/// crumb stays only when the measured title and crumb fit beside the controls.
#[gpui::test]
fn the_top_bars_title_is_whole_at_900_to_1440(cx: &mut TestAppContext) {
    const TITLE: &str = "Stop making cities build parking";
    let (ws, cx, _dir) = open_in_subfolder_titled(cx, TITLE);
    for (w, sidebar) in [
        (820., true),
        (900., true),
        (1000., true),
        (1000., false),
        (1100., true),
        (1100., false),
        (1440., true),
        (1440., false),
    ] {
        ws.update(cx, |v, cx| {
            v.sidebar_open = sidebar;
            v.sidebar_auto_hidden = false;
            cx.notify();
        });
        for _ in 0..3 {
            draw(cx, &ws, (w, 900.));
        }
        let size = if crate::delu_mobile::touch_targets() {
            14.5
        } else {
            13.
        };
        let want = cx.update(|window, _| {
            crate::delu_shell::bar_text_w(window, TITLE, size, gpui::FontWeight(600.))
        });
        let title = cx
            .debug_bounds("top-bar-title")
            .expect("the title is drawn");
        assert!(
            f32::from(title.size.width) >= want - 1.,
            "{w}, sidebar {sidebar}: the title is cut to {} of {want}",
            f32::from(title.size.width)
        );
        let crumb = cx.debug_bounds("top-bar-crumb").is_some();
        match w {
            900. => assert!(!crumb, "{w}: no folder crumb at the medium width"),
            1100. | 1440. => assert!(crumb, "{w}, sidebar {sidebar}: the crumb fits"),
            _ => {}
        }
    }
}

/// QA 48 A12: Browser Back from an inner Settings page left Settings in one step; the phone's list
/// of pages was never a stop. Each page is a browser entry of its own and `#/settings` is the
/// list's address: this drives the address the browser reaches and asserts the screen drawn.
#[gpui::test]
fn a_settings_address_draws_its_page_and_the_phone_list(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (390., 844.));
    ws.update(cx, |w, cx| w.show_view(View::Settings, cx));
    draw(cx, &ws, (390., 844.));
    assert!(
        cx.debug_bounds("settings-phone-list").is_some(),
        "the phone opens on the list"
    );

    // an inner page's address, as Back and Forward reach it
    ws.update(cx, |w, cx| {
        w.web_apply_settings_hash("#/settings/editor", cx)
    });
    draw(cx, &ws, (390., 844.));
    assert!(
        cx.debug_bounds("settings-phone-list").is_none(),
        "a page, not the list"
    );
    assert!(
        cx.debug_bounds("settings-page-Editor").is_some(),
        "the page the address names is drawn"
    );

    // Back, onto the list's address: the list is drawn, Settings stays open
    ws.update(cx, |w, cx| w.web_apply_settings_hash("#/settings", cx));
    draw(cx, &ws, (390., 844.));
    assert!(
        cx.debug_bounds("settings-phone-list").is_some(),
        "Back lands on the list of pages"
    );
    assert_eq!(ws.read_with(cx, |w, _| w.view), View::Settings);
}

/// QA 48 C10: the first F6 rang a row the arrow keys had walked earlier, not the open note, and the
/// second kept the tree's ring. The ring is asserted on the drawn row, then its absence.
#[gpui::test]
fn f6_lands_on_the_open_notes_row_then_leaves_the_tree(cx: &mut TestAppContext) {
    let files = [
        (
            "Essays/Parking".to_owned(),
            "# Parking\n\nCities copy the same parking quota.\n".to_owned(),
        ),
        (
            "Essays/Zzz other".to_owned(),
            "# Zzz other\n\nAnother page in the folder.\n".to_owned(),
        ),
    ];
    let (ws, cx) = open_files(cx, &files);
    ws.update(cx, |v, cx| {
        v.sidebar_open = true;
        v.sidebar_auto_hidden = false;
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    let (parking, essays_row) = ws.read_with(cx, |w, _| {
        let parking = w
            .entries
            .iter()
            .find(|e| e.title == "Parking")
            .map(|e| e.id.clone())
            .expect("the open note");
        let essays = w
            .entries
            .iter()
            .find(|e| e.meta.folder.as_deref() == Some("Essays"))
            .map(|e| e.id.clone())
            .expect("the Essays folder");
        let row = w
            .more_bounds
            .borrow()
            .get(&format!("doc-{essays}"))
            .copied()
            .expect("the folder row is drawn");
        (parking, row)
    });
    ws.update_in(cx, |w, window, cx| w.open(&parking, window, cx));
    draw(cx, &ws, (1440., 900.));

    // the arrow keys walk to another row first, as in the QA run. The folder's name opens its
    // page now (QA 55 item 1), so Back returns to the note before F6.
    cx.simulate_click(
        gpui::point(essays_row.left() - px(60.), essays_row.center().y),
        gpui::Modifiers::none(),
    );
    cx.simulate_keystrokes("down");
    draw(cx, &ws, (1440., 900.));
    let walked = ws.read_with(cx, |w, _| w.tree_cursor.clone());
    assert_ne!(
        walked.as_deref(),
        Some(parking.as_str()),
        "the cursor was moved off the open note"
    );
    ws.update_in(cx, |w, window, cx| {
        w.go(crate::nav_history::Dir::Back, window, cx)
    });
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));

    // back into the note, then F6
    cx.simulate_click(gpui::point(px(700.), px(420.)), gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    cx.simulate_keystrokes("f6");
    draw(cx, &ws, (1440., 900.));
    let lit = cx
        .debug_bounds("sidebar-label-focused")
        .expect("the cursor row is ringed");
    let open_row = ws.read_with(cx, |w, _| {
        w.more_bounds
            .borrow()
            .get(&format!("doc-{parking}"))
            .copied()
    });
    let open_row = open_row.expect("the open note's row is drawn");
    assert!(
        (f32::from(lit.center().y) - f32::from(open_row.center().y)).abs() < 4.,
        "F6 rings the open note's row, not the walked one: {} vs {}",
        f32::from(lit.center().y),
        f32::from(open_row.center().y)
    );

    // the second F6 leaves the tree: no ring, the header has the keys
    cx.simulate_keystrokes("f6");
    draw(cx, &ws, (1440., 900.));
    assert!(
        cx.debug_bounds("sidebar-label-focused").is_none(),
        "the tree's ring is gone"
    );
    let header = cx.update(|window, cx| {
        ws.read_with(cx, |w, _| {
            (
                w.parts.header.contains_focused(window, cx),
                w.tree_lit.clone(),
            )
        })
    });
    assert!(header.0, "the header part has the keys");
    assert_eq!(header.1, None, "and the tree shows no lit row");
}

/// QA 49 B10: a portrait tablet (820) keeps the scope in the Graph's top bar, as the desktop
/// does; the phone's scope lives in its filter sheet.
#[gpui::test]
fn the_tablet_graph_top_bar_keeps_the_scope(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    ws.update(cx, |w, cx| {
        w.sidebar_open = true;
        w.sidebar_auto_hidden = false;
        w.gx_open(Mode::Graph, cx);
    });
    draw(cx, &ws, (820., 1100.));
    let b = cx
        .debug_bounds("gx-scope")
        .expect("the scope in the tablet's top bar");
    assert!(f32::from(b.size.width) > 20., "a real button: {b:?}");
    draw(cx, &ws, (1440., 900.));
    assert!(
        cx.debug_bounds("gx-scope").is_some(),
        "the desktop's scope, where it always was"
    );
    draw(cx, &ws, (390., 844.));
    assert!(
        cx.debug_bounds("gx-scope").is_none(),
        "the phone's scope is in its filter sheet, not the bar"
    );
}

/// QA 48 C17: a scope names exactly the notes it singles out. The drawn canvas is read, not the
/// scene's plan: every note in the folder is named, and a note outside it is not.
#[gpui::test]
fn a_scoped_folder_names_its_notes_and_no_others(cx: &mut TestAppContext) {
    let mut files: Vec<(String, String)> = (1..=6)
        .map(|i| {
            let links: Vec<String> = (1..=6)
                .filter(|j| *j != i)
                .map(|j| format!("[[S{j}]]"))
                .collect();
            (
                format!("Snailbox/S{i}"),
                format!("# S{i}\n\nA note in the folder. {}\n", links.join(" ")),
            )
        })
        .collect();
    files.push((
        "Cities/C1".to_owned(),
        "# C1\n\nA note outside the scope. [[S1]]\n".to_owned(),
    ));
    let (ws, cx) = open_files(cx, &files);
    draw(cx, &ws, (1440., 900.));
    // The Graph always names its selected note, even outside the scope, so open a note inside the
    // folder first: which entry `open_files` leaves open depends on the library's modified-time
    // order (the test writes C1 last), and a selected C1 would be named with the scope on.
    let inside = ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .find(|e| e.title == "S1")
            .map(|e| e.id.clone())
            .expect("S1 is listed")
    });
    ws.update_in(cx, |w, window, cx| w.open(&inside, window, cx));
    draw(cx, &ws, (1440., 900.));
    ws.update(cx, |w, cx| w.gx_open(Mode::Graph, cx));
    draw_graph_until_ready(cx, &ws, (1440., 900.));
    ws.update(cx, |w, cx| {
        w.gx.scope.scope = crate::delu_graph::ui::scope::Scope::Folder("Snailbox".to_owned());
        if let Some(canvas) = w.gx.canvas.clone() {
            canvas.update(cx, |_, cx| cx.notify());
        }
        cx.notify();
    });
    // The canvas repaints on the Workspace's next frame; a fixed two draws read the frame from
    // before the scope change on a loaded machine (QA 49: a fixed number of draws is not a
    // wait). Draw until the painted labels are the scope's, bounded.
    let names_scope = |labels: &[String]| {
        (1..=6).all(|i| labels.iter().any(|l| l == &format!("S{i}")))
            && !labels.iter().any(|l| l == "C1")
    };
    let mut labels = Vec::new();
    for _ in 0..200 {
        draw(cx, &ws, (1440., 900.));
        // `draw` only marks the window dirty; a frame that really renders is what the canvas
        // reads its scope in. `window.refresh()` disables the cached region for this draw, so
        // the labels read below come from after the scope change, not the frame before it.
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
        labels = ws.read_with(cx, |w, cx| {
            w.gx.canvas
                .as_ref()
                .map(|c| c.read(cx).painted_labels())
                .unwrap_or_default()
        });
        if names_scope(&labels) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    for i in 1..=6 {
        assert!(
            labels.iter().any(|l| l == &format!("S{i}")),
            "S{i} is drawn: {labels:?}"
        );
    }
    assert!(
        !labels.iter().any(|l| l == "C1"),
        "a note outside the scope is not named: {labels:?}"
    );
}

/// QA 51 F3: the loose-notes list follows the Graph's scope, as the canvas does: a narrowed
/// Graph names only the loose notes it keeps.
#[gpui::test]
fn the_loose_list_follows_the_graph_scope(cx: &mut TestAppContext) {
    let files = [
        ("Essays/A".to_owned(), "# A\n\n[[B]]\n".to_owned()),
        ("Essays/B".to_owned(), "# B\n\nSee [[A]].\n".to_owned()),
        (
            "Essays/Loose in".to_owned(),
            "# Loose in\n\nAlone.\n".to_owned(),
        ),
        (
            "Inbox/Loose out".to_owned(),
            "# Loose out\n\nAlone.\n".to_owned(),
        ),
    ];
    let (ws, cx) = open_files(cx, &files);
    draw(cx, &ws, (1440., 900.));
    ws.update(cx, |w, cx| w.gx_open(Mode::Graph, cx));
    draw_graph_until_ready(cx, &ws, (1440., 900.));
    let rows = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| {
        ws.read_with(cx, |w, _| {
            let scene = w.gx.scene.clone().expect("the scene");
            let mut p: Vec<String> = w
                .gx_loose_rows(&scene)
                .iter()
                .map(|r| r.path.clone())
                .collect();
            p.sort();
            p
        })
    };
    assert_eq!(
        rows(&ws, cx),
        ["Essays/Loose in.md", "Inbox/Loose out.md"],
        "no scope names every loose note"
    );
    ws.update(cx, |w, cx| {
        w.gx.scope.scope = crate::delu_graph::ui::scope::Scope::Folder("Essays".to_owned());
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        rows(&ws, cx),
        ["Essays/Loose in.md"],
        "the scope narrows the loose list too"
    );
}

/// QA 48 C12: the margin card's earlier note is drawn with its date when the library's file has
/// one (the bundled fixture had lost it; the browser keeps a saved copy across builds, which the
/// sample refresh in web.rs replaces). The drawn source line is asserted, not the lookup.
#[gpui::test]
fn a_dated_margin_source_is_drawn_with_its_date(cx: &mut TestAppContext) {
    let note = "# In defence of boring software\n\nPick the dull tool and keep it for ten years.\n";
    let annotation = r#"{"type":"created","event_id":"ev1","at":1,"annotation":{"id":"01QA48CARD00000000000000001","note_id":"01QA48SELF","kind":"contradiction","by":"ai","anchor":{"exact":"Pick the dull tool and keep it for ten years.","prefix":"","suffix":"","start":36,"end":85},"title":"Contradicts an earlier note","body":"Both can be true.","severity":"medium","state":"open","at":1,"updated_at":1,"model":"mock","sources":[{"note_id":"01QA48SRC","block_id":"b1","quote":"I kept the tool for six weeks."}]}}"#;
    let files = [
        (
            "Essays/In defence of boring software".to_owned(),
            format!("---\nid: 01QA48SELF\n---\n{note}"),
        ),
        (
            "Essays/Why I quit tracking habits".to_owned(),
            "---\nid: 01QA48SRC\ncreated: 2026-09-19\n---\n# Why I quit tracking habits\n\nI kept the tool for six weeks.\n"
                .to_owned(),
        ),
        (
            ".delu/annotations/01QA48SELF.jsonl".to_owned(),
            format!("{annotation}\n"),
        ),
    ];
    let (ws, cx) = open_files(cx, &files);
    let id = ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .find(|e| e.title == "In defence of boring software")
            .map(|e| e.id.clone())
            .expect("the note")
    });
    ws.update_in(cx, |w, window, cx| w.open(&id, window, cx));
    for _ in 0..3 {
        draw(cx, &ws, (1440., 900.));
    }
    assert!(
        cx.debug_bounds("margin-source-dated").is_some(),
        "the card's earlier note is drawn with its date"
    );
}

/// UTF-16LE with its BOM: `FF FE` is invalid UTF-8, so the library refuses the file
/// (`docs/design/non-utf8-warning.md` §1).
fn utf16(text: &str) -> Vec<u8> {
    let mut out = vec![0xff, 0xfe];
    for u in text.encode_utf16() {
        out.extend_from_slice(&u.to_le_bytes());
    }
    out
}

/// [`open_files_with`] over bytes: a non-UTF-8 note is not a `String`.
fn open_bytes_with<'a>(
    cx: &'a mut TestAppContext,
    files: &[(&str, &[u8])],
    open_first: bool,
) -> (Entity<Workspace>, &'a mut VisualTestContext) {
    crate::test_state::fresh(cx);
    let dir =
        std::env::temp_dir().join(format!("delu-voice-test-{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(&dir).expect("temp library");
    for (name, bytes) in files {
        let path = dir.join(name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("folder");
        }
        std::fs::write(path, bytes).expect("note");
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
    if open_first {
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
    }
    (ws, cx)
}

/// A refused file is in the snapshot the rows read, the sidebar and the phone library draw
/// with it, its row opens the explanation rather than a document, and its bytes never move.
#[gpui::test]
fn a_refused_file_is_badged_and_opens_the_explanation(cx: &mut TestAppContext) {
    let (ws, cx) = open_bytes_with(
        cx,
        &[
            (
                "Parking.md",
                b"# Parking\n\nCities copy the same parking quota.\n",
            ),
            ("Essays/Draft.md", &utf16("# Draft\n")),
        ],
        true,
    );
    let (path, before) = ws.read_with(cx, |w, _| {
        assert_eq!(w.refused.len(), 1, "{:?}", w.refused);
        assert_eq!(w.refused[0].rel, "Essays/Draft.md");
        let p = w.refused[0].path.clone();
        let bytes = std::fs::read(&p).expect("the refused file");
        (p, bytes)
    });
    assert_eq!(before, utf16("# Draft\n"));
    // The desktop tree draws with the group in it (§2), and its click opens the dialog.
    draw(cx, &ws, (1360., 900.));
    assert!(
        cx.debug_bounds("refused-row").is_some(),
        "the refused row is drawn"
    );
    ws.update_in(cx, |w, _window, cx| {
        let current = w.current.clone();
        w.open_refused(&path, cx);
        assert_eq!(w.refused_dialog.as_deref(), Some(path.as_path()));
        // §4.2: the page behind it does not change.
        assert_eq!(w.current, current);
    });
    // The dialog draws over the page without a GPUI debug assert, then closes back to it.
    draw(cx, &ws, (1360., 900.));
    ws.update(cx, |w, cx| {
        w.close_refused(cx);
        assert!(w.refused_dialog.is_none());
    });
    // The phone's library draws too, with the group at the end of its list. The layout must be
    // Compact before the view changes: at a wider one `shell_home` reopens a note on the next
    // frame, and the phone library is never drawn.
    draw(cx, &ws, (390., 844.));
    ws.update(cx, |w, cx| {
        w.view = View::Default;
        w.mobile.drawer = false;
        // A sidebar open in a narrow window widens it (`render_root`): the phone's library has none.
        w.sidebar_open = false;
        w.sidebar_auto_hidden = false;
        cx.notify();
    });
    draw(cx, &ws, (390., 844.));
    assert!(
        cx.debug_bounds("refused-row").is_some(),
        "the phone row is drawn"
    );
    assert!(
        cx.debug_bounds("refused-sentence").is_some(),
        "the phone's sentence is drawn"
    );
    assert_eq!(std::fs::read(&path).expect("still there"), before);
    assert_eq!(
        delu_doc::not_utf8::NOT_UTF8_LABEL,
        "Not UTF-8 — left untouched"
    );
    // Owner decision 3: the folder's own page shows the group too.
    let folder = ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .find(|e| e.meta.rel == "Essays")
            .map(|e| e.id.clone())
            .expect("the folder is listed")
    });
    ws.update_in(cx, |w, window, cx| w.open(&folder, window, cx));
    draw(cx, &ws, (1360., 900.));
    assert!(
        cx.debug_bounds("folder-refusals").is_some(),
        "the folder page shows the group"
    );
    assert_eq!(std::fs::read(&path).expect("still there"), before);
}

/// The notice is one toast per file per window session, and one toast for a batch (§3).
#[gpui::test]
fn the_notice_is_shown_once_per_file(cx: &mut TestAppContext) {
    let (ws, cx) = open_bytes_with(
        cx,
        &[
            ("Parking.md", b"# Parking\n"),
            ("Draft.md", &utf16("Draft")),
        ],
        true,
    );
    let count = |cx: &mut TestAppContext| {
        let shown = cx.update(crate::design::toast::titles);
        shown
            .iter()
            .filter(|t| *t == delu_doc::not_utf8::NOT_UTF8_LABEL)
            .count()
    };
    assert_eq!(count(cx), 1, "the first list announces it");
    // A second list with the same file says nothing new.
    ws.update(cx, |w, cx| {
        w.entries.set(w.store.list());
        w.sort();
        w.refresh_refusals(cx);
    });
    cx.run_until_parked();
    assert_eq!(count(cx), 1);
    // A second refused file is a second announcement.
    let dir = ws.read_with(cx, |w, _| w.refused[0].path.parent().unwrap().to_path_buf());
    std::fs::create_dir_all(dir.join("Letters")).expect("folder");
    std::fs::write(dir.join("Letters/Old.md"), utf16("Old")).expect("second refusal");
    ws.update(cx, |w, cx| {
        w.entries.set(w.store.list());
        w.sort();
        w.refresh_refusals(cx);
    });
    cx.run_until_parked();
    assert_eq!(ws.read_with(cx, |w, _| w.refused.len()), 2);
    assert_eq!(count(cx), 2);
}

/// Opening a refused id (a stale wikilink, a kept row) lands on the explanation, not the
/// editor; the open note stays.
#[gpui::test]
fn try_open_on_a_refused_note_does_not_open_it(cx: &mut TestAppContext) {
    let (ws, cx) = open_bytes_with(
        cx,
        &[
            ("Parking.md", b"# Parking\n"),
            ("Draft.md", &utf16("Draft")),
        ],
        false,
    );
    let (id, path, before, current) = ws.read_with(cx, |w, _| {
        let f = &w.refused[0];
        (
            f.id.clone(),
            f.path.clone(),
            std::fs::read(&f.path).unwrap(),
            w.current.clone(),
        )
    });
    let opened = ws.update_in(cx, |w, window, cx| w.try_open(&id, window, cx));
    assert!(!opened);
    ws.read_with(cx, |w, _| {
        assert_eq!(w.current, current, "nothing was opened instead");
        assert_eq!(w.refused_dialog.as_deref(), Some(path.as_path()));
    });
    assert_eq!(std::fs::read(&path).unwrap(), before);
}

/// A note open while its file turns non-UTF-8: read-only, the unsaved text in 版本历史, and
/// no save — ⌘S or otherwise — writes over the other program's bytes.
#[gpui::test]
fn an_open_note_that_turns_utf16_goes_read_only(cx: &mut TestAppContext) {
    let (ws, cx) = open_bytes_with(
        cx,
        &[(
            "Parking.md",
            b"# Parking\n\nCities copy the same parking quota.\n",
        )],
        true,
    );
    cx.simulate_keystrokes("x");
    cx.run_until_parked();
    ws.read_with(cx, |w, _| assert!(w.unsaved, "a change is pending"));
    let path = ws.read_with(cx, |w, _| {
        w.current
            .as_deref()
            .and_then(|id| w.store.file_path(id))
            .expect("the open note's file")
    });
    let bytes = utf16("Parking");
    std::fs::write(&path, &bytes).expect("another program wrote it");
    // Even a save asked for now (`flush`) refuses: nothing is written.
    assert!(ws.update(cx, |w, cx| w.flush(cx)));
    ws.read_with(cx, |w, cx| {
        let ed = w.editor.as_ref().expect("the note is open").read(cx);
        assert!(ed.read_only && ed.locked, "the editor is read only");
        assert!(!w.unsaved, "the buffer is parked, not pending");
        let id = w.current.clone().unwrap();
        let versions = w.store.with(Some(&id), |s| Ok(s.versions(&id))).unwrap();
        assert!(!versions.is_empty(), "the unsaved text is in 版本历史");
        assert!(w.refused.iter().any(|f| f.id == id));
    });
    assert_eq!(
        std::fs::read(&path).unwrap(),
        bytes,
        "the file is untouched"
    );
    // The watcher's look lands on the same place, and says so once.
    let settled = ws.update(cx, |w, cx| w.refresh_external(None, cx));
    assert!(!settled);
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
    let shown = cx.update(|_, cx| crate::design::toast::titles(cx));
    assert!(
        shown
            .iter()
            .any(|t| t == delu_doc::not_utf8::NOT_UTF8_LABEL),
        "{shown:?}"
    );
}

/// The phone's row says the whole sentence under the path; the tablet's (the drawer) shows the
/// compact badge (§2.2).
#[gpui::test]
fn the_phone_row_says_the_whole_sentence(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_bytes_with(
        cx,
        &[
            ("Parking.md", b"# Parking\n"),
            ("Draft.md", &utf16("Draft")),
        ],
        true,
    );
    // Compact first (at a wider layout `shell_home` reopens a note when the view changes), then
    // the library screen, which is the phone's home.
    draw(cx, &ws, (390., 844.));
    ws.update(cx, |w, cx| {
        w.view = View::Default;
        w.mobile.drawer = false;
        // A sidebar open in a narrow window widens it (`render_root`): the phone's library has none.
        w.sidebar_open = false;
        w.sidebar_auto_hidden = false;
        cx.notify();
    });
    draw(cx, &ws, (390., 844.));
    assert!(
        cx.debug_bounds("refused-sentence").is_some(),
        "the phone's second line is the sentence"
    );
    // The layout change itself closes the drawer, so it settles first; then the drawer opens over
    // the page, which is where the tablet's rows are.
    draw(cx, &ws, (820., 1100.));
    ws.update(cx, |w, cx| {
        w.mobile.drawer = true;
        w.sidebar_open = false;
        w.sidebar_auto_hidden = false;
        cx.notify();
    });
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(600));
    cx.run_until_parked();
    draw(cx, &ws, (820., 1100.));
    assert!(
        cx.debug_bounds("refused-badge").is_some(),
        "the tablet row's badge is compact"
    );
}

/// The refused group takes the sidebar's keyboard cursor on the desktop and in the drawer:
/// the arrows reach it, Enter opens the explanation, Esc closes it (§2.3).
#[gpui::test]
fn the_refused_row_takes_the_sidebar_keys(cx: &mut TestAppContext) {
    let (ws, cx) = open_bytes_with(
        cx,
        &[
            ("Parking.md", b"# Parking\n"),
            ("Draft.md", &utf16("Draft")),
        ],
        true,
    );
    let key = ws.read_with(cx, |w, _| crate::tree_keys::refused_key(&w.refused[0]));
    let path = ws.read_with(cx, |w, _| w.refused[0].path.clone());
    ws.update(cx, |w, cx| {
        w.sidebar_open = true;
        w.sidebar_auto_hidden = false;
        cx.notify();
    });
    draw(cx, &ws, (1360., 900.));
    // F6's route: the keys on the sidebar, the cursor on the open note's row.
    assert!(ws.update_in(cx, |w, window, cx| w.enter_tree(window, cx)));
    draw(cx, &ws, (1360., 900.));
    // End goes to the group after the tree; its row is ringed while the keys are here.
    cx.simulate_keystrokes("end");
    draw(cx, &ws, (1360., 900.));
    ws.read_with(cx, |w, _| {
        assert_eq!(w.tree_cursor.as_deref(), Some(key.as_str()));
        assert_eq!(w.tree_lit.as_deref(), Some(key.as_str()));
    });
    assert!(
        cx.debug_bounds("sidebar-label-focused").is_some(),
        "the refused row is ringed"
    );
    // Enter: the explanation, with the page behind it unchanged.
    let current = ws.read_with(cx, |w, _| w.current.clone());
    cx.simulate_keystrokes("enter");
    draw(cx, &ws, (1360., 900.));
    ws.read_with(cx, |w, _| {
        assert_eq!(w.refused_dialog.as_deref(), Some(path.as_path()));
        assert_eq!(w.current, current);
    });
    // Esc, with the dialog's keys, closes it back to the row.
    cx.simulate_keystrokes("escape");
    draw(cx, &ws, (1360., 900.));
    ws.read_with(cx, |w, _| assert!(w.refused_dialog.is_none()));
    // The drawer has the same rows and the same keys. The layout change itself closes the
    // drawer, so it settles first; then it opens over the page. A tablet is a finger even though
    // the test window's pointer is a mouse.
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, true));
    draw(cx, &ws, (820., 1100.));
    ws.update(cx, |w, cx| {
        w.mobile.drawer = true;
        w.sidebar_open = false;
        w.sidebar_auto_hidden = false;
        cx.notify();
    });
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(600));
    cx.run_until_parked();
    draw(cx, &ws, (820., 1100.));
    assert!(ws.update_in(cx, |w, window, cx| w.enter_tree(window, cx)));
    draw(cx, &ws, (820., 1100.));
    cx.simulate_keystrokes("end");
    draw(cx, &ws, (820., 1100.));
    ws.read_with(cx, |w, _| {
        assert_eq!(w.tree_cursor.as_deref(), Some(key.as_str()));
        assert_eq!(w.tree_lit.as_deref(), Some(key.as_str()));
    });
    assert!(
        cx.debug_bounds("touch-row-ring").is_some(),
        "the drawer's refused row is ringed"
    );
    cx.simulate_keystrokes("enter");
    draw(cx, &ws, (820., 1100.));
    ws.read_with(cx, |w, _| {
        assert_eq!(w.refused_dialog.as_deref(), Some(path.as_path()))
    });
    cx.simulate_keystrokes("escape");
    draw(cx, &ws, (820., 1100.));
    ws.read_with(cx, |w, _| assert!(w.refused_dialog.is_none()));
}

// ---- the consent sheet, the hold and its banner (privacy UX B8)

/// A note open, a remote provider picked, and a key in a throwaway store: the hold is real.
#[cfg(not(target_family = "wasm"))]
fn ready_remote_as(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    provider: crate::delu_settings::Provider,
) {
    cx.update(|_, app| {
        crate::delu_settings::use_test_secrets(app);
        crate::delu_settings::save_test_key(app, provider, "sk-test-000000000000");
    });
    ws.update(cx, |w, cx| {
        w.set_pref(
            |p| {
                p.reader.provider = provider;
                p.reader.model.clear();
                p.reader.confirmed.clear();
            },
            cx,
        );
    });
}

fn ready_remote(ws: &Entity<Workspace>, cx: &mut VisualTestContext) {
    ready_remote_as(ws, cx, crate::delu_settings::Provider::Anthropic);
}

fn consent_open(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> bool {
    let id = ws.entity_id();
    cx.update(|_, app| crate::delu_consent::is_open(app, id))
}

fn consent_pending(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> Option<crate::delu_consent::Action> {
    let id = ws.entity_id();
    cx.update(|_, app| crate::delu_consent::pending(app, id))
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

#[gpui::test]
fn the_settings_cadence_reads_held_and_offers_review(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1360., 900.));
    ready_remote(&ws, cx);
    ws.update(cx, |w, cx| {
        w.open_settings(crate::settings::Page::Reader, cx)
    });
    for s in SIZES {
        draw(cx, &ws, s);
        assert!(
            cx.debug_bounds("cadence-held").is_some(),
            "{s:?}: the held hint is drawn"
        );
    }
}

/// A counting `MockLlm` and `ReplayHttp` behind the bridge's Egress, so a run or a Jev call shows.
#[cfg(not(target_family = "wasm"))]
fn fake_bridge_http(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> (std::sync::Arc<delu_ai::MockLlm>, delu_ports::ReplayHttp) {
    use std::sync::Arc;

    let mock = Arc::new(delu_ai::MockLlm::new());
    let http = delu_ports::ReplayHttp::new();
    let shared: Arc<dyn delu_ai::LlmClient + Send + Sync> = mock.clone();
    let client = crate::delu_egress::Egress::with_fake_llm_http(shared, http.clone(), true);
    let hold = client.test_hold();
    let built = crate::delu_egress::Built {
        client: delu_reader::SharedLlm::new(client),
        model: delu_ai::ModelRef {
            provider: delu_ai::ProviderKind::Anthropic,
            model: "claude-haiku-5-5".into(),
        },
        mock: false,
        refusal: None,
        hold: hold.clone(),
    };
    ws.update(cx, |w, _| {
        let bridge = w.reader.bridge.as_mut().expect("the note has a bridge");
        bridge.set_client(&built);
        w.reader.mock = false;
        w.reader.refusal = None;
        w.reader.llm = Some((built.client.clone(), built.model.clone()));
        w.reader.hold = Some(hold);
        assert!(w.reader.consent_held);
    });
    (mock, http)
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

/// A new callout keeps the writer's last colours but not a remembered glyph:
/// the pear `!` is the default, a picked emoji stays with its callout.
#[gpui::test]
fn new_callouts_keep_the_last_colour_but_not_the_last_emoji(cx: &mut TestAppContext) {
    use crate::model::BlockKind;
    let (ws, cx) = open_with_note(cx);
    let kind = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| {
        ws.read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note is open")
                .read(cx)
                .new_callout_kind()
        })
    };
    crate::editor::emoji::save_callout(None, None, Some("💡"));
    assert_eq!(
        kind(&ws, cx),
        BlockKind::Callout {
            emoji: "!".into(),
            bg: None,
            border: None,
            text_color: None,
            md: Some("note".into()),
        },
        "plain, with the pear glyph"
    );
    crate::editor::emoji::save_callout(Some("light-blue"), Some("blue"), None);
    assert_eq!(
        kind(&ws, cx),
        BlockKind::Callout {
            emoji: "!".into(),
            bg: Some(crate::model::ColorName("light-blue".into())),
            border: Some(crate::model::ColorName("blue".into())),
            text_color: None,
            md: Some("note".into()),
        },
        "the last colours are kept"
    );
    crate::editor::emoji::save_callout(None, None, None);
}

/// Typing `[[` opens the link picker, Enter makes a wiki chip, and Esc leaves
/// the raw text; the phone toolbar's `[[` key takes the same path.
#[gpui::test]
fn typing_double_bracket_opens_the_link_picker(cx: &mut TestAppContext) {
    use crate::editor::links::MentionKind;
    use delu_doc::editor::core::{Pos, Selection};
    let (ws, cx) = open_library(cx, &["Ideas", "Parking"]);
    let parking = ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .find(|e| e.title == "Parking")
            .map(|e| e.id.clone())
            .expect("Parking is listed")
    });
    cx.update(|window, cx| ws.update(cx, |w, cx| w.open(&parking, window, cx)));
    draw(cx, &ws, (1360., 900.));
    let ed = ws.read_with(cx, |w, _| w.editor.clone().expect("the note is open"));
    let caret = |ed: &Entity<crate::editor::view::Editor>, cx: &mut VisualTestContext| {
        ed.update(cx, |e, cx| {
            let b = e.core.units()[1].id;
            let end = e.core.len_of(b);
            e.core.sel = Selection::caret(Pos::new(b, end));
            cx.notify();
        });
        cx.update(|window, cx| window.focus(&ed.read(cx).focus.clone(), cx));
    };
    caret(&ed, cx);
    cx.simulate_input("[[");
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        assert!(
            e.mention
                .as_ref()
                .is_some_and(|m| m.kind == MentionKind::Wiki),
            "the picker is open"
        );
    });
    cx.simulate_keystrokes("enter");
    let (text, link) = ed.read_with(cx, |e, _| {
        let t = e.core.text_of(e.core.units()[1].id).expect("text");
        (
            t.text.clone(),
            t.spans()
                .find_map(|(_, m)| m.link.clone())
                .expect("the link mark"),
        )
    });
    assert!(text.ends_with("Ideas"), "{text}");
    assert_eq!(link, "delu-wiki:Ideas", "the writer's mark");

    // Esc leaves the raw query, and the next parse can chipify it.
    caret(&ed, cx);
    cx.simulate_input("[[Park");
    cx.simulate_keystrokes("escape");
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        assert!(e.mention.is_none(), "Esc closed the picker");
        let t = e.core.text_of(e.core.units()[1].id).expect("text");
        assert!(t.text.ends_with("[[Park"), "{}", t.text);
    });

    // The phone toolbar's `[[` key opens the same picker.
    cx.update(|window, cx| {
        let ed = ed.clone();
        ed.update(cx, |e, cx| e.touch_insert("[[", window, cx));
    });
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        assert!(
            e.mention
                .as_ref()
                .is_some_and(|m| m.kind == MentionKind::Wiki),
            "the touch key opens the picker"
        );
    });
}

/// The selection bar puts Highlight and Note first (DESIGN.md §7), fits at
/// 1000, and a click on the top bar puts it away while the selection stays.
#[gpui::test]
fn the_selection_bar_starts_with_highlight_and_note(cx: &mut TestAppContext) {
    use gpui::{Modifiers, point};
    let (ws, cx) = open_with_text(
        cx,
        "# Parking\n\nCities copy the same parking quota from each other.\n",
    );
    draw(cx, &ws, (1440., 900.));
    cx.update(|window, cx| {
        let ed = ws.read(cx).editor.clone().expect("the note is open");
        window.focus(&ed.read(cx).focus.clone(), cx);
    });
    select_words(&ws, cx, "parking quota");
    draw(cx, &ws, (1440., 900.));
    let hl = cx
        .debug_bounds("tb-highlight")
        .expect("Highlight on the bar");
    let note = cx.debug_bounds("tb-note").expect("Note on the bar");
    assert!(
        hl.origin.x < note.origin.x,
        "Highlight, then Note: {hl:?} {note:?}"
    );
    draw(cx, &ws, (1000., 900.));
    let hl = cx
        .debug_bounds("tb-highlight")
        .expect("Highlight fits at 1000");
    assert!(
        hl.right() <= px(1000.),
        "the bar stays inside the pane: {hl:?}"
    );
    // A press on the top bar hides the bar; the words stay selected.
    let before = ws.read_with(cx, note_place);
    cx.simulate_click(point(px(500.), px(6.)), Modifiers::none());
    draw(cx, &ws, (1000., 900.));
    assert!(
        cx.debug_bounds("tb-highlight").is_none(),
        "the bar went with the click"
    );
    assert_eq!(ws.read_with(cx, note_place), before);
}

/// The annotations of one kind on the open note, as their stored quotes.
fn quotes_of_kind(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    kind: delu_annot::Kind,
) -> Vec<String> {
    ws.read_with(cx, |w, _| {
        let path = w.reader.path.clone().expect("a note is open");
        w.reader
            .bridge
            .as_ref()
            .expect("bridge")
            .annotations(&path)
            .into_iter()
            .filter(|a| a.kind == kind)
            .map(|a| a.anchor.exact)
            .collect()
    })
}

/// The block and bytes of `words` in the editor, for the paint probe.
fn block_range_of(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    words: &str,
) -> (u64, std::ops::Range<usize>) {
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        let mut found = None;
        e.core.doc.for_each_block(|b| {
            if found.is_none()
                && let Some(i) = b.text.text.find(words)
            {
                found = Some((b.id.0, i..i + words.len()));
            }
        });
        found.expect("the words are in a block")
    })
}

/// Both doors to Highlight — a real press on the bar and ⌘⇧Y — must put a fill over the
/// selection, and a second press on the same words takes it off. The spec's R12a–c.
#[gpui::test]
fn the_highlight_button_and_key_both_highlight_the_selection(cx: &mut TestAppContext) {
    use delu_annot::Kind;
    let mut prefs = crate::settings::prefs();
    prefs.reader.provider = crate::delu_settings::Provider::Mock;
    crate::settings::set_prefs_for_test(prefs);
    let (ws, cx) = open_with_text(
        cx,
        "# Parking\n\nCities copy the same parking quota from each other.\n",
    );
    draw(cx, &ws, (1440., 900.));
    let focus_editor = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            let ed = ws.read(cx).editor.clone().expect("the note");
            window.focus(&ed.read(cx).focus.clone(), cx);
        });
    };
    focus_editor(cx);
    select_words(&ws, cx, "parking quota");
    draw(cx, &ws, (1440., 900.));
    let at = cx
        .debug_bounds("tb-highlight")
        .expect("the bar's Highlight key")
        .center();
    cx.simulate_click(at, gpui::Modifiers::none());
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        quotes_of_kind(&ws, cx, Kind::Highlight),
        vec!["parking quota".to_owned()],
        "a press on the bar highlights the selection"
    );
    ws.read_with(cx, |w, _| {
        assert_eq!(
            w.reader.error(),
            None,
            "the action has nothing to complain of"
        )
    });
    let (block, range) = block_range_of(&ws, cx, "parking quota");
    crate::editor::text::deco_probe::start();
    draw(cx, &ws, (1440., 900.));
    let deco = crate::editor::text::deco_probe::take();
    assert!(
        deco.iter()
            .any(|(id, k, r, _, _)| *id == block && *k == "mark" && *r == range),
        "the fill is painted on the selected glyphs: {deco:?}"
    );

    // The same words on the key take the highlight back off.
    focus_editor(cx);
    select_words(&ws, cx, "parking quota");
    cx.simulate_keystrokes("cmd-shift-y");
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    assert!(
        quotes_of_kind(&ws, cx, Kind::Highlight).is_empty(),
        "a second press toggles it off"
    );

    // And the key on its own adds it, with the same clean error surface.
    focus_editor(cx);
    select_words(&ws, cx, "parking quota");
    cx.simulate_keystrokes("cmd-shift-y");
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        quotes_of_kind(&ws, cx, Kind::Highlight),
        vec!["parking quota".to_owned()],
        "⌘⇧Y highlights the selection"
    );
    ws.read_with(cx, |w, _| assert_eq!(w.reader.error(), None));
}

/// A selection that overlaps a highlight only adds the words that were not already covered.
/// `plan_highlight` has always known this; the writer used to skip every sliced portion.
#[gpui::test]
fn highlighting_a_selection_that_overlaps_a_highlight_adds_the_gaps(cx: &mut TestAppContext) {
    use delu_annot::Kind;
    let mut prefs = crate::settings::prefs();
    prefs.reader.provider = crate::delu_settings::Provider::Mock;
    crate::settings::set_prefs_for_test(prefs);
    let (ws, cx) = open_with_text(
        cx,
        "# Parking\n\nCities copy the same parking quota from each other.\n",
    );
    draw(cx, &ws, (1440., 900.));
    select_words(&ws, cx, "parking quota");
    cx.update(|window, cx| ws.update(cx, |w, cx| w.reader_highlight(window, cx)));
    cx.run_until_parked();
    assert_eq!(
        quotes_of_kind(&ws, cx, Kind::Highlight),
        vec!["parking quota"]
    );

    select_words(&ws, cx, "quota from");
    cx.update(|window, cx| ws.update(cx, |w, cx| w.reader_highlight(window, cx)));
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    let mut quotes = quotes_of_kind(&ws, cx, Kind::Highlight);
    quotes.sort();
    assert_eq!(
        quotes,
        vec!["from".to_owned(), "parking quota".to_owned()],
        "only the uncovered words are added"
    );
    ws.read_with(cx, |w, _| assert_eq!(w.reader.error(), None));
}

/// The editor's selection is plain text; the mirror holds Markdown. An anchor written from
/// inline marks must quote what reads, not the syntax characters around it.
#[gpui::test]
fn a_selection_that_reads_plain_gets_a_plain_anchor(cx: &mut TestAppContext) {
    use delu_annot::Kind;
    let mut prefs = crate::settings::prefs();
    prefs.reader.provider = crate::delu_settings::Provider::Mock;
    crate::settings::set_prefs_for_test(prefs);
    let (ws, cx) = open_with_text(
        cx,
        "# Parking\n\nCities copy the same *parking quota* from each other.\n",
    );
    draw(cx, &ws, (1440., 900.));
    select_words(&ws, cx, "parking quota from");
    cx.update(|window, cx| ws.update(cx, |w, cx| w.reader_highlight(window, cx)));
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        quotes_of_kind(&ws, cx, Kind::Highlight),
        vec!["parking quota from".to_owned()],
        "the anchor quotes the words as they read"
    );
    ws.read_with(cx, |w, _| assert_eq!(w.reader.error(), None));
}

/// Note goes through the same two doors and the same error surface as Highlight (owner's F1
/// scope): the bar and ⌘⇧K each add one margin note on the selection.
#[gpui::test]
fn the_note_button_and_key_both_add_a_margin_note(cx: &mut TestAppContext) {
    use delu_annot::Kind;
    let mut prefs = crate::settings::prefs();
    prefs.reader.provider = crate::delu_settings::Provider::Mock;
    crate::settings::set_prefs_for_test(prefs);
    let (ws, cx) = open_with_text(
        cx,
        "# Parking\n\nCities copy the same parking quota from each other.\n",
    );
    draw(cx, &ws, (1440., 900.));
    cx.update(|window, cx| {
        let ed = ws.read(cx).editor.clone().expect("the note");
        window.focus(&ed.read(cx).focus.clone(), cx);
    });
    select_words(&ws, cx, "parking quota");
    draw(cx, &ws, (1440., 900.));
    let at = cx
        .debug_bounds("tb-note")
        .expect("the bar's Note key")
        .center();
    cx.simulate_click(at, gpui::Modifiers::none());
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        quotes_of_kind(&ws, cx, Kind::Comment),
        vec!["parking quota".to_owned()],
        "a press on the bar adds the note"
    );
    ws.read_with(cx, |w, _| assert_eq!(w.reader.error(), None));
    ws.update(cx, |w, cx| w.reader_note_cancel(cx));

    cx.update(|window, cx| {
        let ed = ws.read(cx).editor.clone().expect("the note");
        window.focus(&ed.read(cx).focus.clone(), cx);
    });
    select_words(&ws, cx, "parking quota");
    cx.simulate_keystrokes("cmd-shift-k");
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        quotes_of_kind(&ws, cx, Kind::Comment),
        vec!["parking quota".to_owned()],
        "⌘⇧K adds the note after the first was cancelled"
    );
    ws.read_with(cx, |w, _| assert_eq!(w.reader.error(), None));
}

/// A new note starts with the caret in its title (audit #53): the title is
/// where a writer names the note, and its 38 px line is not a block heading.
#[gpui::test]
fn a_new_note_starts_in_the_title(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1360., 900.));
    cx.update(|window, cx| ws.update(cx, |w, cx| w.new_doc(window, cx)));
    cx.run_until_parked();
    draw(cx, &ws, (1360., 900.));
    ws.read_with(cx, |w, cx| {
        let ed = w.editor.as_ref().expect("the new note is open");
        let e = ed.read(cx);
        assert_eq!(
            e.core.sel.head.block,
            delu_doc::editor::core::TITLE,
            "the caret is in the title"
        );
    });
}

/// ⌘\ works the phone drawer, as the top-left control does (S2): it opens over
/// the note, closes on the second press with the caret kept and the keys left
/// down, and does nothing on the library screen. A tablet keeps it too.
#[gpui::test]
fn cmd_backslash_toggles_the_phone_drawer(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (390., 844.));
    assert_eq!(ws.read_with(cx, |w, _| w.view), View::Doc);
    cx.update(|window, cx| {
        let ed = ws.read(cx).editor.clone().expect("the note is open");
        window.focus(&ed.read(cx).focus.clone(), cx);
    });
    cx.simulate_keystrokes("cmd-\\");
    draw(cx, &ws, (390., 844.));
    assert!(
        ws.read_with(cx, |w, _| w.mobile.drawer),
        "the key opens the drawer"
    );
    // its rows are drawn (the slide is motion, not content)
    let cur = ws
        .read_with(cx, |w, _| w.current.clone())
        .expect("the note");
    assert!(
        cx.debug_bounds(Box::leak(format!("tr-doc-{cur}").into_boxed_str()))
            .is_some(),
        "the drawer is drawn"
    );
    cx.simulate_keystrokes("cmd-\\");
    draw(cx, &ws, (390., 844.));
    assert!(
        !ws.read_with(cx, |w, _| w.mobile.drawer),
        "a second press shuts it"
    );
    assert!(
        !editor_focused(&ws, cx),
        "the keys stay down; a tap in the text takes them"
    );

    // The library screen is the phone's home, not an overlay.
    ws.update(cx, |w, cx| w.show_view(View::Default, cx));
    let sidebar = ws.read_with(cx, |w, _| w.sidebar_open);
    draw(cx, &ws, (390., 844.));
    cx.simulate_keystrokes("cmd-\\");
    draw(cx, &ws, (390., 844.));
    assert!(!ws.read_with(cx, |w, _| w.mobile.drawer));
    assert_eq!(ws.read_with(cx, |w, _| w.sidebar_open), sidebar);

    // A tablet's drawer still answers the key.
    ws.update(cx, |w, cx| w.show_view(View::Doc, cx));
    draw(cx, &ws, (820., 1100.));
    cx.simulate_keystrokes("cmd-\\");
    draw(cx, &ws, (820., 1100.));
    assert!(ws.read_with(cx, |w, _| w.mobile.drawer));
}

// ---- QA 50: the consent sheet and the hold (Web QA 50, 5 Dec 2026)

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

/// A `MockLlm` run's first card id, once the margin has one: the real `check_me` path, so the
/// card has a stored annotation that Argue back can answer.
#[cfg(not(target_family = "wasm"))]
fn a_card(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> String {
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    for _ in 0..50 {
        cx.run_until_parked();
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(100));
        if ws.read_with(cx, |w, _| !w.reader.cards.is_empty()) {
            break;
        }
    }
    ws.read_with(cx, |w, _| {
        w.reader
            .cards
            .first()
            .map(|c| c.id.clone())
            .expect("the mock reader's card")
    })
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

/// QA 50 P2-3: on a phone the open margin sheet and the consent sheet were both drawn, the
/// margin's over Turn on Delu and Not now. Only the consent sheet is drawn, and its buttons work.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn the_consent_sheet_is_the_only_sheet_on_a_phone_and_its_buttons_work(cx: &mut TestAppContext) {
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
    ws.update(cx, |w, cx| w.consent_confirm(cx));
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
/// tap at the old painted center then lands on Not now, 58 px below, never on the primary; the new
/// painted center confirms.
#[gpui::test]
fn a_phone_consent_sheet_refits_when_the_safe_area_arrives(cx: &mut TestAppContext) {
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
    assert_eq!(
        before.origin.y - after.origin.y,
        px(58.),
        "the sheet moved up by the new safe inset: {before:?} -> {after:?}"
    );
    assert_eq!(
        before_not_now.origin.y - after_not_now.origin.y,
        px(58.),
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

/// The four effects have a Playful path and an instant one; these tests take the
/// Playful path. Another test running beside this one may leave the process-wide
/// level elsewhere, so each sets it here.
fn effect_test_playful() {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Playful));
}

/// W2 "A caret that lands": a jump over a line glides on the frozen clock, from
/// where the caret was through a point between, and lands exactly with no
/// overlay left. The pure start/middle/end and Gentle/Off cases are in
/// `editor::effects`; here the real editor paints it.
#[gpui::test]
fn writing_surface_a_caret_jump_glides_and_lands(cx: &mut TestAppContext) {
    effect_test_playful();
    use crate::design::motion;
    use std::time::Duration;
    let (ws, cx) = open_with_text(cx, &long_note());
    draw(cx, &ws, (1360., 900.));
    let (near, far) = ws.read_with(cx, |w, cx| {
        let ed = w.editor.clone().expect("the note is open");
        let e = ed.read(cx);
        let ids: Vec<_> = e.core.units().iter().map(|u| u.id).collect();
        (ids[1], ids[5])
    });
    // The caret on the first paragraph, placed without a jump of its own.
    ws.update_in(cx, |w, window, cx| {
        let ed = w.editor.clone().expect("the note is open");
        ed.update(cx, |e, cx| {
            e.core.sel =
                delu_doc::editor::core::Selection::caret(delu_doc::editor::core::Pos::new(near, 0));
            e.changed(window, cx);
        });
    });
    draw(cx, &ws, (1360., 900.));
    draw(cx, &ws, (1360., 900.));
    motion::freeze(Some(Duration::ZERO));
    ws.update(cx, |w, cx| {
        let ed = w.editor.clone().expect("the note is open");
        ed.update(cx, |e, cx| e.scroll_to_block(far, cx));
    });
    draw(cx, &ws, (1360., 900.));
    let start = cx
        .debug_bounds("caret-glide")
        .expect("the caret starts at the paragraph it left");
    motion::freeze(Some(motion::CARET_GLIDE / 2));
    draw(cx, &ws, (1360., 900.));
    let mid = cx
        .debug_bounds("caret-glide")
        .expect("the caret is on its way");
    assert!(
        mid.origin.y > start.origin.y && mid.origin.y < start.origin.y + px(400.),
        "the glide travels down the page: {start:?} -> {mid:?}"
    );
    motion::freeze(Some(motion::CARET_GLIDE + Duration::from_millis(20)));
    draw(cx, &ws, (1360., 900.));
    assert!(
        cx.debug_bounds("caret-glide").is_none(),
        "the glide is over and the exact caret is drawn"
    );
    motion::freeze(None);
}

/// W3 "Paragraph fog": turning it on draws the paper veil over the rest of the
/// page; off (on the settled clock) removes it at once and leaves no overlay.
#[gpui::test]
fn writing_surface_paragraph_fog_draws_outside_the_caret_and_off_clears_it(
    cx: &mut TestAppContext,
) {
    effect_test_playful();
    use crate::design::motion;
    use std::time::Duration;
    let (ws, cx) = open_with_text(cx, &long_note());
    draw(cx, &ws, (1360., 900.));
    ws.update(cx, |w, cx| w.set_paragraph_focus(true, false, cx));
    draw(cx, &ws, (1360., 900.));
    assert!(
        cx.debug_bounds("paragraph-fog").is_some(),
        "the page outside the paragraph carries the paper fog"
    );
    // Let the 240 ms crossfade settle, then turn it off: the fog is gone at once.
    motion::freeze(Some(Duration::from_millis(300)));
    ws.update(cx, |w, cx| w.set_paragraph_focus(false, false, cx));
    draw(cx, &ws, (1360., 900.));
    assert!(
        cx.debug_bounds("paragraph-fog").is_none(),
        "Off is the instant state: no fog at all"
    );
    motion::freeze(None);
}

/// W3's veils in the last frame: paper at the fog's alpha. The page's own paper
/// is drawn at full alpha, so the two never collide.
fn fog_veils(cx: &mut VisualTestContext) -> Vec<gpui::Bounds<gpui::Pixels>> {
    let veil = gpui::solid_background(
        crate::theme::Theme::bg_body().opacity(crate::design::motion::FOG_ALPHA),
    );
    cx.update(|window, _| {
        let scale = window.scale_factor();
        window
            .painted_quads()
            .into_iter()
            .filter(|q| q.background == veil)
            .map(|q| {
                let (o, s) = (q.bounds.origin, q.bounds.size);
                gpui::Bounds::new(
                    point(px(o.x.as_f32() / scale), px(o.y.as_f32() / scale)),
                    size(px(s.width.as_f32() / scale), px(s.height.as_f32() / scale)),
                )
            })
            .collect()
    })
}

/// The page at the note's top, its header shown.
fn top_of_note(ws: &Entity<Workspace>, cx: &mut VisualTestContext) {
    ws.update(cx, |w, cx| {
        let ed = w.editor.clone().expect("the note is open");
        ed.update(cx, |e, cx| {
            e.page.scroll_to(gpui::ListOffset {
                item_ix: 0,
                offset_in_item: px(0.),
            });
            cx.notify();
        });
    });
    ws.update(cx, |_, cx| cx.notify());
}

/// Render the open note again: its cached view replays the last frame until its
/// entity is notified, and the glyph probe records only glyphs a real paint walks.
fn repaint_note(ws: &Entity<Workspace>, cx: &mut VisualTestContext) {
    ws.update(cx, |w, cx| {
        if let Some(ed) = &w.editor {
            ed.update(cx, |_, cx| cx.notify());
        }
    });
}

/// W3: the title is the header row, not a body block, so no veil covers its
/// glyphs (design/motion.md, "W3 Paragraph fog": the veil lies over "the blocks
/// outside the caret's paragraph"). Its placeholder and chips ride in the same
/// row and are clear with it.
fn assert_title_full_ink(ws: &Entity<Workspace>, cx: &mut VisualTestContext, size: (f32, f32)) {
    // The probe's tag is the block id, and the title's is 0, the tag every
    // text element without one gets back: keep the glyphs inside the title's
    // own line (the page's foot text is painted untagged).
    let title_at = ws
        .read_with(cx, |w, cx| {
            let e = w.editor.as_ref().expect("the note is open").read(cx);
            e.cache
                .borrow()
                .get(&delu_doc::editor::core::TITLE)
                .map(|l| l.bounds)
        })
        .expect("the title is laid out");
    repaint_note(ws, cx);
    // Not `painted_glyphs_at`: its per-index map keeps one glyph per byte index,
    // and the page's untagged foot text paints over the title's indices after it.
    gpui::start_glyph_probe();
    draw(cx, ws, size);
    let glyphs: Vec<(usize, gpui::Bounds<gpui::Pixels>)> = gpui::take_glyph_probe()
        .into_iter()
        .filter(|(tag, index, _, _)| {
            *tag == delu_doc::editor::core::TITLE.0 && *index != usize::MAX
        })
        .map(|(_, index, origin, size)| (index, gpui::Bounds::new(origin, size)))
        .filter(|(_, at)| overlap(&title_at, at))
        .collect();
    assert!(!glyphs.is_empty(), "the title's glyphs are painted");
    let veils = fog_veils(cx);
    for (index, at) in &glyphs {
        assert!(
            !veils.iter().any(|v| overlap(v, at)),
            "the title's glyph {index} at {at:?} is under the fog"
        );
    }
}

/// W3: a body block outside the caret's paragraph still recedes into paper.
fn assert_body_fogged(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    block: delu_doc::model::BlockId,
    size: (f32, f32),
) {
    repaint_note(ws, cx);
    let glyphs = painted_glyphs_at(ws, cx, block, size);
    assert!(!glyphs.is_empty(), "the paragraph's glyphs are painted");
    let veils = fog_veils(cx);
    assert!(
        glyphs
            .iter()
            .any(|(_, at)| veils.iter().any(|v| overlap(v, at))),
        "the paragraph outside the caret's keeps the paper fog"
    );
}

/// W3 "Paragraph fog": the veil is over body blocks only. With the caret writing
/// a paragraph below the header, the title's glyphs stay at full ink through the
/// settled veil and at Gentle, which jumps to the same state.
#[gpui::test]
fn writing_surface_paragraph_fog_leaves_the_title_at_full_ink(cx: &mut TestAppContext) {
    effect_test_playful();
    use crate::design::motion;
    use delu_doc::editor::core::{Pos, Selection};
    use std::time::Duration;
    const SIZE: (f32, f32) = (1360., 1000.);
    let (ws, cx) = open_with_text(cx, &long_note());
    // The note's own opening fade is over first: at full opacity the veil's
    // paper is exactly the fog's colour, which is how the test finds it.
    std::thread::sleep(Duration::from_millis(200));
    draw(cx, &ws, SIZE);
    // Start from no fog at all, then light it under the frozen clock: the
    // crossfade's start lands after the freeze and settles on demand.
    ws.update(cx, |w, cx| w.set_paragraph_focus(false, false, cx));
    draw(cx, &ws, SIZE);
    motion::freeze(Some(Duration::ZERO));
    let (caret, fogged) = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note is open").read(cx);
        let units = e.core.units();
        (
            units.get(3).expect("a body paragraph").id,
            units.get(2).expect("a body paragraph").id,
        )
    });
    ws.update_in(cx, |w, window, cx| {
        let ed = w.editor.clone().expect("the note is open");
        ed.update(cx, |e, cx| {
            e.core.sel = Selection::caret(Pos::new(caret, 0));
            e.changed(window, cx);
        });
    });
    ws.update(cx, |w, cx| w.set_paragraph_focus(true, false, cx));
    draw(cx, &ws, SIZE);
    // Playful: settle the 240 ms crossfade with the caret already in the body.
    motion::freeze(Some(motion::FOG_FADE + Duration::from_millis(16)));
    draw(cx, &ws, SIZE);
    draw(cx, &ws, SIZE);
    // The caret's reveal may have moved the page; the header is what is read here.
    top_of_note(&ws, cx);
    draw(cx, &ws, SIZE);
    assert_title_full_ink(&ws, cx, SIZE);
    assert_body_fogged(&ws, cx, fogged, SIZE);
    // Gentle jumps to the same state: the title is still not part of the veil.
    motion::set_test_level(Some(motion::Level::Gentle));
    draw(cx, &ws, SIZE);
    draw(cx, &ws, SIZE);
    assert_title_full_ink(&ws, cx, SIZE);
    assert_body_fogged(&ws, cx, fogged, SIZE);
    motion::freeze(None);
}

/// W3 "Paragraph fog": with the caret in the title itself, the title is at full
/// ink and the body still fogs. The title being lit must not be what keeps the
/// veil off it.
#[gpui::test]
fn writing_surface_paragraph_fog_leaves_the_title_at_full_ink_from_the_title(
    cx: &mut TestAppContext,
) {
    effect_test_playful();
    use crate::design::motion;
    use delu_doc::editor::core::{Pos, Selection, TITLE};
    use std::time::Duration;
    const SIZE: (f32, f32) = (1360., 1000.);
    let (ws, cx) = open_with_text(cx, &long_note());
    std::thread::sleep(Duration::from_millis(200));
    draw(cx, &ws, SIZE);
    ws.update(cx, |w, cx| w.set_paragraph_focus(false, false, cx));
    draw(cx, &ws, SIZE);
    motion::freeze(Some(Duration::ZERO));
    let fogged = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note is open").read(cx);
        e.core.units().get(2).expect("a body paragraph").id
    });
    ws.update_in(cx, |w, window, cx| {
        let ed = w.editor.clone().expect("the note is open");
        ed.update(cx, |e, cx| {
            e.core.sel = Selection::caret(Pos::new(TITLE, 0));
            e.changed(window, cx);
        });
    });
    ws.update(cx, |w, cx| w.set_paragraph_focus(true, false, cx));
    draw(cx, &ws, SIZE);
    motion::freeze(Some(motion::FOG_FADE + Duration::from_millis(16)));
    draw(cx, &ws, SIZE);
    draw(cx, &ws, SIZE);
    top_of_note(&ws, cx);
    draw(cx, &ws, SIZE);
    assert_title_full_ink(&ws, cx, SIZE);
    assert_body_fogged(&ws, cx, fogged, SIZE);
    motion::freeze(None);
}

/// W5 "The typographer's blink": after a pause the mono hint appears beside the
/// substituted em dash, and after its 700 ms it is gone.
#[gpui::test]
fn writing_surface_the_typographers_hint_waits_then_shows_and_goes(cx: &mut TestAppContext) {
    effect_test_playful();
    use crate::design::motion;
    use gpui::EntityInputHandler as _;
    use std::time::Duration;
    let (ws, cx) = open_with_text(cx, "# Parking\n\nA paragraph.\n");
    draw(cx, &ws, (1360., 900.));
    // The caret goes to the end of the body paragraph: an opening quote in the
    // title would have text after it, and the hint never appears mid-word.
    let (block, end) = ws.read_with(cx, |w, cx| {
        let ed = w.editor.clone().expect("the note is open");
        let e = ed.read(cx);
        let block = e.core.units().last().expect("the body").id;
        let end = e.core.text_of(block).map_or(0, |t| t.len());
        (block, end)
    });
    ws.update_in(cx, |w, window, cx| {
        let ed = w.editor.clone().expect("the note is open");
        let focus = ed.read(cx).focus.clone();
        window.focus(&focus, cx);
        ed.update(cx, |e, cx| {
            e.core.sel = delu_doc::editor::core::Selection::caret(
                delu_doc::editor::core::Pos::new(block, end),
            );
            e.changed(window, cx);
        });
    });
    draw(cx, &ws, (1360., 900.));
    motion::freeze(Some(Duration::ZERO));
    ws.update_in(cx, |w, window, cx| {
        let ed = w.editor.clone().expect("the note is open");
        ed.update(cx, |e, cx| {
            e.replace_text_in_range(None, "He said --", window, cx);
        });
    });
    draw(cx, &ws, (1360., 900.));
    let text = ws.read_with(cx, |w, cx| {
        let ed = w.editor.clone().expect("the note is open");
        let e = ed.read(cx);
        e.core
            .text_of(e.core.sel.head.block)
            .map(|t| t.text.clone())
            .unwrap_or_default()
    });
    assert!(
        text.ends_with('\u{2014}'),
        "the dashes became an em dash: {text:?}"
    );
    assert!(
        cx.debug_bounds("typography-hint").is_none(),
        "no hint before the writer pauses"
    );
    cx.executor().advance_clock(Duration::from_millis(400));
    cx.run_until_parked();
    motion::freeze(Some(motion::MICRO));
    // One frame may still be the one the timer landed after; the next draws the hint.
    draw(cx, &ws, (1360., 900.));
    draw(cx, &ws, (1360., 900.));
    let probe = ws.read_with(cx, |w, cx| {
        let ed = w.editor.clone().expect("the note is open");
        ed.read(cx).typography_probe()
    });
    assert!(
        cx.debug_bounds("typography-hint").is_some(),
        "the pause passed: the hint is beside the glyph; probe {probe:?}"
    );
    motion::freeze(Some(motion::HINT + Duration::from_millis(20)));
    draw(cx, &ws, (1360., 900.));
    draw(cx, &ws, (1360., 900.));
    assert!(
        cx.debug_bounds("typography-hint").is_none(),
        "the hint has had its 700 ms and is gone"
    );
    motion::freeze(None);
}

/// QA 59: the keyboard toolbar rides on the IME (design-notes 11.8). It is drawn whenever the
/// caret is in the note and the keyboard is up: at cold launch, and after a physical key arrives
/// while the IME stays up. "Hide keyboard" takes it away until the IME is shown again.
#[gpui::test]
fn writing_surface_the_keyboard_toolbar_follows_the_ime(cx: &mut TestAppContext) {
    use delu_doc::editor::core::{Pos, Selection};
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    crate::delu_mobile::set_keyboard(320.);
    let (ws, cx) = open_with_text(cx, "# Parking\n\nA paragraph.\n");
    draw(cx, &ws, (390., 844.));
    // The note is open and the caret sits in the body paragraph, as after opening a note.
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
    let at = cx
        .debug_bounds("kb-toolbar")
        .expect("the IME is up and the caret is in the note: the toolbar rides on it");
    // A physical key while the IME stays up (Ctrl+Z injected by adb, or a tablet's keyboard with
    // the on-screen one open): hints come on, and the toolbar stays — the IME is what it sits on.
    cx.simulate_keystrokes("ctrl-z");
    draw(cx, &ws, (390., 844.));
    let after_key = cx
        .debug_bounds("kb-toolbar")
        .expect("a physical key does not take the toolbar away while the IME is up");
    assert_eq!(after_key, at, "it stays where it was");
    // Hide keyboard (the right-hand key) puts it away; showing the IME again brings it back.
    cx.simulate_click(
        point(after_key.right() - px(22.), after_key.center().y),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (390., 844.));
    assert!(
        cx.debug_bounds("kb-toolbar").is_none(),
        "Hide keyboard takes the toolbar away"
    );
    // The IME hides, then the next tap in the text shows it again: an inset change, which the
    // platform reports by refreshing the window.
    crate::delu_mobile::set_keyboard(0.);
    cx.update(|window, _| window.refresh());
    draw(cx, &ws, (390., 844.));
    assert!(
        cx.debug_bounds("kb-toolbar").is_none(),
        "no IME: there is nothing to sit on"
    );
    crate::delu_mobile::set_keyboard(320.);
    cx.update(|window, _| window.refresh());
    draw(cx, &ws, (390., 844.));
    assert!(
        cx.debug_bounds("kb-toolbar").is_some(),
        "the IME is shown again: the toolbar is back"
    );
    crate::delu_mobile::set_keyboard(0.);
}

/// A finger's event to the window, as the recognizer dispatches it. GPUI reports a tap as a down
/// and an up on release, so the check's press and action are the touch layer's. The bool is the
/// event's `default_prevented`: true when the layer claimed a touch that began on a check.
fn finger(
    cx: &mut VisualTestContext,
    phase: gpui::TouchPhase,
    from: gpui::Point<gpui::Pixels>,
    at: gpui::Point<gpui::Pixels>,
) -> bool {
    use gpui::InputEvent as _;
    cx.update(|window, cx| {
        window
            .dispatch_event(
                gpui::TouchDragEvent {
                    phase,
                    start_position: from,
                    position: at,
                }
                .to_platform_input(),
                cx,
            )
            .default_prevented
    })
}

/// The owner's report: the phone's Check me showed nothing when tapped. The dock's pear pill now
/// shows the design's 1 px press on touch down, runs the check on release, dims and says
/// "reading ¶N" while the mock is out, and the count chip says "nothing to add" for a moment when
/// the read lands nothing (that chip is the phone's status while the dock is under the keyboard).
#[gpui::test]
fn phone_check_presses_on_touch_down_reads_and_says_nothing_to_add(cx: &mut TestAppContext) {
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
        assert_eq!(
            w.reader.notice_text(),
            Some("nothing to add"),
            "the note holds no sentence long enough for the mock to flag"
        );
    });
    assert!(
        cx.debug_bounds("phone-count-notice").is_some(),
        "the end shows in the phone's status: the count chip carries the notice"
    );
    // its few seconds pass, then the count speaks again
    cx.executor()
        .advance_clock(Duration::from_millis(crate::delu_reader::state::NOTICE_MS));
    cx.run_until_parked();
    draw(cx, &ws, (390., 844.));
    ws.read_with(cx, |w, _| assert_eq!(w.reader.notice_text(), None));
    assert!(
        cx.debug_bounds("phone-count-notice").is_none(),
        "the notice is gone after its few seconds"
    );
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
    ws.read_with(cx, |w, _| {
        assert!(!w.reader.reading(), "the read is done");
        assert!(!w.reader.cards.is_empty(), "the check landed a note");
        assert_eq!(
            w.reader.notice_text(),
            None,
            "notes are the end of the check, not 'nothing to add'"
        );
    });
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
/// It shows the press on touch down, thinks (the held Ponder pose, still) while the mock reads,
/// and a second tap while the read is out stops it, as the design's Check me does.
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
        cx.debug_bounds("tb-check-thinking").is_some(),
        "the Delu key thinks while the read is out (the design's Ponder, still)"
    );
    // a second tap stops the read, as the dimmed Check me does on the desktop
    let again = cx.debug_bounds("tb-check").expect("still drawn").center();
    assert!(finger(cx, gpui::TouchPhase::Started, again, again));
    finger(cx, gpui::TouchPhase::Ended, again, again);
    draw(cx, &ws, (390., 844.));
    ws.read_with(cx, |w, _| {
        assert!(!w.reader.reading(), "the second tap stopped it");
        assert_eq!(w.reader.error(), Some("stopped"));
    });
    assert!(
        cx.debug_bounds("tb-check-thinking").is_none(),
        "the thinking face is gone once the read is over"
    );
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
        assert!(
            matches!(e.core.kind_of(e.core.sel.head.block), Some(BlockKind::Text)),
            "the body block under the caret is a paragraph"
        );
        assert_eq!(e.core.sel.head.offset, 0, "the caret starts the paragraph");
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

/// QA 59: a composition the IME finishes without a text edit is committed text, and the smart
/// punctuation runs on it then — Gboard's "..." stayed three dots. The commit also opens no undo
/// step that does nothing: one Undo is one visible change, and Redo puts the glyph back.
#[gpui::test]
fn writing_surface_a_finalised_composition_runs_the_shortcuts(cx: &mut TestAppContext) {
    use delu_doc::editor::core::{Pos, Selection};
    use gpui::EntityInputHandler as _;
    let (ws, cx) = open_with_text(cx, "# Parking\n\nA paragraph.\n");
    draw(cx, &ws, (1360., 900.));
    let (block, end) = ws.read_with(cx, |w, cx| {
        let ed = w.editor.clone().expect("the note is open");
        let e = ed.read(cx);
        let block = e.core.units().last().expect("the body").id;
        let end = e.core.text_of(block).map_or(0, |t| t.len());
        (block, end)
    });
    ws.update_in(cx, |w, window, cx| {
        let ed = w.editor.clone().expect("the note is open");
        let focus = ed.read(cx).focus.clone();
        window.focus(&focus, cx);
        ed.update(cx, |e, cx| {
            e.core.sel = Selection::caret(Pos::new(block, end));
            e.changed(window, cx);
            e.replace_text_in_range(None, "He said ", window, cx);
            // Gboard composes the three dots: they are in the document and marked. The IME
            // finishes by clearing the composition, with no text edit.
            e.replace_and_mark_text_in_range(None, "...", None, window, cx);
            e.unmark_text(window, cx);
        });
    });
    draw(cx, &ws, (1360., 900.));
    let read = |cx: &mut VisualTestContext| -> String {
        ws.read_with(cx, |w, cx| {
            let ed = w.editor.clone().expect("the note is open");
            ed.read(cx)
                .core
                .text_of(block)
                .map(|t| t.text.clone())
                .unwrap_or_default()
        })
    };
    let after_commit = read(cx);
    assert_eq!(
        after_commit, "A paragraph.He said \u{2026}",
        "the committed composition took the ellipsis"
    );
    // One tap, one visible change: the substitution's step first (the typed dots come back)...
    cx.dispatch_action(crate::editor::keymap::Undo);
    let one = read(cx);
    assert_eq!(
        one, "A paragraph.He said ...",
        "one Undo restores the typed dots"
    );
    // ...then the run that led to it; the commit left no step of its own.
    cx.dispatch_action(crate::editor::keymap::Undo);
    let two = read(cx);
    assert_eq!(two, "A paragraph.", "the next Undo takes the whole run");
    // Redo is the mirror: the typed run, then the glyph.
    cx.dispatch_action(crate::editor::keymap::Redo);
    let back = read(cx);
    assert_eq!(back, one, "the first Redo restores the typed dots");
    cx.dispatch_action(crate::editor::keymap::Redo);
    let again = read(cx);
    assert_eq!(
        again, after_commit,
        "the next Redo restores the glyph, not the dots"
    );
}

/// A3 "The save pulse": one pear line sweeps along the status hairline over its
/// 160 ms and is gone; the status word alone carries the state after.
#[gpui::test]
fn writing_surface_the_save_pulse_breathes_once(cx: &mut TestAppContext) {
    effect_test_playful();
    use crate::design::motion;
    use std::time::Duration;
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1360., 900.));
    motion::freeze(Some(Duration::ZERO));
    ws.update(cx, |w, cx| {
        w.unsaved = false;
        w.status = super::SaveStatus::Saved;
        w.save_pulse = Some(motion::now());
        w.last_save_pulse = Some(motion::now());
        cx.notify();
    });
    draw(cx, &ws, (1360., 900.));
    if let Some(start) = cx.debug_bounds("save-pulse") {
        assert!(
            start.size.width <= px(1.),
            "it starts as a point: {start:?}"
        );
    }
    motion::freeze(Some(Duration::from_millis(80)));
    draw(cx, &ws, (1360., 900.));
    let mid = cx.debug_bounds("save-pulse").expect("the breath is out");
    assert!(
        mid.size.width > px(100.),
        "the pear line swept along the hairline: {mid:?}"
    );
    motion::freeze(Some(Duration::from_millis(200)));
    draw(cx, &ws, (1360., 900.));
    assert!(
        cx.debug_bounds("save-pulse").is_none(),
        "the 160 ms are over; nothing redraws"
    );
    motion::freeze(None);
}

/// The Perf HUD's frame ring, end to end on the vendored GPUI: a drawn workspace reports all three
/// draw phases, and they are within the frame's total. Taffy 0.16 does its layout in prepaint, so
/// the request-layout phase is the views' own work and prepaint carries the layout engine.
#[cfg(feature = "perf-hud")]
mod perf_hud_frame {
    use super::{draw, open};
    use gpui::TestAppContext;
    use gpui::render_counts::{FRAME_SAMPLES, FrameSample};

    #[gpui::test]
    fn a_drawn_frame_reports_its_phases(cx: &mut TestAppContext) {
        let _hud = crate::perf_hud::test_lock();
        let (ws, cx) = open(cx);
        gpui::render_counts::set_frame_recording(true);
        draw(cx, &ws, (1100., 800.));
        draw(cx, &ws, (1100., 800.));
        // The test platform draws without presenting; the scene counts are recorded at present.
        cx.update(|window, _| window.present_if_needed());
        let mut samples = [FrameSample::default(); FRAME_SAMPLES];
        let n = gpui::render_counts::copy_frames(&mut samples);
        let last = samples[..n].last().expect("a drawn frame");
        assert!(last.draw_ns > 0, "{last:?}");
        assert!(last.request_layout_ns > 0, "{last:?}");
        assert!(last.prepaint_ns > 0, "{last:?}");
        assert!(last.paint_ns > 0, "{last:?}");
        let phases = last
            .request_layout_ns
            .saturating_add(last.prepaint_ns)
            .saturating_add(last.paint_ns);
        assert!(phases <= last.draw_ns, "{last:?}");
        // The presented scene carries the window's chrome and every primitive is in the replay
        // log. (The test window's text system draws no glyph sprites, so only the quads are a
        // count the test can rely on.)
        assert!(last.scene.quads > 0, "{last:?}");
        assert!(last.scene.paint_operations >= last.scene.quads, "{last:?}");
        gpui::render_counts::set_frame_recording(false);
    }

    #[gpui::test]
    fn a_cross_block_text_drag_draw_stays_under_the_frame_budget(cx: &mut TestAppContext) {
        use super::{body_text, caret_point, draw, open_with_text, select_text, text_blocks};
        let _hud = crate::perf_hud::test_lock();
        let (ws, cx) = open_with_text(
            cx,
            "# N\n\none two three four five\n\nsix seven eight nine ten\n",
        );
        draw(cx, &ws, (1200., 800.));
        let blocks = text_blocks(&ws, cx);
        let (a, _) = blocks[0];
        let (b, b_len) = blocks[1];
        select_text(&ws, cx, a, 4, 13);
        draw(cx, &ws, (1200., 800.));
        let press = caret_point(&ws, cx, a, 6) + gpui::point(gpui::px(2.), gpui::px(6.));
        let target = caret_point(&ws, cx, b, b_len.saturating_sub(3))
            + gpui::point(gpui::px(2.), gpui::px(6.));
        cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
        cx.simulate_mouse_move(
            target,
            Some(gpui::MouseButton::Left),
            gpui::Modifiers::none(),
        );
        gpui::render_counts::set_frame_recording(true);
        draw(cx, &ws, (1200., 800.));
        cx.update(|window, _| window.present_if_needed());
        let mut samples = [FrameSample::default(); FRAME_SAMPLES];
        let n = gpui::render_counts::copy_frames(&mut samples);
        let last = samples[..n].last().expect("a drawn drag frame");
        eprintln!(
            "text drag draw_ns={} paint_ns={}",
            last.draw_ns, last.paint_ns
        );
        assert!(
            last.draw_ns < 50_000_000,
            "a cross-block drag frame stays under 50 ms: {last:?}"
        );
        gpui::render_counts::set_frame_recording(false);
        assert!(body_text(&ws, cx, a).contains("one"));
    }
}

// ---- QA 53: what Turn on Delu sends, and Back closing the guide (Web QA 53, 5 Dec 2026)

/// QA 53 step 5: after Turn on Delu, three proxy POSTs where one held action was expected. Two of
/// them are the automatic read that was due before the choice: its Jev decision (a provider call),
/// then the read. The held reply is one send, once. This counts all three on a typical note.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn confirming_sends_the_held_reply_once_and_the_read_that_was_due(cx: &mut TestAppContext) {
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

    ws.update(cx, |w, cx| w.consent_confirm(cx));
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
    use crate::delu_settings::Provider;

    let (ws, cx) = open_with_text(cx, &long_note());
    draw(cx, &ws, (1360., 900.));
    ready_remote(&ws, cx);
    // a second remote with a key: picking it must hold too, not drop the sheet
    cx.update(|_, app| {
        crate::delu_settings::save_test_key(app, Provider::OpenAi, "sk-test-000000000000");
    });
    draw(cx, &ws, (1360., 900.));
    let (mock, http) = fake_bridge_http(&ws, cx);
    ws.update(cx, |w, cx| {
        w.open_settings(crate::settings::Page::Reader, cx)
    });
    for _ in 0..2 {
        draw(cx, &ws, (1360., 900.));
    }

    let held = |cx: &mut VisualTestContext| ws.read_with(cx, |w, _| w.reader.consent_held);
    let sends = |_cx: &mut VisualTestContext| (mock.calls(), http.seen().len());
    let stored = || crate::settings::prefs().reader.cadence;
    let assert_still_held = |cx: &mut VisualTestContext, at: &str| {
        assert!(held(cx), "{at}: the hold is still on");
        let status = ws.read_with(cx, |w, _| w.reader.status_text());
        assert!(
            status.contains("held until you choose"),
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
        draw(cx, &ws, (1360., 900.));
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
        draw(cx, &ws, (1360., 900.));
        assert_still_held(cx, at);
    }

    // The sheet's own cadence rows save only with Turn on Delu (a dismiss writes nothing).
    ws.update(cx, |_, cx| crate::delu_consent::review(cx));
    draw(cx, &ws, (1360., 900.));
    for (name, at) in [
        ("consent-cadence-0", "sheet Paragraph"),
        ("consent-cadence-1", "sheet Every 5 minutes"),
    ] {
        click(cx, name, at);
        assert_eq!(stored(), cadence_before, "{at}: no write before the choice");
        assert_eq!(consent_pending(&ws, cx), None, "{at}: no request queued");
        assert_still_held(cx, at);
    }
    ws.update(cx, |w, cx| w.consent_dismiss(cx));
    draw(cx, &ws, (1360., 900.));
    assert_eq!(stored(), cadence_before, "Not now keeps the stored cadence");
    assert_still_held(cx, "sheet Not now");

    // Limits, kinds, battery, the privacy block's Review and guide: settings, never consent.
    for (name, at) in [
        ("reader-less", "at most -"),
        ("reader-more", "at most +"),
        ("reader-battery", "battery switch"),
    ] {
        click(cx, name, at);
        assert_still_held(cx, at);
    }
    // The held hint's Review (the privacy block's own copy is below the left column's fold at this
    // height; both call the same review): it opens the sheet, never confirms.
    click(cx, "cadence-review", "held hint Review");
    assert!(consent_open(&ws, cx), "Review opens the sheet");
    assert_still_held(cx, "held hint Review");
    ws.update(cx, |w, cx| w.consent_dismiss(cx));
    draw(cx, &ws, (1360., 900.));
    assert_still_held(cx, "held hint Review, dismissed");

    // Every provider row: a keyed remote keeps the hold; a local or keyless one has nothing to
    // send, so the hold does not apply (the QA 54 state); returning to the keyed remote re-holds.
    for p in Provider::ALL {
        let at = format!("provider {}", p.name());
        let Some(b) = cx.debug_bounds(p.name()) else {
            continue;
        };
        cx.simulate_click(b.center(), gpui::Modifiers::none());
        draw(cx, &ws, (1360., 900.));
        assert_eq!(mock.calls(), 0, "{at}: nothing sent");
        assert!(http.seen().is_empty(), "{at}: nothing sent");
        if p == Provider::Anthropic {
            assert!(held(cx), "{at}: the keyed remote holds");
            if consent_open(&ws, cx) {
                ws.update(cx, |w, cx| w.consent_dismiss(cx));
                draw(cx, &ws, (1360., 900.));
            }
        } else if p.is_remote() && cx.update(|_, app| crate::delu_settings::provider_ready(app, p))
        {
            assert!(held(cx), "{at}: another keyed remote holds too");
            if consent_open(&ws, cx) {
                ws.update(cx, |w, cx| w.consent_dismiss(cx));
                draw(cx, &ws, (1360., 900.));
            }
        } else {
            assert!(
                !held(cx),
                "{at}: local or keyless, so the hold does not apply"
            );
        }
        assert_eq!(crate::settings::prefs().reader.provider, p, "{at}: picked");
    }
    // back to the keyed remote: held again, with its sheet if a key save opened it
    let b = cx
        .debug_bounds(Provider::Anthropic.name())
        .expect("Anthropic row");
    cx.simulate_click(b.center(), gpui::Modifiers::none());
    draw(cx, &ws, (1360., 900.));
    assert!(held(cx), "the keyed remote holds again");
    if consent_open(&ws, cx) {
        ws.update(cx, |w, cx| w.consent_dismiss(cx));
        draw(cx, &ws, (1360., 900.));
    }
    let _ = fake_bridge_http(&ws, cx);

    // The Delu palette commands: Check me (both wordings) opens the sheet, never sends; nothing
    // else touches the hold.
    for cmd in crate::delu_palette::COMMANDS {
        let at = format!("palette {}", cmd.title);
        if cmd.ctx() == crate::delu_palette::CmdCtx::Note
            && ws.read_with(cx, |w, _| w.current.is_none())
        {
            continue;
        }
        ws.update(cx, |w, cx| w.show_view(crate::app::View::Doc, cx));
        draw(cx, &ws, (1360., 900.));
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
        draw(cx, &ws, (1360., 900.));
        assert!(ran, "{at}: the command is in the palette");
        if consent_open(&ws, cx) {
            assert_still_held(cx, &at);
            ws.update(cx, |w, cx| w.consent_dismiss(cx));
            draw(cx, &ws, (1360., 900.));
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

// ---- a control must hit where it is painted (QA 54)

/// After a width change the Settings page must still answer a click at the painted center of a
/// control.
#[gpui::test]
fn a_settings_control_hits_where_it_is_painted_after_a_resize(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, &long_note());
    draw(cx, &ws, (390., 844.));
    ws.update(cx, |w, cx| {
        w.open_settings(crate::settings::Page::Reader, cx)
    });
    for _ in 0..2 {
        draw(cx, &ws, (390., 844.));
    }
    for _ in 0..3 {
        draw(cx, &ws, (1440., 900.));
    }
    let b = cx
        .debug_bounds("reader-cadence-five")
        .expect("the segment is drawn");
    cx.simulate_click(b.center(), gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    let cadence = crate::settings::prefs().reader.cadence;
    assert_eq!(
        cadence,
        crate::delu_settings::Cadence::FiveMinutes,
        "the click at the painted segment reached it"
    );
}

/// The Delu page's hint grows when the provider starts holding (one line to the held sentence with
/// Review), moving every control below it down. A click at the painted segment must still reach it.
#[gpui::test]
fn settings_controls_hit_where_they_are_painted_after_the_held_hint_grows(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, &long_note());
    draw(cx, &ws, (1440., 900.));
    ws.update(cx, |w, cx| {
        w.open_settings(crate::settings::Page::Reader, cx)
    });
    for _ in 0..2 {
        draw(cx, &ws, (1440., 900.));
    }
    ready_remote(&ws, cx);
    for _ in 0..2 {
        draw(cx, &ws, (1440., 900.));
    }
    if consent_open(&ws, cx) {
        ws.update(cx, |w, cx| w.consent_dismiss(cx));
        draw(cx, &ws, (1440., 900.));
    }
    let b = cx
        .debug_bounds("reader-cadence-five")
        .expect("the segment is drawn");
    assert!(
        cx.debug_bounds("cadence-held").is_some(),
        "the page shows the held hint after the key is saved"
    );
    cx.simulate_click(b.center(), gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    assert!(
        consent_open(&ws, cx),
        "the click at the painted segment reached it (held: Review)"
    );
}

// ---- GPU UI ideas D1–D3 (docs/plans/gpu-ui-ideas.html)

/// D1: the thinking pad takes one breath of its soft field — present at the start and the middle,
/// gone by the end — and then holds still with no field and no further frames.
#[gpui::test]
fn d1_the_pad_breathes_once_while_it_thinks_then_holds_still(cx: &mut TestAppContext) {
    use std::time::Duration;
    let (ws, cx) = open_with_text(cx, &long_note());
    draw(cx, &ws, (1360., 900.));
    assert!(
        cx.debug_bounds("delu-breath").is_none(),
        "the logo at rest draws no field"
    );
    // freeze before the pose begins, so its age is the test's to step
    crate::design::motion::freeze(Some(Duration::ZERO));
    ws.update(cx, |_, cx| {
        crate::delu_face::play(crate::delu_face::Moment::Ponder, cx)
    });
    draw(cx, &ws, (1360., 900.));
    assert!(
        cx.debug_bounds("delu-breath").is_none(),
        "the breath starts at zero"
    );
    // start, middle: the field is drawn while the breath runs
    crate::design::motion::freeze(Some(Duration::from_millis(90)));
    draw(cx, &ws, (1360., 900.));
    let start = cx
        .debug_bounds("delu-breath")
        .expect("the field is drawn at the breath's start");
    crate::design::motion::freeze(Some(Duration::from_millis(450)));
    draw(cx, &ws, (1360., 900.));
    assert!(
        cx.debug_bounds("delu-breath").is_some(),
        "the field is still there at the middle"
    );
    // end: the breath is over; the pose holds with no field at all
    crate::design::motion::freeze(Some(crate::design::motion::BREATH));
    draw(cx, &ws, (1360., 900.));
    assert!(
        cx.debug_bounds("delu-breath").is_none(),
        "the field is gone when the breath ends"
    );
    draw(cx, &ws, (1360., 900.));
    assert!(
        cx.debug_bounds("delu-breath").is_none(),
        "and it does not loop while the model thinks"
    );
    assert_eq!(
        start.size.width,
        px(33.),
        "the field's soft silhouette behind the 22 px pad"
    );
    ws.update(cx, |_, cx| {
        crate::delu_face::play(crate::delu_face::Moment::Settle, cx)
    });
    crate::design::motion::freeze(None);
}

/// D2: the pad leans towards a pointer moving in the sidebar, its shadow goes the other way, and
/// both are exactly gone after the settle: no idle lean.
#[gpui::test]
fn d2_the_pad_leans_at_the_sidebar_pointer_then_returns_to_the_logo(cx: &mut TestAppContext) {
    use std::time::Duration;
    let (ws, cx) = open_with_text(cx, &long_note());
    draw(cx, &ws, (1360., 900.));
    assert!(
        cx.debug_bounds("delu-lean-shadow").is_none(),
        "the logo at rest has no lean shadow"
    );
    crate::design::motion::freeze(Some(Duration::ZERO));
    cx.simulate_mouse_move(
        gpui::point(px(180.), px(320.)),
        None,
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1360., 900.));
    let lean = cx
        .debug_bounds("delu-lean-shadow")
        .expect("the shadow is drawn while the pointer moves");
    // mid-settle: still leaning, on its way back
    crate::design::motion::freeze(Some(
        crate::design::motion::LEAN_HOLD + crate::design::motion::LEAN_RETURN / 2,
    ));
    draw(cx, &ws, (1360., 900.));
    assert!(
        cx.debug_bounds("delu-lean-shadow").is_some(),
        "it settles through a middle, not a cut"
    );
    // end: exactly the logo, no shadow
    crate::design::motion::freeze(Some(
        crate::design::motion::LEAN_HOLD + crate::design::motion::LEAN_RETURN,
    ));
    draw(cx, &ws, (1360., 900.));
    assert!(
        cx.debug_bounds("delu-lean-shadow").is_none(),
        "the pad is the logo again after the settle"
    );
    draw(cx, &ws, (1360., 900.));
    assert!(
        cx.debug_bounds("delu-lean-shadow").is_none(),
        "no idle lean and no frames at rest"
    );
    assert_eq!(lean.size.width, px(22.));
    crate::design::motion::freeze(None);
}

/// D3: a new reader note starts at its sentence's line, moves through the middle of the arc and
/// lands exactly in its margin slot; after that it does not move again.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn d3_a_new_note_drifts_from_its_sentence_into_the_margin(cx: &mut TestAppContext) {
    use std::time::Duration;
    let text = "# Parking\n\n\
Cities keep copying the same parking quota from each other and nobody checks the numbers.\n\n\
The flat has a view of the river, and the rent is honest. It is ten minutes to the station.\n\n\
No off-street parking, though: the permit lottery again, every spring, without fail.\n";
    let (ws, cx) = open_with_text(cx, text);
    draw(cx, &ws, (1360., 900.));
    crate::design::motion::freeze(Some(Duration::ZERO));
    let _ = a_card(&ws, cx);
    // let the mock run finish, so every card of the read exists before the first drift frame
    for _ in 0..80 {
        cx.run_until_parked();
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(100));
        if ws.read_with(cx, |w, _| !w.reader.reading()) {
            break;
        }
    }
    draw(cx, &ws, (1360., 900.));
    let start = cx
        .debug_bounds("margin-drift-note")
        .expect("the new note is drawn");
    // a quarter of the way: between the sentence and the slot
    crate::design::motion::freeze(Some(Duration::from_millis(45)));
    draw(cx, &ws, (1360., 900.));
    let mid = cx
        .debug_bounds("margin-drift-note")
        .expect("the note is drawn while it drifts");
    // well past the 240 ms drift: landed
    crate::design::motion::freeze(Some(Duration::from_millis(400)));
    draw(cx, &ws, (1360., 900.));
    let end = cx
        .debug_bounds("margin-drift-note")
        .expect("the note is in its slot");
    assert!(
        mid.origin.x > start.origin.x && mid.origin.x < end.origin.x,
        "the note moves right out of the text column: {start:?} -> {mid:?} -> {end:?}"
    );
    let (lo, hi) = if start.origin.y < end.origin.y {
        (start.origin.y, end.origin.y)
    } else {
        (end.origin.y, start.origin.y)
    };
    assert!(
        mid.origin.y > lo && mid.origin.y < hi,
        "it drifts from the sentence's line to its slot: {start:?} -> {mid:?} -> {end:?}"
    );
    draw(cx, &ws, (1360., 900.));
    let again = cx
        .debug_bounds("margin-drift-note")
        .expect("the note is still drawn");
    assert_eq!(again.origin, end.origin, "it rests in its slot");
    crate::design::motion::freeze(None);
}

/// Turn the Perf HUD on for a test (developer mode and no stored corner).
#[cfg(feature = "perf-hud")]
fn show_hud(cx: &mut VisualTestContext, ws: &Entity<Workspace>, pos: Option<(f32, f32)>) {
    ws.update(cx, |_, cx| {
        let mut p = crate::settings::prefs();
        p.developer_mode = true;
        p.perf_hud_pos = pos;
        crate::settings::set_prefs_for_test(p);
        crate::perf_hud::developer_mode_changed(true, cx);
        cx.notify();
    });
}

/// The HUD's natural size, in logical px.
#[cfg(feature = "perf-hud")]
const HUD: (f32, f32) = (344., 128.);

/// QA 59: the phone showed the HUD as an empty narrow pill over the dock. The old panel took its
/// width from the canvas it had painted, lost two pixels a frame to the clamp and collapsed; a
/// phone-sized window must keep the natural size draw after draw and stay above the dock and the
/// gesture inset.
#[cfg(feature = "perf-hud")]
#[gpui::test]
fn the_perf_hud_keeps_its_size_on_a_phone(cx: &mut TestAppContext) {
    let _hud = crate::perf_hud::test_lock();
    let (ws, cx) = open_with_note(cx);
    show_hud(cx, &ws, None);
    crate::delu_mobile::set_safe(crate::delu_mobile::Insets {
        top: 32.,
        right: 0.,
        bottom: 24.,
        left: 0.,
    });
    for _ in 0..6 {
        draw(cx, &ws, (390., 780.));
    }
    let hud = cx.debug_bounds("perf-hud").expect("the HUD is drawn");
    assert_eq!(
        hud.size,
        size(px(HUD.0), px(HUD.1)),
        "the HUD keeps its natural size: {hud:?}"
    );
    assert!(
        hud.origin.x >= px(8.) && hud.right() <= px(390. - 8.),
        "inside the window's width: {hud:?}"
    );
    assert!(
        hud.origin.y >= px(32. + 8.),
        "below the status-bar inset: {hud:?}"
    );
    assert!(
        hud.bottom() <= px(780. - 24.),
        "above the gesture inset: {hud:?}"
    );
    let search = cx
        .debug_bounds("bb-search")
        .expect("the phone dock draws its search button");
    assert!(
        hud.bottom() <= search.top() - px(8.),
        "the HUD is clear of the dock: {hud:?} {search:?}"
    );
    crate::delu_mobile::clear_safe();
    ws.update(cx, |_, cx| {
        crate::perf_hud::developer_mode_changed(false, cx)
    });
}

/// The same at a phone's 3x density: Pixels are logical on every backend, so the HUD keeps its
/// size and place when the window reports a 3x scale factor.
#[cfg(feature = "perf-hud")]
#[gpui::test]
fn the_perf_hud_keeps_its_size_at_three_x(cx: &mut TestAppContext) {
    let _hud = crate::perf_hud::test_lock();
    let (ws, cx) = open_with_note(cx);
    show_hud(cx, &ws, None);
    cx.simulate_scale_factor_change(3.0);
    for _ in 0..4 {
        draw(cx, &ws, (390., 780.));
    }
    assert_eq!(
        cx.update(|window, _| window.scale_factor()),
        3.0,
        "the window is at the phone's density"
    );
    let hud = cx.debug_bounds("perf-hud").expect("the HUD is drawn");
    assert_eq!(
        hud.size,
        size(px(HUD.0), px(HUD.1)),
        "the natural size does not follow the scale factor: {hud:?}"
    );
    assert!(
        hud.right() <= px(390.) && hud.bottom() <= px(780.),
        "inside the phone's window: {hud:?}"
    );
}

/// A corner saved at another window size is re-clamped for the window it is drawn in, never
/// shrunk: on a phone the old desktop corner still leaves the natural panel, clear of the dock.
#[cfg(feature = "perf-hud")]
#[gpui::test]
fn a_saved_hud_corner_is_re_clamped_on_a_phone(cx: &mut TestAppContext) {
    let _hud = crate::perf_hud::test_lock();
    let (ws, cx) = open_with_note(cx);
    show_hud(cx, &ws, Some((900., 700.)));
    draw(cx, &ws, (390., 780.));
    draw(cx, &ws, (390., 780.));
    let hud = cx.debug_bounds("perf-hud").expect("the HUD is drawn");
    assert_eq!(
        hud.size,
        size(px(HUD.0), px(HUD.1)),
        "the saved corner never sets the size: {hud:?}"
    );
    assert!(
        hud.origin.x >= px(8.) && hud.origin.y >= px(8.),
        "the old corner is inside: {hud:?}"
    );
    assert!(
        hud.right() <= px(390. - 8.) && hud.bottom() <= px(780. - 8.),
        "the old corner is clamped to the phone: {hud:?}"
    );
    let search = cx
        .debug_bounds("bb-search")
        .expect("the dock's search button");
    assert!(
        hud.bottom() <= search.top() - px(8.),
        "the clamped corner is above the dock: {hud:?} {search:?}"
    );
    ws.update(cx, |_, cx| {
        crate::perf_hud::developer_mode_changed(false, cx)
    });
}

// ---- text drag

#[gpui::test]
fn text_drag_same_block_preview_drops_where_it_shows(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_text(cx, "# N\n\none two three four five\n");
    draw(cx, &ws, (1200., 800.));
    let (block, _) = text_block(&ws, cx);
    let text = body_text(&ws, cx, block);
    let two = text.find("two").expect("the run");
    let four = text.find("four").expect("the slot");
    select_text(&ws, cx, block, two, two + 3);
    draw(cx, &ws, (1200., 800.));
    let press = caret_point(&ws, cx, block, two + 1) + point(px(1.), px(6.));
    let target = caret_point(&ws, cx, block, four) + point(px(1.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        target,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1200., 800.));
    assert!(text_drag_active(&ws, cx), "the run is held");
    // The slot rule reads the paragraph WITHOUT the run: aim at that layout's
    // word edge (a second move, after the stable layout has been cached).
    let (stable, _) = ws
        .read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_drag_preview_texts_debug()
        })
        .map(|(_, stable, text, _)| (stable, text))
        .expect("the same-block preview");
    let stable_four = stable.text.find("four").expect("the stable slot");
    let aim = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        let cache = e.cache.borrow();
        let l = cache.get(&block).expect("the stable layout");
        l.position_for(stable_four) + point(px(1.), px(6.))
    });
    cx.simulate_mouse_move(aim, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    let slot = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .text_drag_preview_debug()
    });
    let (_, slot, carried) = slot.expect("the same-block preview");
    assert_eq!(slot, four, "the drop byte is the stable word edge");
    assert_eq!(carried.len(), 3, "the tinted run is 'two'");
    let (preview_text, shapes) = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        (
            e.text_drag_preview_texts_debug()
                .map(|(_, _, t, _)| t.plain_text()),
            e.text_drag_shape_calls_debug(),
        )
    });
    assert_eq!(
        preview_text.as_deref(),
        Some("one three two four five"),
        "the held paragraph is the dropped paragraph"
    );
    // A same-slot pointer move shapes nothing.
    let nudge = aim + point(px(1.), px(0.));
    cx.simulate_mouse_move(
        nudge,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1200., 800.));
    assert_eq!(
        ws.read_with(cx, |w, cx| w
            .editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .text_drag_shape_calls_debug()),
        shapes,
        "a same-slot pointer move reshaped the paragraph"
    );
    cx.simulate_mouse_up(nudge, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    assert_eq!(
        body_text(&ws, cx, block),
        "one three two four five",
        "the drop lands at the preview's one slot"
    );
    crate::design::motion::set_test_level(None);
}

/// The block whose text holds `needle`: any text unit but the title, headings
/// included (the kind matrix needs them).
fn block_with_text(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    needle: &str,
) -> delu_doc::model::BlockId {
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note is open").read(cx);
        e.core
            .units()
            .into_iter()
            .find(|u| {
                u.text
                    && u.id != crate::editor::core::TITLE
                    && e.core
                        .text_of(u.id)
                        .is_some_and(|t| t.text.contains(needle))
            })
            .map(|u| u.id)
            .expect("a block with the run")
    })
}

/// The drop's text built from the stable paragraph and the run at `at`, with
/// the destination seams the move adds: a space where two non-spaces meet.
fn v4_expected_with_run(stable: &str, at: usize, run: &str) -> String {
    let at = at.min(stable.len());
    let before = stable[..at].chars().next_back();
    let after = stable[at..].chars().next();
    let first = run.chars().next();
    let last = run.chars().next_back();
    let mut out = String::with_capacity(stable.len() + run.len() + 2);
    out.push_str(&stable[..at]);
    if before.is_some_and(|c| !c.is_whitespace()) && first.is_some_and(|c| !c.is_whitespace()) {
        out.push(' ');
    }
    out.push_str(run);
    if last.is_some_and(|c| !c.is_whitespace()) && after.is_some_and(|c| !c.is_whitespace()) {
        out.push(' ');
    }
    out.push_str(&stable[at..]);
    out
}

/// The two sides of one whitespace character are the same visual slot; the
/// edged pointer may land on either.
fn v4_same_slot(stable: &str, a: usize, b: usize) -> bool {
    a == b
        || (a.min(b) + 1 == a.max(b)
            && stable
                .get(a.min(b)..a.max(b))
                .is_some_and(|s| s.chars().all(char::is_whitespace)))
}

/// How the pointer's slot should be read for this call: the normal aim, the
/// look-refresh rule (re-read only while the pointer is on the source row), or
/// the kept slot (a scroll does not re-read).
#[derive(Clone, Copy, PartialEq)]
enum V4SlotRule {
    Aim,
    Look,
}

fn v4_word_edge(text: &str, offset: usize) -> bool {
    offset <= text.len()
        && (offset == 0
            || offset == text.len()
            || text[..offset]
                .chars()
                .next_back()
                .is_some_and(char::is_whitespace)
            || text[offset..]
                .chars()
                .next()
                .is_some_and(char::is_whitespace))
}

/// The nearest word edge to `at` on the pointer's row of `l`, from the
/// layout's own positions. The test's aim, not a copy of the editor's hit
/// test: the two sides of a space are the same place and are checked as a
/// pair by [`v4_slot_ok`].
fn v4_nearest_edge(
    l: &crate::editor::text::TextLayout,
    text: &str,
    at: gpui::Point<gpui::Pixels>,
) -> Option<usize> {
    let top = l.bounds.top();
    let bottom = l.bounds.bottom();
    let y = at.y.clamp(top, bottom - px(0.5));
    let row = l.row_at_y(y - top);
    let range = l.row_range(row)?;
    let mut edges = vec![range.start, range.end];
    let slice = text.get(range.clone())?;
    for (i, c) in slice.char_indices() {
        if c.is_whitespace() {
            edges.push(range.start + i);
            edges.push(range.start + i + c.len_utf8());
        }
    }
    edges.sort_unstable();
    edges.dedup();
    edges.retain(|o| v4_word_edge(text, *o));
    let x_of = |o: usize| {
        if o == range.end {
            l.position_at_row_end(o).x
        } else {
            l.position_for(o).x
        }
    };
    let d = |o: usize| f32::from((x_of(o) - at.x).abs());
    edges.into_iter().min_by(|a, b| d(*a).total_cmp(&d(*b)))
}

/// At rest the held preview must paint every word at full ink.
fn v4_assert_rest_ink(ws: &Entity<Workspace>, cx: &mut VisualTestContext, what: &str) {
    let ink = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .text_drag_preview_ink_debug()
    });
    if let Some(units) = ink {
        for (range, opacity) in units {
            assert!(
                (opacity - 1.).abs() < 1e-3,
                "{what}: the word at {range:?} rests at ink {opacity}"
            );
        }
    }
}

/// The slot rule: the aimed edge, or the other side of its one space; a move
/// the source refuses keeps the shown slot.
fn v4_slot_ok(
    l: &crate::editor::text::TextLayout,
    stable: &str,
    aimed: usize,
    old: usize,
    actual: usize,
    accepted: bool,
) -> bool {
    if !accepted {
        return actual == old;
    }
    // The two sides of one space, or the other edge within the app's one-pixel
    // hold (the pointer-move rule the look/scroll re-read uses), are the same
    // visual slot. Every other edge must be the aimed one.
    actual == aimed
        || v4_same_slot(stable, actual, aimed)
        || (l.position_for(actual).x - l.position_for(aimed).x).abs() <= px(1.)
}

/// The editor's `pointer_in_block`: the block's painted row decides.
fn v4_pointer_in_block(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    block: delu_doc::model::BlockId,
    at: gpui::Point<gpui::Pixels>,
) -> bool {
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        let within = |b: gpui::Bounds<gpui::Pixels>| at.y >= b.top() && at.y <= b.bottom();
        if let Some(b) = e.block_bounds.borrow().get(&block) {
            return within(*b);
        }
        e.cache
            .borrow()
            .get(&block)
            .is_some_and(|l| within(l.bounds))
    })
}

/// One same-block move: hold `run` in the block that contains it, aim at the
/// word edge of `slot` in the paragraph without the run, then require every
/// painted glyph of the held frame to equal the dropped one within 0.5 px.
fn v4_accept_move(
    cx: &mut TestAppContext,
    title: &str,
    note: &str,
    run: &str,
    slot: &str,
    width: f32,
    level: crate::design::motion::Level,
    check_slot: bool,
    change: impl FnOnce(&Entity<Workspace>, &mut VisualTestContext, f32) -> (f32, V4SlotRule),
) {
    use crate::design::motion;
    motion::set_test_level(Some(level));
    let (ws, cx) = open_files(cx, &[(title.to_owned(), note.to_owned())]);
    // The held frame glides: run the app's real motion (the test switch)
    // frozen past the longest glide, so the frame the test measures is the
    // settled preview. The glide's own tests step it frame by frame.
    motion::set_reflow_for_test(true);
    motion::freeze(Some(std::time::Duration::from_millis(500)));
    draw(cx, &ws, (width, 900.));
    let block = block_with_text(&ws, cx, run);
    let text = body_text(&ws, cx, block);
    let original = text.clone();
    let at = text.find(run).expect("the run");
    let run_len = run.len();
    select_text(&ws, cx, block, at, at + run_len);
    draw(cx, &ws, (width, 900.));
    let press = caret_point(&ws, cx, block, at + run_len.min(2)) + point(px(1.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        press + point(px(24.), px(0.)),
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (width, 900.));
    assert!(text_drag_active(&ws, cx), "the run is held in {run:?}");
    let old_stable = ws
        .read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_drag_preview_stable_slot_debug()
        })
        .expect("the lifted preview's slot");
    let stable = ws
        .read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_drag_preview_texts_debug()
        })
        .map(|(_, stable, _, _)| stable)
        .expect("the same-block preview");
    let stable_at = stable.text.find(slot).unwrap_or_else(|| {
        panic!("{slot:?} in the without-run text {:?}", stable.text);
    });
    let aim = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        let cache = e.cache.borrow();
        let l = cache.get(&block).expect("the stable layout");
        l.position_for(stable_at) + point(px(1.), px(6.))
    });
    cx.simulate_mouse_move(aim, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
    draw(cx, &ws, (width, 900.));
    // The slot after the aim is the one a look change starts from.
    let pre_change_stable = ws
        .read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_drag_preview_stable_slot_debug()
        })
        .expect("the aimed preview's slot");
    let (width, rule) = change(&ws, cx, width);
    draw(cx, &ws, (width, 900.));
    let in_block = v4_pointer_in_block(&ws, cx, block, aim);
    let base_old = match rule {
        V4SlotRule::Aim => old_stable,
        V4SlotRule::Look => pre_change_stable,
    };
    let aimed = match rule {
        V4SlotRule::Aim => Some(stable_at),
        V4SlotRule::Look if in_block => ws.read_with(cx, |w, cx| {
            let e = w.editor.as_ref().expect("the note").read(cx);
            let cache = e.cache.borrow();
            let l = cache.get(&block).expect("the stable layout");
            v4_nearest_edge(l, &stable.text, aim)
        }),
        V4SlotRule::Look => None,
    };
    let aimed_doc = aimed.map(|edge| {
        ws.read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_drag_preview_real_debug(edge)
        })
        .unwrap_or(edge)
    });
    let accepted = aimed_doc.is_some_and(|edge| {
        ws.read_with(cx, |w, cx| {
            let e = w.editor.as_ref().expect("the note").read(cx);
            e.core.can_move_range(
                (
                    delu_doc::editor::core::Pos::new(block, at),
                    delu_doc::editor::core::Pos::new(block, at + run_len),
                ),
                delu_doc::editor::core::Pos::new(block, edge),
            )
        })
    });
    let (preview_stable, slot_pos, preview_texts) = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        (
            e.text_drag_preview_stable_slot_debug(),
            e.text_drag_preview_debug().map(|(_, o, _)| o),
            e.text_drag_preview_texts_debug()
                .map(|(_, _, text, carried)| (text, carried)),
        )
    });
    let (preview_text, _carried) = preview_texts.expect("the same-block preview");
    let actual = preview_stable.expect("the same-block preview");
    let slot_pos = slot_pos.expect("the same-block preview");
    let preview_plain = preview_text.plain_text();
    if check_slot {
        let aimed_edge = aimed.unwrap_or(base_old);
        let slot_ok = ws.read_with(cx, |w, cx| {
            let e = w.editor.as_ref().expect("the note").read(cx);
            let cache = e.cache.borrow();
            let l = cache.get(&block).expect("the stable layout");
            v4_slot_ok(l, &stable.text, aimed_edge, base_old, actual, accepted)
        });
        assert!(
            slot_ok,
            "the slot is the aimed edge {aimed_edge} (actual {actual}, old {base_old}, accepted {accepted}, in_block {in_block})"
        );
        let actual_doc = ws
            .read_with(cx, |w, cx| {
                w.editor
                    .as_ref()
                    .expect("the note")
                    .read(cx)
                    .text_drag_preview_real_debug(actual)
            })
            .unwrap_or(actual);
        assert_eq!(slot_pos, actual_doc, "the drop byte is the selected edge");
        let expected_plain = v4_expected_with_run(&stable.text, actual, run);
        assert_eq!(
            preview_plain, expected_plain,
            "the held text is the stable text plus the run at the selected edge"
        );
    }
    let _ = crate::editor::text::take_tint_probe();
    let held = painted_glyphs_at(&ws, cx, block, (width, 900.));
    let tint = crate::editor::text::take_tint_probe();
    // A look's settle may re-read the slot while this frame is drawn; the
    // drop and the tint probe are the frame that was just painted, so read
    // the preview again here rather than trusting the earlier snapshot.
    let (preview_text, carried, slot_pos) = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        let p = e.text_drag_preview_debug();
        let t = e
            .text_drag_preview_texts_debug()
            .map(|(_, _, text, carried)| (text, carried));
        match t {
            Some((text, carried)) => (Some(text), Some(carried), p.map(|(_, o, _)| o)),
            None => (None, None, None),
        }
    });
    let preview_text = preview_text.expect("the same-block preview");
    let carried = carried.expect("the same-block preview");
    let slot_pos = slot_pos.expect("the same-block preview");
    let preview_plain = preview_text.plain_text();
    let doc_text = body_text(&ws, cx, block);
    let slot_pos = slot_pos.min(doc_text.len());
    let at_edge = slot_pos == 0
        || slot_pos == doc_text.len()
        || doc_text[..slot_pos]
            .chars()
            .next_back()
            .is_some_and(char::is_whitespace)
        || doc_text[slot_pos..]
            .chars()
            .next()
            .is_some_and(char::is_whitespace);
    assert!(
        at_edge,
        "the slot is a word edge in the document text: {slot_pos:?}"
    );
    assert!(!held.is_empty(), "the held frame paints the block");
    v4_assert_rest_ink(&ws, cx, &format!("{title} at {width}"));
    // The big heading's glyph boxes are taller than its line spacing, so the
    // paragraph's no-overlap check is its own; every kind still compares glyphs.
    let plain = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        e.core.text_of(block).is_some()
            && matches!(e.core.kind_of(block), Some(crate::model::BlockKind::Text))
    });
    if plain {
        assert_disjoint(
            &held.iter().map(|(_, b)| *b).collect::<Vec<_>>(),
            "held painted glyphs",
        );
    }
    let mut segs: Vec<_> = tint
        .iter()
        .filter(|(id, range, _)| {
            *id == block.0 && carried.start <= range.start && range.end <= carried.end
        })
        .map(|(_, range, _)| range.clone())
        .collect();
    segs.sort_by_key(|r| r.start);
    assert!(
        segs.first().is_some_and(|r| r.start == carried.start)
            && segs.last().is_some_and(|r| r.end == carried.end),
        "the carried range is tinted end to end: {tint:?} vs {carried:?}"
    );
    assert!(
        segs.windows(2).all(|w| w[0].end >= w[1].start),
        "the carried tint has no hole: {segs:?}"
    );
    cx.simulate_mouse_up(aim, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (width, 900.));
    assert_eq!(
        body_text(&ws, cx, block),
        preview_plain,
        "the dropped text is the held paragraph, byte for byte"
    );
    let dropped = painted_glyphs_at(&ws, cx, block, (width, 900.));
    assert_eq!(held.len(), dropped.len(), "every held glyph is dropped");
    let by_index: std::collections::HashMap<usize, gpui::Bounds<gpui::Pixels>> =
        dropped.into_iter().collect();
    for (index, held) in &held {
        let after = by_index.get(index).expect("the glyph after the drop");
        assert!(
            (held.origin.x - after.origin.x).abs() <= px(0.5)
                && (held.origin.y - after.origin.y).abs() <= px(0.5),
            "glyph {index} moved: {held:?} -> {after:?}"
        );
    }
    // The note is a file in the test library: leave it as it was so the next
    // case in a sweep still finds its run.
    ws.update(cx, |w, cx| {
        if let Some(ed) = w.editor.clone() {
            ed.update(cx, |e, _| {
                assert!(e.core.undo(), "the drop is one undo step");
            });
        }
    });
    draw(cx, &ws, (width, 900.));
    assert_eq!(
        body_text(&ws, cx, block),
        original,
        "the undo restores the note"
    );
    motion::freeze(None);
    motion::set_reflow_for_test(false);
    motion::set_test_level(None);
}

#[gpui::test]
fn text_drag_v4_every_draggable_kind_held_is_dropped(cx: &mut TestAppContext) {
    use crate::design::motion::Level;
    let head = "# N\n\n";
    let body = "Habits are learned by copying masters every day.";
    let cases: [(&str, String); 8] = [
        ("paragraph", format!("{head}{body}\n")),
        ("heading", format!("{head}## {body}\n")),
        ("bullet", format!("{head}- {body}\n")),
        ("number", format!("{head}1. {body}\n")),
        ("todo", format!("{head}- [ ] {body}\n")),
        ("quote", format!("{head}> {body}\n")),
        ("callout", format!("{head}> [!NOTE]\n> {body}\n")),
        ("nested bullet", format!("{head}- Outer item\n  - {body}\n")),
    ];
    for (name, note) in &cases {
        crate::settings::set_base(false);
        eprintln!("kind {name}");
        v4_accept_move(
            cx,
            &format!("kind-{name}"),
            note,
            "Habits are",
            "copying",
            1000.,
            Level::Off,
            true,
            |_, _, w| (w, V4SlotRule::Aim),
        );
    }
    // The second base style: the same list kinds through list_item_feishu.
    for (name, note) in cases.iter().take(5).skip(2) {
        crate::settings::set_base(true);
        eprintln!("kind {name} (feishu)");
        v4_accept_move(
            cx,
            &format!("kind-{name}"),
            note,
            "Habits are",
            "copying",
            1000.,
            Level::Off,
            true,
            |_, _, w| (w, V4SlotRule::Aim),
        );
    }
    crate::settings::set_base(false);
}

/// The emulator's touch placements, by long press, with the real glyph
/// comparison, at 1x and 2.75x: "harbor" before "for", "reaches the harbor"
/// to the start, and a run that spans lines to an early and a late slot.
#[gpui::test]
fn text_drag_v4_phone_emulator_cases_compare_glyphs(cx: &mut TestAppContext) {
    use crate::design::motion;
    motion::set_test_level(Some(motion::Level::Playful));
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let note = "Morning light reaches the harbor while gulls wheel above the tide. The boats come back with the catch, and it is not noon in the village yet. The bell rings for the fishermen. Fishermen mend their nets while the tide turns in the afternoon.\n\nInside the bakery the windows glow before dawn, and the boats lie above the wooden pier.\n";
    let two_line = "while gulls wheel above the tide. The boats come back with the catch, and it is not noon in the village yet. The bell rings for the fishermen. Fishermen";
    let cases = [
        ("harbor", "for"),
        ("reaches the harbor", "Morning"),
        (two_line, "light"),
        (two_line, "mend"),
    ];
    for scale in [1.0f32, 2.75] {
        for (i, (run, slot)) in cases.iter().enumerate() {
            let (ws, cx) = open_files(cx, &[(format!("phone-{scale}-{i}"), note.to_owned())]);
            cx.simulate_scale_factor_change(scale);
            draw(cx, &ws, (390., 844.));
            let block = block_with_text(&ws, cx, run);
            let text = body_text(&ws, cx, block);
            let at = text.find(run).expect("the run");
            select_text(&ws, cx, block, at, at + run.len());
            draw(cx, &ws, (390., 844.));
            let press = caret_point(&ws, cx, block, at + 1) + point(px(1.), px(6.));
            cx.simulate_event(gpui::LongPressEvent {
                phase: gpui::TouchPhase::Started,
                start_position: press,
                position: press,
            });
            draw(cx, &ws, (390., 844.));
            assert!(text_drag_active(&ws, cx), "{run:?}: the long press holds");
            let old_stable = ws
                .read_with(cx, |w, cx| {
                    w.editor
                        .as_ref()
                        .expect("the note")
                        .read(cx)
                        .text_drag_preview_stable_slot_debug()
                })
                .expect("the lifted slot");
            let stable = ws
                .read_with(cx, |w, cx| {
                    w.editor
                        .as_ref()
                        .expect("the note")
                        .read(cx)
                        .text_drag_preview_texts_debug()
                })
                .map(|(_, stable, _, _)| stable)
                .expect("the preview");
            let stable_at = stable
                .text
                .find(slot)
                .unwrap_or_else(|| panic!("{slot:?} in the stable text {:?}", stable.text));
            let aim = ws.read_with(cx, |w, cx| {
                let e = w.editor.as_ref().expect("the note").read(cx);
                let cache = e.cache.borrow();
                let l = cache.get(&block).expect("the stable layout");
                l.position_for(stable_at) + point(px(1.), px(6.))
            });
            cx.simulate_event(gpui::LongPressEvent {
                phase: gpui::TouchPhase::Moved,
                start_position: press,
                position: aim,
            });
            draw(cx, &ws, (390., 844.));
            let aimed_doc = ws
                .read_with(cx, |w, cx| {
                    w.editor
                        .as_ref()
                        .expect("the note")
                        .read(cx)
                        .text_drag_preview_real_debug(stable_at)
                })
                .unwrap_or(stable_at);
            let accepted = ws.read_with(cx, |w, cx| {
                let e = w.editor.as_ref().expect("the note").read(cx);
                e.core.can_move_range(
                    (
                        delu_doc::editor::core::Pos::new(block, at),
                        delu_doc::editor::core::Pos::new(block, at + run.len()),
                    ),
                    delu_doc::editor::core::Pos::new(block, aimed_doc),
                )
            });
            let (preview_stable, slot_pos, preview_texts) = ws.read_with(cx, |w, cx| {
                let e = w.editor.as_ref().expect("the note").read(cx);
                (
                    e.text_drag_preview_stable_slot_debug(),
                    e.text_drag_preview_debug().map(|(_, o, _)| o),
                    e.text_drag_preview_texts_debug()
                        .map(|(_, _, text, carried)| (text, carried)),
                )
            });
            let (preview_text, _) = preview_texts.expect("the preview");
            let preview_plain = preview_text.plain_text();
            let actual = preview_stable.expect("the slot");
            let slot_ok = ws.read_with(cx, |w, cx| {
                let e = w.editor.as_ref().expect("the note").read(cx);
                let cache = e.cache.borrow();
                let l = cache.get(&block).expect("the stable layout");
                v4_slot_ok(l, &stable.text, stable_at, old_stable, actual, accepted)
            });
            assert!(
                slot_ok,
                "{run:?} at {scale}x: the slot is the aimed edge {stable_at}, got {actual} (old {old_stable}, accepted {accepted})"
            );
            let actual_doc = ws
                .read_with(cx, |w, cx| {
                    w.editor
                        .as_ref()
                        .expect("the note")
                        .read(cx)
                        .text_drag_preview_real_debug(actual)
                })
                .unwrap_or(actual);
            assert_eq!(
                slot_pos.expect("the drop byte"),
                actual_doc,
                "{run:?} at {scale}x: the drop byte is the selected edge"
            );
            assert_eq!(
                preview_plain,
                v4_expected_with_run(&stable.text, actual, run),
                "{run:?} at {scale}x: the held text is the stable text plus the run"
            );
            let held = painted_glyphs_at(&ws, cx, block, (390., 844.));
            assert!(
                !held.is_empty(),
                "{run:?} at {scale}x paints the held frame"
            );
            v4_assert_rest_ink(&ws, cx, &format!("{run:?} at {scale}x"));
            cx.simulate_event(gpui::LongPressEvent {
                phase: gpui::TouchPhase::Ended,
                start_position: press,
                position: aim,
            });
            draw(cx, &ws, (390., 844.));
            assert_eq!(
                body_text(&ws, cx, block),
                preview_plain,
                "{run:?} at {scale}x: the drop is the held text"
            );
            let dropped = painted_glyphs_at(&ws, cx, block, (390., 844.));
            assert_eq!(
                held.len(),
                dropped.len(),
                "{run:?} at {scale}x: every held glyph is dropped"
            );
            let by_index: std::collections::HashMap<usize, gpui::Bounds<gpui::Pixels>> =
                dropped.into_iter().collect();
            for (index, held) in &held {
                let after = by_index
                    .get(index)
                    .unwrap_or_else(|| panic!("{run:?} at {scale}x: glyph {index} after the drop"));
                assert!(
                    (held.origin.x - after.origin.x).abs() <= px(0.5)
                        && (held.origin.y - after.origin.y).abs() <= px(0.5),
                    "{run:?} at {scale}x glyph {index} moved: {held:?} -> {after:?}"
                );
            }
        }
    }
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, false));
    motion::set_test_level(None);
}

/// A slot change shapes the preview once; a 30k paragraph costs one shape per
/// slot, not one per glyph (the old shaping_fits_a_frame's regression).
#[gpui::test]
fn text_drag_v4_a_slot_change_shapes_once(cx: &mut TestAppContext) {
    use crate::design::motion;
    motion::set_test_level(Some(motion::Level::Off));
    let normal = "one two three four five six seven eight nine ten eleven twelve thirteen fourteen"
        .to_owned();
    let mut big = String::new();
    for i in 0..3000 {
        big.push_str(if i % 2 == 0 {
            "alpha beta "
        } else {
            "gamma delta "
        });
    }
    for (name, body) in [("normal", normal), ("big30k", big)] {
        let (ws, cx) = open_files(
            cx,
            &[(format!("shapes-{name}"), format!("# N\n\n{body}\n"))],
        );
        draw(cx, &ws, (1440., 900.));
        let block = block_with_text(&ws, cx, if name == "normal" { "one" } else { "alpha" });
        let text = body_text(&ws, cx, block);
        let a = text.find(' ').map_or(1, |i| i + 1);
        select_text(&ws, cx, block, 0, a.saturating_add(10).min(text.len() / 3));
        draw(cx, &ws, (1440., 900.));
        let press = caret_point(&ws, cx, block, a + 2) + point(px(1.), px(6.));
        cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
        cx.simulate_mouse_move(
            press + point(px(24.), px(0.)),
            Some(gpui::MouseButton::Left),
            gpui::Modifiers::none(),
        );
        draw(cx, &ws, (1440., 900.));
        let points = ws.read_with(cx, |w, cx| {
            let e = w.editor.as_ref().expect("the note").read(cx);
            let stable = e
                .text_drag_preview_texts_debug()
                .map(|(_, stable, _, _)| stable)
                .expect("the preview");
            let cache = e.cache.borrow();
            let l = cache.get(&block).expect("the stable layout");
            let mut starts = vec![];
            for (i, c) in stable.text.char_indices() {
                if c.is_whitespace() {
                    let s = i + c.len_utf8();
                    if s < stable.text.len() {
                        starts.push(s);
                    }
                }
            }
            let p1 = starts.get(3).copied().unwrap_or(stable.text.len() / 4);
            let p2 = starts.get(8).copied().unwrap_or(stable.text.len() / 2);
            vec![
                l.position_for(p1) + point(px(1.), px(6.)),
                l.position_for(p2) + point(px(1.), px(6.)),
            ]
        });
        let before = ws.read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_drag_shape_calls_debug()
        });
        for n in 0..24 {
            cx.simulate_mouse_move(
                points[n % 2],
                Some(gpui::MouseButton::Left),
                gpui::Modifiers::none(),
            );
            draw(cx, &ws, (1440., 900.));
        }
        let calls = ws.read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_drag_shape_calls_debug()
        }) - before;
        assert_eq!(
            calls, 24,
            "{name}: one shape per slot change, not per glyph"
        );
    }
    motion::set_test_level(None);
}

/// Every word-edge slot of the Talent paragraph, for the six run shapes, at
/// 1440, 1000 and 390, Off. One window per width; each drop is undone.
#[gpui::test]
fn text_drag_v4_slot_sweep(cx: &mut TestAppContext) {
    use crate::design::motion::{self, Level};
    motion::set_test_level(Some(Level::Off));
    let note = format!("# Talent is a rumour\n\n{V4_P1}\n\n{V4_P2}\n");
    let two_line = "matters for drawing, is a set of habits: measuring one thing against another, looking at the gap";
    let runs = [
        "matters",
        "measuring one thing",
        two_line,
        "Nobody is born",
        "best argument I know.",
        "Edwards built a whole course on this",
    ];
    let edges = |text: &str| {
        let mut out = vec![0, text.len()];
        for (i, c) in text.char_indices() {
            if c.is_whitespace() {
                out.push(i);
                out.push(i + c.len_utf8());
            }
        }
        out.sort_unstable();
        out.dedup();
        out.retain(|o| {
            *o <= text.len()
                && (*o == 0
                    || *o == text.len()
                    || text[..*o]
                        .chars()
                        .next_back()
                        .is_some_and(char::is_whitespace)
                    || text[*o..].chars().next().is_some_and(char::is_whitespace))
        });
        out
    };
    for (wi, width) in [1440., 1000., 390.].into_iter().enumerate() {
        let (ws, cx) = open_files(cx, &[(format!("sweep-{wi}"), note.clone())]);
        draw(cx, &ws, (width, 900.));
        let block = block_with_text(&ws, cx, "Nobody is born");
        for (ri, run) in runs.iter().enumerate() {
            let text = body_text(&ws, cx, block);
            let at = text.find(run).unwrap_or_else(|| panic!("run {ri} {run:?}"));
            // One lift gives the stable paragraph and its slot positions.
            select_text(&ws, cx, block, at, at + run.len());
            draw(cx, &ws, (width, 900.));
            let original = glyph_map(painted_glyphs_at(&ws, cx, block, (width, 900.)));
            let press = caret_point(&ws, cx, block, at + 1) + point(px(1.), px(6.));
            cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
            cx.simulate_mouse_move(
                press + point(px(24.), px(0.)),
                Some(gpui::MouseButton::Left),
                gpui::Modifiers::none(),
            );
            draw(cx, &ws, (width, 900.));
            let (stable_text, aims, aimed_bytes) = ws.read_with(cx, |w, cx| {
                let e = w.editor.as_ref().expect("the note").read(cx);
                let stable = e
                    .text_drag_preview_texts_debug()
                    .map(|(_, stable, _, _)| stable)
                    .expect("the preview");
                let cache = e.cache.borrow();
                let l = cache.get(&block).expect("the stable layout");
                let aimed_bytes = edges(&stable.text);
                let aims: Vec<_> = aimed_bytes
                    .iter()
                    .map(|o| l.position_for(*o) + point(px(1.), px(6.)))
                    .collect();
                (stable.text, aims, aimed_bytes)
            });
            assert!(!aims.is_empty(), "run {ri} has slots");
            for (ei, aim) in aims.iter().enumerate() {
                // The two home cases are explicit: an aim within the shared 8 px slop of the
                // press, or the run's own seam (its slot maps to a byte inside the run).
                let old_stable = ws
                    .read_with(cx, |w, cx| {
                        w.editor
                            .as_ref()
                            .expect("the note")
                            .read(cx)
                            .text_drag_preview_stable_slot_debug()
                    })
                    .expect("the shown slot");
                cx.simulate_mouse_move(
                    *aim,
                    Some(gpui::MouseButton::Left),
                    gpui::Modifiers::none(),
                );
                draw(cx, &ws, (width, 900.));
                let aimed = aimed_bytes[ei];
                let aimed_doc = ws
                    .read_with(cx, |w, cx| {
                        w.editor
                            .as_ref()
                            .expect("the note")
                            .read(cx)
                            .text_drag_preview_real_debug(aimed)
                    })
                    .unwrap_or(aimed);
                let accepted = ws.read_with(cx, |w, cx| {
                    let e = w.editor.as_ref().expect("the note").read(cx);
                    e.core.can_move_range(
                        (
                            delu_doc::editor::core::Pos::new(block, at),
                            delu_doc::editor::core::Pos::new(block, at + run.len()),
                        ),
                        delu_doc::editor::core::Pos::new(block, aimed_doc),
                    )
                });
                // The seam's home edges: the stable seam and, when a space sits at it, both
                // sides of that space. Edges that map back inside the run are its own place too.
                let seam = ws
                    .read_with(cx, |w, cx| {
                        w.editor
                            .as_ref()
                            .expect("the note")
                            .read(cx)
                            .text_drag_preview_stable_of_real_debug(at)
                    })
                    .expect("the seam");
                let bytes = stable_text.as_bytes();
                let space = if bytes.get(seam) == Some(&b' ') {
                    Some(seam)
                } else if seam > 0 && bytes.get(seam - 1) == Some(&b' ') {
                    Some(seam - 1)
                } else {
                    None
                };
                let on_seam = match space {
                    Some(k) => aimed == k || aimed == k + 1,
                    None => aimed == seam,
                } || (aimed_doc >= at && aimed_doc <= at + run.len());
                let slop = f64::from(f32::from(gpui::GestureTuning::default().touch_slop));
                let in_slop = (*aim - press).magnitude() <= slop;
                let (preview_stable, slot_pos, preview_home, preview_texts) =
                    ws.read_with(cx, |w, cx| {
                        let e = w.editor.as_ref().expect("the note").read(cx);
                        (
                            e.text_drag_preview_stable_slot_debug(),
                            e.text_drag_preview_debug().map(|(_, o, _)| o),
                            e.text_drag_preview_home_debug(),
                            e.text_drag_preview_texts_debug()
                                .map(|(_, _, t, c)| (t.plain_text(), c)),
                        )
                    });
                if in_slop || on_seam {
                    assert_eq!(
                        preview_home,
                        Some(true),
                        "run {ri} slot {ei}: home (slop {in_slop}, seam {on_seam}; aimed {aimed} -> {aimed_doc})"
                    );
                    assert_eq!(
                        ws.read_with(cx, |w, cx| w
                            .editor
                            .as_ref()
                            .expect("the note")
                            .read(cx)
                            .text_drag_target_debug()),
                        None,
                        "run {ri} slot {ei}: home is not a move"
                    );
                    assert_eq!(
                        preview_texts.map(|(t, _)| t).as_deref(),
                        Some(text.as_str()),
                        "run {ri} slot {ei}: a home frame is the document's own paragraph"
                    );
                    assert_eq!(
                        glyph_map(painted_glyphs_at(&ws, cx, block, (width, 900.))),
                        original,
                        "run {ri} slot {ei}: a home frame is the original by glyph"
                    );
                    cx.simulate_mouse_up(*aim, gpui::MouseButton::Left, gpui::Modifiers::none());
                    draw(cx, &ws, (width, 900.));
                    assert_eq!(
                        body_text(&ws, cx, block),
                        text,
                        "run {ri} slot {ei}: a release at home edits nothing"
                    );
                    let undone = ws.update(cx, |w, cx| {
                        let Some(ed) = w.editor.clone() else {
                            return false;
                        };
                        ed.update(cx, |e, _| e.core.undo())
                    });
                    assert!(!undone, "run {ri} slot {ei}: home left no undo step");
                } else {
                    assert!(
                        accepted,
                        "run {ri} slot {ei}: every slot outside the 8 px slop is reachable (aimed {aimed} -> {aimed_doc}, old {old_stable})"
                    );
                    assert_eq!(
                        preview_home,
                        Some(false),
                        "run {ri} slot {ei}: an aimed slot is not home"
                    );
                    assert_eq!(
                        preview_stable,
                        Some(aimed),
                        "run {ri} slot {ei}: the slot is the aimed edge {aimed} (old {old_stable})"
                    );
                    assert_eq!(
                        slot_pos.expect("the drop byte"),
                        aimed_doc,
                        "run {ri} slot {ei}: the drop byte is the aimed edge"
                    );
                    let (preview_plain, carried) = preview_texts.expect("the preview");
                    assert_eq!(
                        preview_plain,
                        v4_expected_with_run(&stable_text, aimed, run),
                        "run {ri} slot {ei}: the held text is the stable text plus the run at the aimed edge"
                    );
                    let held = painted_glyphs_at(&ws, cx, block, (width, 900.));
                    v4_assert_rest_ink(&ws, cx, &format!("run {ri} slot {ei}"));
                    assert!(
                        !held.is_empty(),
                        "run {ri} slot {ei} paints the held block ({stable_text:?})"
                    );
                    let held_map = glyph_map(held);
                    cx.simulate_mouse_up(*aim, gpui::MouseButton::Left, gpui::Modifiers::none());
                    draw(cx, &ws, (width, 900.));
                    assert_eq!(
                        body_text(&ws, cx, block),
                        preview_plain,
                        "run {ri} slot {ei} dropped the held paragraph"
                    );
                    let dropped = glyph_map(painted_glyphs_at(&ws, cx, block, (width, 900.)));
                    assert_eq!(
                        held_map.len(),
                        dropped.len(),
                        "run {ri} slot {ei}: every held glyph is dropped"
                    );
                    for (index, held) in &held_map {
                        let after = dropped.get(index).unwrap_or_else(|| {
                            panic!("run {ri} slot {ei}: glyph {index} after the drop")
                        });
                        assert!(
                            (held.origin.x - after.origin.x).abs() <= px(0.5)
                                && (held.origin.y - after.origin.y).abs() <= px(0.5),
                            "run {ri} slot {ei} glyph {index} moved: {held:?} -> {after:?}"
                        );
                    }
                    let _ = carried;
                    let undone = ws.update(cx, |w, cx| {
                        let Some(ed) = w.editor.clone() else {
                            return false;
                        };
                        ed.update(cx, |e, _| e.core.undo())
                    });
                    assert!(undone, "run {ri} slot {ei}: one undo");
                    draw(cx, &ws, (width, 900.));
                    assert_eq!(
                        body_text(&ws, cx, block),
                        text,
                        "run {ri} slot {ei}: one undo restores the paragraph"
                    );
                }
                // Lift the same run again for the next slot.
                select_text(&ws, cx, block, at, at + run.len());
                draw(cx, &ws, (width, 900.));
                cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
                cx.simulate_mouse_move(
                    press + point(px(24.), px(0.)),
                    Some(gpui::MouseButton::Left),
                    gpui::Modifiers::none(),
                );
                draw(cx, &ws, (width, 900.));
            }
            // The leftover lift is cancelled, never dropped.
            cx.simulate_keystrokes("escape");
            draw(cx, &ws, (width, 900.));
            assert!(
                !text_drag_active(&ws, cx),
                "run {ri}: escape ends the leftover lift"
            );
            assert_eq!(
                body_text(&ws, cx, block),
                text,
                "run {ri}: the leftover lift never edited"
            );
        }
    }
    motion::set_test_level(None);
}

/// The five QA placements A-E, every size and motion level: the held frame is
/// the drop for each, with the slot read in the paragraph without the run.
#[gpui::test]
fn text_drag_v4_qa_a_e_every_size_and_level(cx: &mut TestAppContext) {
    use crate::design::motion::Level;
    let note = format!("# Talent is a rumour\n\n{V4_P1}\n\n{V4_P2}\n");
    let two_line = "matters for drawing, is a set of habits: measuring one thing against another, looking at the gap";
    let cases = [
        ("A", "Habits are", "matters"),
        ("B", "Nobody is born", "before-and-after"),
        ("C", "measuring one thing", "before-and-after"),
        ("D", "portraits in her book", "Habits"),
        ("E", two_line, "Nobody"),
    ];
    for (name, run, slot) in cases {
        for width in [1440., 1000., 390.] {
            for level in [Level::Off, Level::Gentle, Level::Playful] {
                eprintln!("QA {name} {width} {level:?}");
                v4_accept_move(
                    cx,
                    &format!("QA-{name}-{width}-{level:?}"),
                    &note,
                    run,
                    slot,
                    width,
                    level,
                    true,
                    |_, _, w| (w, V4SlotRule::Aim),
                );
            }
        }
    }
}

/// Held through a look change, the frame still equals the drop: the preview
/// element and its stable companion are re-laid out and the slot re-read on
/// the fresh legend.
#[gpui::test]
fn text_drag_v4_held_is_dropped_after_look_changes(cx: &mut TestAppContext) {
    use crate::design::motion::Level;
    let note = format!("# Talent is a rumour\n\n{V4_P1}\n\n{V4_P2}\n");
    let (run, slot) = ("Habits are", "matters");
    v4_accept_move(
        cx,
        "look-1",
        &note,
        run,
        slot,
        1440.,
        Level::Off,
        false,
        |_, _, w| {
            crate::themes::set_doc_size("large");
            (w, V4SlotRule::Look)
        },
    );
    crate::themes::set_doc_size("");
    v4_accept_move(
        cx,
        "look-2",
        &note,
        run,
        slot,
        1440.,
        Level::Off,
        false,
        |_, _, w| {
            crate::themes::set_doc_size("18");
            (w, V4SlotRule::Look)
        },
    );
    crate::themes::set_doc_size("");
    v4_accept_move(
        cx,
        "look-3",
        &note,
        run,
        slot,
        1440.,
        Level::Off,
        false,
        |_, _, w| {
            crate::themes::select("craft");
            (w, V4SlotRule::Look)
        },
    );
    crate::themes::select("feishu");
    v4_accept_move(
        cx,
        "look-4",
        &note,
        run,
        slot,
        1440.,
        Level::Off,
        false,
        |ws, cx, w| {
            draw(cx, ws, (w - 120., 900.));
            (w - 120., V4SlotRule::Look)
        },
    );
    v4_accept_move(
        cx,
        "look-5",
        &note,
        run,
        slot,
        1440.,
        Level::Off,
        false,
        |ws, cx, w| {
            ws.update(cx, |w, cx| {
                if let Some(ed) = w.editor.clone() {
                    ed.update(cx, |e, _| e.page.scroll_by(px(40.)));
                }
            });
            (w, V4SlotRule::Look)
        },
    );
}

/// The pointer stays on the settled paragraph through a look change: the slot
/// is re-read to the nearest edge there, not the edge the old legend held.
#[gpui::test]
fn text_drag_v4_look_inside_re_reads_the_settled_slot(cx: &mut TestAppContext) {
    use crate::design::motion::Level;
    let note = format!("# Talent is a rumour\n\n{V4_P1}\n\n{V4_P2}\n");
    v4_accept_move(
        cx,
        "look-inside",
        &note,
        "Habits are",
        "matters",
        1440.,
        Level::Off,
        true,
        |_, _, w| {
            crate::themes::set_doc_size("large");
            (w, V4SlotRule::Look)
        },
    );
    crate::themes::set_doc_size("");
}

/// The pointer is off the paragraph after the change: the shown slot and the
/// drop stay exactly where the held frame left them.
#[gpui::test]
fn text_drag_v4_look_outside_keeps_the_shown_slot(cx: &mut TestAppContext) {
    use crate::design::motion::Level;
    let note = format!("# Talent is a rumour\n\n{V4_P1}\n\n{V4_P2}\n");
    v4_accept_move(
        cx,
        "look-outside",
        &note,
        "Habits are",
        "matters",
        1440.,
        Level::Off,
        true,
        |ws, cx, w| {
            ws.update(cx, |w, cx| {
                if let Some(ed) = w.editor.clone() {
                    ed.update(cx, |e, _| e.page.scroll_by(px(600.)));
                }
            });
            (w, V4SlotRule::Look)
        },
    );
}

/// A scroll moves the content under the unmoved pointer: the slot is re-read
/// from the scrolled legend after the scroll's frame.
#[gpui::test]
fn text_drag_v4_scroll_re_reads_the_slot(cx: &mut TestAppContext) {
    use crate::design::motion::Level;
    let note = format!("# Talent is a rumour\n\n{V4_P1}\n\n{V4_P2}\n");
    v4_accept_move(
        cx,
        "scroll-read",
        &note,
        "Habits are",
        "matters",
        1440.,
        Level::Off,
        true,
        |ws, cx, w| {
            ws.update(cx, |w, cx| {
                if let Some(ed) = w.editor.clone() {
                    ed.update(cx, |e, _| e.page.scroll_by(px(40.)));
                }
            });
            (w, V4SlotRule::Look)
        },
    );
}

/// A mark and a find hit on the word before the slot survive when the run ends
/// in the same letters as that word: the insertion must not be found inside it.
#[gpui::test]
fn text_drag_v4_mark_beside_the_slot_survives(cx: &mut TestAppContext) {
    use crate::delu_reader::marks::Mark;
    use crate::design::motion;
    use delu_annot::Kind;
    motion::set_test_level(Some(motion::Level::Off));
    for (i, (note, second_the)) in [
        ("# N\n\nwe are the cat\n", false),
        ("# N\n\nthe cat and the dog\n", true),
    ]
    .into_iter()
    .enumerate()
    {
        let (ws, cx) = open_files(cx, &[(format!("beside-{i}"), note.to_owned())]);
        draw(cx, &ws, (1440., 900.));
        let block = block_with_text(&ws, cx, "cat");
        let text = body_text(&ws, cx, block);
        let (run, run_len) = if second_the {
            let at = text.rfind("the").expect("the second the");
            (at..at + 3, 3)
        } else {
            let at = text.find("we are").expect("the run");
            (at..at + "we are".len(), "we are".len())
        };
        let run_text = text[run.clone()].to_owned();
        let mark_at = text.find("the").expect("the word before the slot");
        let mark = mark_at..mark_at + 3; // "the", the word before the slot
        select_text(&ws, cx, block, run.start, run.start + run_len);
        draw(cx, &ws, (1440., 900.));
        let press = caret_point(&ws, cx, block, run.start + 1) + point(px(1.), px(6.));
        cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
        cx.simulate_mouse_move(
            press + point(px(24.), px(0.)),
            Some(gpui::MouseButton::Left),
            gpui::Modifiers::none(),
        );
        draw(cx, &ws, (1440., 900.));
        let stable = ws
            .read_with(cx, |w, cx| {
                w.editor
                    .as_ref()
                    .expect("the note")
                    .read(cx)
                    .text_drag_preview_texts_debug()
            })
            .map(|(_, stable, _, _)| stable)
            .expect("the preview");
        let stable_at = stable.text.find("cat").expect("the slot");
        let aim = ws.read_with(cx, |w, cx| {
            let e = w.editor.as_ref().expect("the note").read(cx);
            let cache = e.cache.borrow();
            let l = cache.get(&block).expect("the stable layout");
            l.position_for(stable_at) + point(px(1.), px(6.))
        });
        cx.simulate_mouse_move(aim, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
        draw(cx, &ws, (1440., 900.));
        let (slot_stable, preview_plain) = ws.read_with(cx, |w, cx| {
            let e = w.editor.as_ref().expect("the note").read(cx);
            (
                e.text_drag_preview_stable_slot_debug(),
                e.text_drag_preview_texts_debug()
                    .map(|(_, _, t, _)| t.plain_text())
                    .expect("the preview"),
            )
        });
        let expected = v4_expected_with_run(&stable.text, stable_at, &run_text);
        assert_eq!(
            preview_plain, expected,
            "the held text is the stable plus the run"
        );
        assert!(
            v4_same_slot(&stable.text, slot_stable.expect("the slot"), stable_at),
            "the slot is the aimed edge"
        );
        ws.update(cx, |w, cx| {
            let ed = w.editor.as_ref().expect("the note").clone();
            ed.update(cx, |e, cx| {
                e.margin.by_block.insert(
                    block.0,
                    vec![Mark {
                        ann: "before".into(),
                        range: mark.clone(),
                        kind: Kind::Comment,
                        quote: text[mark.clone()].to_string(),
                        at: 0,
                    }],
                );
                e.set_find_hits_for_test(block, vec![mark.clone()]);
                cx.notify();
            });
        });
        let map = ws.read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_drag_preview_map(mark.clone())
        });
        assert_eq!(
            map,
            Some(0..3),
            "the word before the slot maps to the preview's first word (case {i})"
        );
        let mapped = map.expect("the mapped word");
        crate::editor::text::deco_probe::start();
        draw(cx, &ws, (1440., 900.));
        let deco = crate::editor::text::deco_probe::take();
        for kind in ["mark", "find"] {
            let got: Vec<_> = deco
                .iter()
                .filter(|(id, k, ..)| *id == block.0 && *k == kind)
                .map(|(_, _, r, _, _)| r.clone())
                .collect();
            assert!(
                got.contains(&mapped),
                "{kind} on the word before the slot is painted (case {i}): {got:?}"
            );
        }
        cx.simulate_mouse_up(aim, gpui::MouseButton::Left, gpui::Modifiers::none());
        draw(cx, &ws, (1440., 900.));
    }
    motion::set_test_level(None);
}

/// Delu's underlines and author highlights, and find hits, are mapped through
/// the move and painted where the drop will put them; a mark the run splits is
/// gone, as it is after the drop.
#[gpui::test]
fn text_drag_v4_marks_and_find_hits_follow_the_move(cx: &mut TestAppContext) {
    use crate::delu_reader::marks::Mark;
    use crate::design::motion;
    use delu_annot::Kind;
    motion::set_test_level(Some(motion::Level::Off));
    let (ws, cx) = open_with_text(cx, &format!("# Talent is a rumour\n\n{V4_P1}\n\n{V4_P2}\n"));
    draw(cx, &ws, (1440., 900.));
    let block = block_with_text(&ws, cx, "Habits are");
    let text = body_text(&ws, cx, block);
    let at = text.find("Habits are").expect("the run");
    let run = at..at + "Habits are".len();
    let m = text.find("matters").expect("the slot word");
    let matters = m..m + "matters".len();
    let e = text.find("Edwards").expect("a word after the run");
    let edwards = e..e + "Edwards".len();
    let split = run.start + 2..run.end + 5;
    ws.update(cx, |w, cx| {
        let ed = w.editor.as_ref().expect("the note").clone();
        ed.update(cx, |e, cx| {
            e.set_find_hits_for_test(block, vec![run.clone(), edwards.clone()]);
            cx.notify();
        });
    });
    draw(cx, &ws, (1440., 900.));
    select_text(&ws, cx, block, run.start, run.end);
    draw(cx, &ws, (1440., 900.));
    let press = caret_point(&ws, cx, block, run.start + 2) + point(px(1.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        press + point(px(24.), px(0.)),
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1440., 900.));
    let stable = ws
        .read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_drag_preview_texts_debug()
        })
        .map(|(_, stable, _, _)| stable)
        .expect("the same-block preview");
    let stable_at = stable.text.find("matters").expect("the stable slot");
    let aim = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        let cache = e.cache.borrow();
        let l = cache.get(&block).expect("the stable layout");
        l.position_for(stable_at) + point(px(1.), px(6.))
    });
    cx.simulate_mouse_move(aim, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    let expected = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        (
            e.text_drag_preview_map(run.clone()),
            e.text_drag_preview_map(matters.clone()),
            e.text_drag_preview_map(split.clone()),
            e.text_drag_preview_map(edwards.clone()),
        )
    });
    let (inside, before, split_map, after) = expected;
    assert_eq!(split_map, None, "a mark the run splits is not painted");
    let inside = inside.expect("the run's own mark moves with the run");
    let before = before.expect("the slot word's mark keeps its word");
    let after = after.expect("text after the run keeps its mark");
    assert!(
        before.start >= matters.start + "Habits are".len(),
        "the slot word's mark sits after the inserted run: {before:?} vs {matters:?}"
    );
    // The reader re-syncs the margin while the selection moves, so the marks
    // go in for the one frame the probe reads.
    ws.update(cx, |w, cx| {
        let ed = w.editor.as_ref().expect("the note").clone();
        ed.update(cx, |e, cx| {
            e.margin.by_block.insert(
                block.0,
                vec![
                    Mark {
                        ann: "inside".into(),
                        range: run.clone(),
                        kind: Kind::Comment,
                        quote: text[run.clone()].to_string(),
                        at: 0,
                    },
                    Mark {
                        ann: "before".into(),
                        range: matters.clone(),
                        kind: Kind::Highlight,
                        quote: text[matters.clone()].to_string(),
                        at: 0,
                    },
                    Mark {
                        ann: "split".into(),
                        range: split.clone(),
                        kind: Kind::Comment,
                        quote: text[split.clone()].to_string(),
                        at: 0,
                    },
                ],
            );
            cx.notify();
        });
    });
    crate::editor::text::deco_probe::start();
    draw(cx, &ws, (1440., 900.));
    let deco = crate::editor::text::deco_probe::take();
    let marks: Vec<_> = deco
        .iter()
        .filter(|(id, kind, ..)| *id == block.0 && *kind == "mark")
        .collect();
    let got: Vec<_> = marks.iter().map(|(_, _, r, _, _)| r.clone()).collect();
    assert!(got.contains(&inside), "the moved mark is painted: {got:?}");
    assert!(
        got.contains(&before),
        "the slot word's mark is painted: {got:?}"
    );
    assert!(
        !got.contains(&split),
        "the split mark is not painted: {got:?}"
    );
    for (_, _, range, rect, _) in &marks {
        let p = ws
            .read_with(cx, |w, cx| {
                w.editor
                    .as_ref()
                    .expect("the note")
                    .read(cx)
                    .text_drag_preview_position(range.start)
            })
            .expect("the preview layout");
        assert!(
            (rect.left() - p.x).abs() <= px(0.5),
            "mark {range:?} paints at the preview's word edge: {rect:?} vs {p:?}"
        );
    }
    let finds: Vec<_> = deco
        .iter()
        .filter(|(id, kind, ..)| *id == block.0 && *kind == "find")
        .collect();
    let got: Vec<_> = finds.iter().map(|(_, _, r, _, _)| r.clone()).collect();
    assert!(
        got.contains(&inside),
        "the find hit in the run moves: {got:?}"
    );
    assert!(
        got.contains(&after),
        "the find hit after the run shifts: {got:?}"
    );
    cx.simulate_mouse_up(aim, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    motion::set_test_level(None);
}

const V4_P1: &str = "When an adult says \"I can't draw\", they are reporting a rumour they heard about themselves at the age of nine. Somebody in the class could do horses. Everybody else concluded that drawing was a thing you either had or did not have, and went off to be good at something else.";
const V4_P2: &str = "Nobody is born seeing better than anybody else. Seeing, in the sense that matters for drawing, is a set of habits: measuring one thing against another, looking at the gap instead of the object, believing your eye over your idea. Habits are learned. [[Edwards — Drawing on the Right Side of the Brain|Edwards]] built a whole course on this and the before-and-after portraits in her book are the best argument I know.";

/// The one acceptance that matters: hold a run in the Talent paragraph, aim
/// at a word edge of the paragraph WITHOUT the run, then require every painted
/// glyph of the held paragraph to equal the dropped one within 0.5 px, with
/// the carried range tinted and no overlaps while held.
fn v4_held_frame_is_the_dropped_paragraph(
    cx: &mut TestAppContext,
    level: crate::design::motion::Level,
    width: f32,
) {
    crate::design::motion::set_test_level(Some(level));
    let (ws, cx) = open_with_text(cx, &format!("# Talent is a rumour\n\n{V4_P1}\n\n{V4_P2}\n"));
    draw(cx, &ws, (width, 900.));
    let blocks = text_blocks(&ws, cx);
    let (p2, _) = blocks[1];
    let text = body_text(&ws, cx, p2);
    let run = text.find("Habits are").expect("the run");
    let matters = text.find("matters").expect("the slot");
    let press = caret_point(&ws, cx, p2, run + 2) + point(px(1.), px(6.));
    select_text(&ws, cx, p2, run, run + "Habits are".len());
    draw(cx, &ws, (width, 900.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        press + point(px(20.), px(0.)),
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (width, 900.));
    assert!(text_drag_active(&ws, cx), "the run is held");
    // Aim at "matters" in the WITHOUT-run layout: that is the slot rule.
    let (stable, _, _) = ws
        .read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_drag_preview_texts_debug()
        })
        .map(|(_, stable, text, carried)| (stable, text, carried))
        .expect("the same-block preview");
    let stable_matters = stable.text.find("matters").expect("the stable slot");
    let aim = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        let cache = e.cache.borrow();
        let l = cache.get(&p2).expect("the stable layout");
        l.position_for(stable_matters) + point(px(1.), px(6.))
    });
    cx.simulate_mouse_move(aim, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
    draw(cx, &ws, (width, 900.));
    let slot = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .text_drag_preview_debug()
    });
    let (_, slot, _) = slot.expect("the same-block preview");
    assert_eq!(slot, matters, "the slot is the without-run word edge");
    let (_, _, preview_text, carried) = ws
        .read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_drag_preview_texts_debug()
        })
        .expect("the same-block preview");
    let preview_plain = preview_text.plain_text();
    let _ = crate::editor::text::take_tint_probe();
    let held = painted_glyphs_at(&ws, cx, p2, (width, 900.));
    let tint = crate::editor::text::take_tint_probe();
    assert!(!held.is_empty(), "the held paragraph paints glyphs");
    assert_disjoint(
        &held.iter().map(|(_, b)| *b).collect::<Vec<_>>(),
        "held painted glyphs",
    );
    assert!(
        tint.iter().any(|(_, range, _)| *range == carried),
        "the carried range is tinted: {tint:?} vs {carried:?}"
    );
    for (index, glyph) in &held {
        // The glyph probe's origin is the glyph's baseline point, not its ink
        // box: a point just inside its top-left lands in the row's tint.
        let at = point(glyph.left() + px(0.5), glyph.top() + px(0.5));
        let is_space = preview_text
            .text
            .get(*index..)
            .and_then(|s| s.chars().next())
            .is_some_and(char::is_whitespace);
        let tinted = tint
            .iter()
            .any(|(_, range, b)| range.contains(index) && b.contains(&at));
        assert_eq!(
            tinted || is_space,
            carried.contains(index) || is_space,
            "glyph {index} tinted={tinted:?} carried={carried:?} glyph={glyph:?} tint={tint:?}"
        );
    }
    cx.simulate_mouse_up(aim, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (width, 900.));
    assert_eq!(
        body_text(&ws, cx, p2),
        preview_plain,
        "the dropped text is the held paragraph, byte for byte"
    );
    let dropped = painted_glyphs_at(&ws, cx, p2, (width, 900.));
    assert_eq!(held.len(), dropped.len(), "every held glyph is dropped");
    let by_index: std::collections::HashMap<usize, gpui::Bounds<gpui::Pixels>> =
        dropped.into_iter().collect();
    for (index, held) in &held {
        let after = by_index.get(index).expect("the glyph after the drop");
        assert!(
            (held.origin.x - after.origin.x).abs() <= px(0.5)
                && (held.origin.y - after.origin.y).abs() <= px(0.5),
            "glyph {index} moved: {held:?} -> {after:?}"
        );
    }
    crate::design::motion::set_test_level(None);
}

#[gpui::test]
fn text_drag_v4_held_is_dropped_1440_off(cx: &mut TestAppContext) {
    v4_held_frame_is_the_dropped_paragraph(cx, crate::design::motion::Level::Off, 1440.);
}
#[gpui::test]
fn text_drag_v4_held_is_dropped_1440_gentle(cx: &mut TestAppContext) {
    v4_held_frame_is_the_dropped_paragraph(cx, crate::design::motion::Level::Gentle, 1440.);
}
#[gpui::test]
fn text_drag_v4_held_is_dropped_1440_playful(cx: &mut TestAppContext) {
    v4_held_frame_is_the_dropped_paragraph(cx, crate::design::motion::Level::Playful, 1440.);
}
#[gpui::test]
fn text_drag_v4_held_is_dropped_1000_off(cx: &mut TestAppContext) {
    v4_held_frame_is_the_dropped_paragraph(cx, crate::design::motion::Level::Off, 1000.);
}
#[gpui::test]
fn text_drag_v4_held_is_dropped_1000_gentle(cx: &mut TestAppContext) {
    v4_held_frame_is_the_dropped_paragraph(cx, crate::design::motion::Level::Gentle, 1000.);
}
/// A slot change glides every word from where it was painted to its place in
/// the new preview: at half the Playful glide each glyph is between its start
/// and end places, and the landed frame is the drop.
#[gpui::test]
fn text_drag_v4_glide_words_travel_between_their_places(cx: &mut TestAppContext) {
    use crate::design::motion::{self, Level};
    use std::time::Duration;
    motion::set_test_level(Some(Level::Playful));
    let note = format!("# Talent is a rumour\n\n{V4_P1}\n\n{V4_P2}\n");
    let (run, slot) = ("Habits are", "matters");
    let (ws, cx) = open_files(cx, &[("glide".to_owned(), note)]);
    // Settle the opening's layout with the width re-wrap off, so the frozen
    // clock the glide is stepped on carries only the drag's motion.
    draw(cx, &ws, (1440., 900.));
    motion::set_reflow_for_test(true);
    motion::freeze(Some(Duration::ZERO));
    draw(cx, &ws, (1440., 900.));
    let block = block_with_text(&ws, cx, run);
    let text = body_text(&ws, cx, block);
    let at = text.find(run).expect("the run");
    select_text(&ws, cx, block, at, at + run.len());
    draw(cx, &ws, (1440., 900.));
    let press = caret_point(&ws, cx, block, at + 2) + point(px(1.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        press + point(px(24.), px(0.)),
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1440., 900.));
    assert!(text_drag_active(&ws, cx), "the run is held");
    let stable = ws
        .read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_drag_preview_texts_debug()
        })
        .map(|(_, stable, _, _)| stable)
        .expect("the same-block preview");
    let stable_at = stable.text.find(slot).expect("the aim word");
    let aim = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        let cache = e.cache.borrow();
        let l = cache.get(&block).expect("the stable layout");
        l.position_for(stable_at) + point(px(1.), px(6.))
    });
    cx.simulate_mouse_move(aim, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
    // The slot change registers the legs; at 0 the frame still paints the
    // places the words had before the change.
    std::thread::sleep(Duration::from_millis(3));
    draw(cx, &ws, (1440., 900.));
    let start = painted_glyphs_at(&ws, cx, block, (1440., 900.));
    // Half the Playful glide (160 ms).
    motion::freeze(Some(Duration::from_millis(80)));
    std::thread::sleep(Duration::from_millis(3));
    draw(cx, &ws, (1440., 900.));
    let mid = painted_glyphs_at(&ws, cx, block, (1440., 900.));
    // The landing: every leg past its end.
    motion::freeze(Some(Duration::from_millis(160)));
    std::thread::sleep(Duration::from_millis(3));
    draw(cx, &ws, (1440., 900.));
    let end = painted_glyphs_at(&ws, cx, block, (1440., 900.));
    let starts: std::collections::HashMap<usize, gpui::Bounds<gpui::Pixels>> =
        start.into_iter().collect();
    let mids: std::collections::HashMap<usize, gpui::Bounds<gpui::Pixels>> =
        mid.into_iter().collect();
    let ends: std::collections::HashMap<usize, gpui::Bounds<gpui::Pixels>> =
        end.into_iter().collect();
    assert!(starts.len() > 10, "the paragraph paints its glyphs");
    let mut moved = 0;
    for (index, a) in &starts {
        let Some(b) = ends.get(index) else {
            continue;
        };
        let m = mids.get(index).expect("the mid frame paints the glyph");
        assert!(
            m.origin.x >= a.origin.x.min(b.origin.x) - px(0.5)
                && m.origin.x <= a.origin.x.max(b.origin.x) + px(0.5)
                && m.origin.y >= a.origin.y.min(b.origin.y) - px(0.5)
                && m.origin.y <= a.origin.y.max(b.origin.y) + px(0.5),
            "glyph {index} is not between its start and end: {a:?} -> {m:?} -> {b:?}"
        );
        if (a.origin.x - b.origin.x).abs() > px(1.) || (a.origin.y - b.origin.y).abs() > px(1.) {
            moved += 1;
        }
    }
    assert!(moved > 0, "the slot change moved some words");
    // The landed frame is the drop, by glyph.
    cx.simulate_mouse_up(aim, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    let dropped = painted_glyphs_at(&ws, cx, block, (1440., 900.));
    let dropped: std::collections::HashMap<usize, gpui::Bounds<gpui::Pixels>> =
        dropped.into_iter().collect();
    assert_eq!(ends.len(), dropped.len(), "every held glyph is dropped");
    for (index, b) in &ends {
        let d = dropped.get(index).expect("the glyph after the drop");
        assert!(
            (b.origin.x - d.origin.x).abs() <= px(0.5)
                && (b.origin.y - d.origin.y).abs() <= px(0.5),
            "glyph {index} jumped at the drop: {b:?} -> {d:?}"
        );
    }
    motion::freeze(None);
    motion::set_reflow_for_test(false);
    motion::set_test_level(None);
}

/// The glyphs of one drawn frame (no extra frames): for a first frame after an
/// event, where `painted_glyphs_at`'s draw loop would already run the glide on.
fn v4_glyphs_frame(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    block: delu_doc::model::BlockId,
) -> Vec<(usize, gpui::Bounds<gpui::Pixels>)> {
    gpui::start_glyph_probe();
    frame(ws, cx);
    let mut last: std::collections::HashMap<usize, (usize, gpui::Bounds<gpui::Pixels>)> =
        std::collections::HashMap::new();
    for (tag, index, origin, size) in gpui::take_glyph_probe() {
        if tag != block.0 || index == usize::MAX {
            continue;
        }
        last.insert(index, (index, gpui::Bounds::new(origin, size)));
    }
    last.into_values().collect()
}

fn v4_sorted_positions(glyphs: &[(usize, gpui::Bounds<gpui::Pixels>)]) -> Vec<(f32, f32)> {
    let mut out: Vec<(f32, f32)> = glyphs
        .iter()
        .map(|(_, b)| (f32::from(b.origin.x), f32::from(b.origin.y)))
        .collect();
    out.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    out
}

fn v4_glide_common_start<'a>(
    cx: &'a mut TestAppContext,
    note: &str,
    run: &str,
) -> (
    Entity<Workspace>,
    &'a mut VisualTestContext,
    delu_doc::model::BlockId,
    gpui::Point<gpui::Pixels>,
    Vec<(usize, gpui::Bounds<gpui::Pixels>)>,
) {
    use crate::design::motion::{self, Level};
    use std::time::Duration;
    motion::set_test_level(Some(Level::Playful));
    let (ws, cx) = open_files(cx, &[("glide-common".to_owned(), note.to_owned())]);
    draw(cx, &ws, (1440., 900.));
    motion::set_reflow_for_test(true);
    motion::freeze(Some(Duration::ZERO));
    draw(cx, &ws, (1440., 900.));
    let block = block_with_text(&ws, cx, run);
    let text = body_text(&ws, cx, block);
    let at = text.find(run).expect("the run");
    let source_glyphs = painted_glyphs_at(&ws, cx, block, (1440., 900.));
    select_text(&ws, cx, block, at, at + run.len());
    draw(cx, &ws, (1440., 900.));
    let press = caret_point(&ws, cx, block, at + 2) + point(px(1.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        press + point(px(24.), px(0.)),
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1440., 900.));
    assert!(text_drag_active(&ws, cx), "the run is held");
    (ws, cx, block, press, source_glyphs)
}

fn v4_glide_aim(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    block: delu_doc::model::BlockId,
    slot: &str,
) -> gpui::Point<gpui::Pixels> {
    let stable_at = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        let stable = e
            .text_drag_preview_texts_debug()
            .map(|(_, stable, _, _)| stable)
            .expect("the preview");
        stable.text.find(slot).expect("the aim word")
    });
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        let cache = e.cache.borrow();
        let l = cache.get(&block).expect("the stable layout");
        l.position_for(stable_at) + point(px(1.), px(6.))
    })
}

/// Hold `run` at `width` and `level`: open, settle the look, select, press
/// inside and lift. Shared by the ink and scroll tests.
fn v4_hold_run_at_named<'a>(
    cx: &'a mut TestAppContext,
    note: &str,
    name: &str,
    run: &str,
    width: f32,
    level: crate::design::motion::Level,
) -> (
    Entity<Workspace>,
    &'a mut VisualTestContext,
    delu_doc::model::BlockId,
) {
    use crate::design::motion;
    use std::time::Duration;
    motion::set_test_level(Some(level));
    let (ws, cx) = open_files(cx, &[(name.to_owned(), note.to_owned())]);
    draw(cx, &ws, (width, 900.));
    motion::set_reflow_for_test(true);
    motion::freeze(Some(Duration::ZERO));
    draw(cx, &ws, (width, 900.));
    let block = block_with_text(&ws, cx, run);
    let text = body_text(&ws, cx, block);
    let at = text.find(run).expect("the run");
    select_text(&ws, cx, block, at, at + run.len());
    draw(cx, &ws, (width, 900.));
    let press = caret_point(&ws, cx, block, at + 2) + point(px(1.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        press + point(px(24.), px(0.)),
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (width, 900.));
    assert!(text_drag_active(&ws, cx), "the run is held");
    (ws, cx, block)
}

fn v4_hold_run_at<'a>(
    cx: &'a mut TestAppContext,
    note: &str,
    run: &str,
    width: f32,
    level: crate::design::motion::Level,
) -> (
    Entity<Workspace>,
    &'a mut VisualTestContext,
    delu_doc::model::BlockId,
) {
    v4_hold_run_at_named(cx, note, &format!("hold-{width}"), run, width, level)
}

/// The first word edge on each of `rows` of the stable paragraph, as aims.
fn v4_row_aims(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    block: delu_doc::model::BlockId,
    rows: &[usize],
) -> Vec<gpui::Point<gpui::Pixels>> {
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        let stable = e
            .text_drag_preview_texts_debug()
            .map(|(_, stable, _, _)| stable)
            .expect("the preview");
        let cache = e.cache.borrow();
        let l = cache.get(&block).expect("the stable layout");
        rows.iter()
            .filter_map(|row| {
                let range = l.row_range(*row)?;
                let text = stable.text.as_str();
                let mut edges = vec![range.start, range.end];
                for (i, c) in text.get(range.clone())?.char_indices() {
                    if c.is_whitespace() {
                        edges.push(range.start + i);
                        edges.push(range.start + i + c.len_utf8());
                    }
                }
                edges.sort_unstable();
                edges.dedup();
                edges.retain(|o| v4_word_edge(text, *o));
                let edge = edges.into_iter().find(|o| {
                    text.get(*o..)
                        .and_then(|s| s.chars().next())
                        .is_some_and(|c| !c.is_whitespace())
                })?;
                Some(l.position_for(edge) + point(px(1.), px(6.)))
            })
            .collect()
    })
}

/// The ink the carried run's first word is painted with this frame.
fn v4_carried_ink(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> Option<f32> {
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        let carried = e
            .text_drag_preview_texts_debug()
            .map(|(_, _, _, carried)| carried)?;
        let units = e.text_drag_preview_ink_debug()?;
        units
            .iter()
            .find(|(range, _)| range.start <= carried.start && carried.start < range.end)
            .map(|(_, opacity)| *opacity)
    })
}

/// Row 1 to row 2 to row 3 and back, at Gentle and Playful: every step lands
/// at full ink, and a step made mid-glide continues the ink it was painted
/// with instead of flashing to full.
#[gpui::test]
fn text_drag_v4_ink_chain_rows_forward_and_back(cx: &mut TestAppContext) {
    use crate::design::motion::{self, Level};
    use std::time::Duration;
    let note = format!("# Talent is a rumour\n\n{V4_P1}\n\n{V4_P2}\n");
    motion::hold_frame_clock();
    for level in [Level::Off, Level::Gentle, Level::Playful] {
        for mid in [false, true] {
            for back in [false, true] {
                let (ws, cx, block) = v4_hold_run_at(cx, &note, "Habits are", 700., level);
                let aims = v4_row_aims(&ws, cx, block, &[1, 2, 3]);
                assert_eq!(aims.len(), 3, "{level:?} mid {mid} back {back}: three rows");
                let mut seq = aims;
                if back {
                    seq.reverse();
                }
                // A leg's first paint ignores the frozen clock for 2 ms of
                // wall time. Hold that guard's clock here and step it by hand:
                // one draw registers the new legs at the held time, the next
                // draw reads the frozen age. A real sleep would make the
                // result depend on how fast the build queue drew the frame.
                let mut prev_ink: Option<f32> = None;
                for (i, aim) in seq.iter().enumerate() {
                    cx.simulate_mouse_move(
                        *aim,
                        Some(gpui::MouseButton::Left),
                        gpui::Modifiers::none(),
                    );
                    // The registering frame: its ink must be the ink painted
                    // before the move, not the fade's floor.
                    draw(cx, &ws, (700., 900.));
                    let registered = v4_carried_ink(&ws, cx);
                    if mid
                        && i > 0
                        && let (Some(before), Some(now)) = (prev_ink, registered)
                    {
                        assert!(
                            (now - before).abs() <= 0.2,
                            "{level:?} back {back} step {i}: the retarget flashed ink {before:.3} -> {now:.3}"
                        );
                    }
                    let last = i + 1 == seq.len();
                    let age = if last { 160 } else { 80 };
                    motion::freeze(Some(Duration::from_millis(age)));
                    motion::advance_frame_clock(Duration::from_millis(3));
                    draw(cx, &ws, (700., 900.));
                    if last {
                        v4_assert_rest_ink(&ws, cx, &format!("{level:?} back {back} step {i}"));
                        let rest = v4_carried_ink(&ws, cx);
                        if let Some(rest) = rest {
                            assert!(
                                (rest - 1.).abs() < 1e-3,
                                "{level:?} back {back} step {i}: the landed word rests at ink {rest}"
                            );
                        }
                    }
                    prev_ink = v4_carried_ink(&ws, cx);
                }
            }
        }
    }
    motion::release_frame_clock();
    motion::set_reflow_for_test(false);
    motion::set_test_level(None);
}

/// Home is a slot like any other: out to a word, back to the run's own
/// seam, release mid-glide home. The preview is the source text, the drop
/// edits nothing, undo has no step, and the words paint at their own places.
#[gpui::test]
fn text_drag_v4_home_is_a_slot_like_any_other(cx: &mut TestAppContext) {
    use crate::design::motion;
    use std::time::Duration;
    let note = format!("# Talent is a rumour\n\n{V4_P1}\n\n{V4_P2}\n");
    let (ws, cx, block, press, source) = v4_glide_common_start(cx, &note, "Habits are");
    let source_text = body_text(&ws, cx, block);
    // Out to a slot: the held preview is an edit.
    let aim = v4_glide_aim(&ws, cx, block, "matters");
    cx.simulate_mouse_move(aim, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
    motion::freeze(Some(Duration::from_millis(160)));
    std::thread::sleep(Duration::from_millis(3));
    draw(cx, &ws, (1440., 900.));
    let away = ws
        .read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_drag_preview_texts_debug()
        })
        .map(|(_, _, text, _)| text.plain_text())
        .expect("the away preview");
    assert_ne!(
        away.trim(),
        source_text.trim(),
        "out to a slot is a preview edit"
    );
    // Back home: the pointer is on the run's own seam, so the preview is the source.
    cx.simulate_mouse_move(
        press,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    motion::freeze(Some(Duration::from_millis(80)));
    std::thread::sleep(Duration::from_millis(3));
    draw(cx, &ws, (1440., 900.));
    let home = ws
        .read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_drag_preview_texts_debug()
        })
        .map(|(_, _, text, _)| text.plain_text())
        .expect("the home preview");
    assert_eq!(
        home.trim(),
        source_text.trim(),
        "home holds the source text"
    );
    // Mid-glide home: the words are still between the away place and their own.
    let mid = painted_glyphs_at(&ws, cx, block, (1440., 900.));
    let moving = mid.iter().any(|(index, b)| {
        source.iter().any(|(j, s)| {
            *index == *j
                && ((s.origin.x - b.origin.x).abs() > px(0.5)
                    || (s.origin.y - b.origin.y).abs() > px(0.5))
        })
    });
    assert!(moving, "the words are still gliding home");
    cx.simulate_mouse_up(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    assert!(!text_drag_active(&ws, cx), "the release ends the drag");
    // The landing is its own 160 ms glide; the settled frame is what must
    // paint every word at its own place.
    motion::freeze(Some(Duration::from_millis(160)));
    std::thread::sleep(Duration::from_millis(3));
    draw(cx, &ws, (1440., 900.));
    assert_eq!(body_text(&ws, cx, block), source_text, "home drops no edit");
    let undo = ws.update(cx, |w, cx| {
        let editor = w.editor.clone().expect("the note");
        editor.update(cx, |e, _| e.core.undo())
    });
    assert!(!undo, "home leaves no undo step");
    let landed = painted_glyphs_at(&ws, cx, block, (1440., 900.));
    let landed: std::collections::HashMap<usize, gpui::Bounds<gpui::Pixels>> =
        landed.into_iter().collect();
    for (index, s) in &source {
        if let Some(l) = landed.get(index) {
            assert!(
                (s.origin.x - l.origin.x).abs() <= px(0.5)
                    && (s.origin.y - l.origin.y).abs() <= px(0.5),
                "glyph {index} paints at its own place after home"
            );
        }
    }
    v4_assert_rest_ink(&ws, cx, "home rest");
}

/// At -> Home -> At, with the first glide landed before the return: each
/// retarget pairs from the painted places, Home holds the source text, and
/// the final drop is one edit. Off has no glide but must still land on the
/// same slot.
#[gpui::test]
fn text_drag_v4_at_home_at_chain(cx: &mut TestAppContext) {
    use crate::design::motion::{self, Level};
    use std::time::Duration;
    let note = format!("# Talent is a rumour\n\n{V4_P1}\n\n{V4_P2}\n");
    motion::hold_frame_clock();
    for level in [Level::Off, Level::Gentle, Level::Playful] {
        let (ws, cx, block) = v4_hold_run_at_named(
            cx,
            &note,
            &format!("chain-{level:?}"),
            "Habits are",
            1440.,
            level,
        );
        let source = body_text(&ws, cx, block);
        let at = source.find("Habits are").expect("the run");
        let press = caret_point(&ws, cx, block, at + 2) + point(px(1.), px(6.));
        // At: the preview is the moved paragraph.
        let away = v4_glide_aim(&ws, cx, block, "matters");
        cx.simulate_mouse_move(away, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
        draw(cx, &ws, (1440., 900.));
        motion::freeze(Some(Duration::from_millis(80)));
        motion::advance_frame_clock(Duration::from_millis(3));
        draw(cx, &ws, (1440., 900.));
        let away_text = ws
            .read_with(cx, |w, cx| {
                w.editor
                    .as_ref()
                    .expect("the note")
                    .read(cx)
                    .text_drag_preview_texts_debug()
                    .map(|(_, _, text, _)| text.plain_text())
            })
            .expect("the away preview");
        assert_ne!(
            away_text.trim(),
            source.trim(),
            "{level:?}: the first At slot changes the preview text"
        );

        // Home: the run is back at its own seam and the first glide has
        // landed, so this is the retarget after a landing.
        cx.simulate_mouse_move(
            press,
            Some(gpui::MouseButton::Left),
            gpui::Modifiers::none(),
        );
        draw(cx, &ws, (1440., 900.));
        motion::freeze(Some(Duration::from_millis(300)));
        motion::advance_frame_clock(Duration::from_millis(3));
        draw(cx, &ws, (1440., 900.));
        let home_text = ws
            .read_with(cx, |w, cx| {
                w.editor
                    .as_ref()
                    .expect("the note")
                    .read(cx)
                    .text_drag_preview_texts_debug()
                    .map(|(_, _, text, _)| text.plain_text())
            })
            .expect("the home preview");
        assert_eq!(
            home_text.trim(),
            source.trim(),
            "{level:?}: Home holds the source text"
        );
        v4_assert_rest_ink(&ws, cx, &format!("{level:?} home rest"));

        // At again: a second slot after the Home landing.
        let back = v4_glide_aim(&ws, cx, block, "matters");
        cx.simulate_mouse_move(back, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
        draw(cx, &ws, (1440., 900.));
        motion::freeze(Some(Duration::from_millis(80)));
        motion::advance_frame_clock(Duration::from_millis(3));
        draw(cx, &ws, (1440., 900.));
        let second = ws
            .read_with(cx, |w, cx| {
                w.editor
                    .as_ref()
                    .expect("the note")
                    .read(cx)
                    .text_drag_preview_texts_debug()
                    .map(|(_, _, text, _)| text.plain_text())
            })
            .expect("the second At preview");
        assert_ne!(
            second.trim(),
            source.trim(),
            "{level:?}: the second At slot changes the preview text"
        );
        cx.simulate_mouse_up(back, gpui::MouseButton::Left, gpui::Modifiers::none());
        draw(cx, &ws, (1440., 900.));
        motion::freeze(Some(Duration::from_millis(300)));
        motion::advance_frame_clock(Duration::from_millis(3));
        draw(cx, &ws, (1440., 900.));
        assert_eq!(
            body_text(&ws, cx, block).trim(),
            second.trim(),
            "{level:?}: the drop writes only the shown preview"
        );
        let undo = ws.update(cx, |w, cx| {
            w.editor
                .clone()
                .expect("the note")
                .update(cx, |e, _| e.core.undo())
        });
        assert!(undo, "{level:?}: the At drop is one undoable edit");
        v4_assert_rest_ink(&ws, cx, &format!("{level:?} final rest"));
    }
    motion::release_frame_clock();
    motion::freeze(None);
    motion::set_reflow_for_test(false);
    motion::set_test_level(None);
}

/// A scroll and a taller block above move the held words with the page in the
/// same frame: the words keep their place in the paragraph, never glide back
/// to an old screen place, and an unchanged slot starts no legs at all.
#[gpui::test]
fn text_drag_v4_scroll_and_above_height_do_not_start_a_glide(cx: &mut TestAppContext) {
    use crate::design::motion;
    use std::time::Duration;
    let note = format!("# Talent is a rumour\n\n{V4_P1}\n\n{V4_P2}\n");
    let (ws, cx, block) = v4_hold_run_at(cx, &note, "Habits are", 1440., motion::Level::Playful);
    let aim = v4_glide_aim(&ws, cx, block, "matters");
    cx.simulate_mouse_move(aim, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
    std::thread::sleep(Duration::from_millis(3));
    draw(cx, &ws, (1440., 900.));
    motion::freeze(Some(Duration::from_millis(160)));
    std::thread::sleep(Duration::from_millis(3));
    draw(cx, &ws, (1440., 900.));
    v4_assert_rest_ink(&ws, cx, "before the scroll");
    let carried_at = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| {
        ws.read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_drag_preview_texts_debug()
                .map(|(_, _, _, carried)| carried.start)
        })
    };
    let carried_y = |ws: &Entity<Workspace>, cx: &mut VisualTestContext, at: Option<usize>| {
        let at = at?;
        painted_glyphs_at(ws, cx, block, (1440., 900.))
            .into_iter()
            .find(|(i, _)| *i == at)
            .map(|(_, b)| f32::from(b.origin.y))
    };
    let origin_top = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| {
        ws.read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .cache
                .borrow()
                .get(&block)
                .map(|l| f32::from(l.bounds.top()))
        })
    };
    let requests = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| {
        ws.read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_drag_glide_requests()
        })
    };
    // A 2 px scroll keeps the pointer's slot; only the page origin moves.
    motion::freeze(Some(Duration::ZERO));
    let before_at = carried_at(&ws, cx);
    let before_y = carried_y(&ws, cx, before_at);
    let before_top = origin_top(&ws, cx);
    let req = requests(&ws, cx);
    ws.update(cx, |w, cx| {
        if let Some(ed) = w.editor.clone() {
            ed.update(cx, |e, _| e.page.scroll_by(px(2.)));
        }
    });
    std::thread::sleep(Duration::from_millis(3));
    draw(cx, &ws, (1440., 900.));
    let after_at = carried_at(&ws, cx);
    let after_y = carried_y(&ws, cx, after_at);
    let after_top = origin_top(&ws, cx);
    assert_eq!(
        requests(&ws, cx),
        req,
        "a scroll with the same slot starts no glide of the held paragraph"
    );
    assert_eq!(
        before_y.zip(after_y).map(|(a, b)| b - a),
        before_top.zip(after_top).map(|(a, b)| b - a),
        "the held words move with the page in the same frame"
    );
    // A block above changes height by two lines; any slot re-read must still
    // carry the old paragraph place, not the old screen place.
    motion::freeze(Some(Duration::from_millis(160)));
    std::thread::sleep(Duration::from_millis(3));
    draw(cx, &ws, (1440., 900.));
    let above = block_with_text(&ws, cx, "When an adult says");
    motion::freeze(Some(Duration::ZERO));
    let before_at = carried_at(&ws, cx);
    let before_y = carried_y(&ws, cx, before_at);
    let before_top = origin_top(&ws, cx);
    ws.update(cx, |w, cx| {
        if let Some(ed) = w.editor.clone() {
            ed.update(cx, |e, cx| {
                e.core.sel = delu_doc::editor::core::Selection::caret(
                    delu_doc::editor::core::Pos::new(above, 0),
                );
                e.core.insert_text("\n\n");
                cx.notify();
            });
        }
    });
    std::thread::sleep(Duration::from_millis(3));
    draw(cx, &ws, (1440., 900.));
    let after_at = carried_at(&ws, cx);
    let after_y = carried_y(&ws, cx, after_at);
    let after_top = origin_top(&ws, cx);
    assert_eq!(
        before_y.zip(after_y).map(|(a, b)| b - a),
        before_top.zip(after_top).map(|(a, b)| b - a),
        "a taller block above moves the held words with their paragraph, not the old screen"
    );
    cx.simulate_keystrokes("escape");
    draw(cx, &ws, (1440., 900.));
    motion::freeze(None);
    motion::set_reflow_for_test(false);
    motion::set_test_level(None);
}

/// A landing whose block is not painted (scrolled out) ends on the motion
/// clock instead of asking for frames forever.
#[gpui::test]
fn text_drag_v4_landing_ends_when_not_painted(cx: &mut TestAppContext) {
    use crate::design::motion;
    use std::time::Duration;
    let note = format!("# Talent is a rumour\n\n{V4_P1}\n\n{V4_P2}\n");
    for level in [
        motion::Level::Off,
        motion::Level::Gentle,
        motion::Level::Playful,
    ] {
        let (ws, cx, block) = v4_hold_run_at_named(
            cx,
            &note,
            &format!("gone-{level:?}"),
            "Habits are",
            1440.,
            level,
        );
        let _ = block;
        let aim = v4_glide_aim(&ws, cx, block, "matters");
        cx.simulate_mouse_move(aim, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
        std::thread::sleep(Duration::from_millis(3));
        draw(cx, &ws, (1440., 900.));
        motion::freeze(Some(Duration::from_millis(80)));
        std::thread::sleep(Duration::from_millis(3));
        draw(cx, &ws, (1440., 900.));
        cx.simulate_mouse_up(aim, gpui::MouseButton::Left, gpui::Modifiers::none());
        // The paragraph leaves the painted window before the landing's first
        // prepared frame.
        ws.update(cx, |w, cx| {
            if let Some(ed) = w.editor.clone() {
                ed.update(cx, |e, _| e.page.scroll_by(px(4000.)));
            }
        });
        motion::freeze(Some(Duration::from_millis(300)));
        std::thread::sleep(Duration::from_millis(3));
        draw(cx, &ws, (1440., 900.));
        for _ in 0..3 {
            frame(&ws, cx);
        }
        assert!(
            !ws.read_with(cx, |w, cx| {
                w.editor
                    .as_ref()
                    .expect("the note")
                    .read(cx)
                    .text_landing_present()
            }),
            "a landing whose block is not painted ends by its deadline ({level:?})"
        );
    }
    motion::freeze(None);
    motion::set_reflow_for_test(false);
    motion::set_test_level(None);
}

/// An outside edit under a landing must not paint the old byte ranges over the
/// new text: the table is dropped and the text paints plainly.
#[gpui::test]
fn text_drag_v4_landing_drops_stale_ranges_after_an_edit(cx: &mut TestAppContext) {
    use crate::design::motion;
    use std::time::Duration;
    let note = format!("# Talent is a rumour\n\n{V4_P1}\n\n{V4_P2}\n");
    for level in [
        motion::Level::Off,
        motion::Level::Gentle,
        motion::Level::Playful,
    ] {
        let (ws, cx, block) = v4_hold_run_at_named(
            cx,
            &note,
            &format!("typing-{level:?}"),
            "Habits are",
            1440.,
            level,
        );
        let aim = v4_glide_aim(&ws, cx, block, "matters");
        cx.simulate_mouse_move(aim, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
        std::thread::sleep(Duration::from_millis(3));
        draw(cx, &ws, (1440., 900.));
        motion::freeze(Some(Duration::from_millis(80)));
        std::thread::sleep(Duration::from_millis(3));
        draw(cx, &ws, (1440., 900.));
        cx.simulate_mouse_up(aim, gpui::MouseButton::Left, gpui::Modifiers::none());
        // Type at the paragraph before the landing's first prepared frame.
        ws.update(cx, |w, cx| {
            if let Some(ed) = w.editor.clone() {
                ed.update(cx, |e, cx| {
                    e.core.sel = delu_doc::editor::core::Selection::caret(
                        delu_doc::editor::core::Pos::new(block, 0),
                    );
                    e.core.insert_text("X");
                    cx.notify();
                });
            }
        });
        motion::freeze(Some(Duration::from_millis(50)));
        std::thread::sleep(Duration::from_millis(3));
        draw(cx, &ws, (1440., 900.));
        assert!(
            !ws.read_with(cx, |w, cx| {
                w.editor
                    .as_ref()
                    .expect("the note")
                    .read(cx)
                    .text_landing_present()
            }),
            "an edit under the landing ends it at once ({level:?})"
        );
        let ink = ws.read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_landing_ink_debug()
        });
        assert!(
            ink.as_ref().is_none_or(|units| units.is_empty()),
            "the stale ranges are dropped, not painted over the new text: {ink:?}"
        );
        // The first glyph paints at the new layout's place, not a stale offset.
        let glyphs = painted_glyphs_at(&ws, cx, block, (1440., 900.));
        let first = glyphs.iter().find(|(i, _)| *i == 0).map(|(_, b)| *b);
        let place = ws.read_with(cx, |w, cx| {
            let e = w.editor.as_ref().expect("the note").read(cx);
            let cache = e.cache.borrow();
            cache
                .get(&block)
                .and_then(|l| l.rects_for(0..1).first().copied())
        });
        if let (Some(first), Some(place)) = (first, place) {
            assert!(
                (first.origin.x - place.origin.x).abs() <= px(0.5),
                "the new text paints where it is laid out: {first:?} vs {place:?}"
            );
        }
    }
    motion::freeze(None);
    motion::set_reflow_for_test(false);
    motion::set_test_level(None);
}

/// A new drag started 50 ms after a drop ends the landing, on the dropped
/// paragraph and on another one.
#[gpui::test]
fn text_drag_v4_new_drag_after_a_drop_ends_the_landing(cx: &mut TestAppContext) {
    use crate::design::motion;
    use std::time::Duration;
    let note = format!(
        "# Talent is a rumour\n\n{V4_P1}\n\n{V4_P2}\n\nA short last paragraph below the moved one.\n"
    );
    for level in [
        motion::Level::Off,
        motion::Level::Gentle,
        motion::Level::Playful,
    ] {
        for same in [true, false] {
            let (ws, cx, block) = v4_hold_run_at_named(
                cx,
                &note,
                &format!("newdrag-{same}-{level:?}"),
                "Habits are",
                1440.,
                level,
            );
            let aim = v4_glide_aim(&ws, cx, block, "matters");
            cx.simulate_mouse_move(aim, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
            std::thread::sleep(Duration::from_millis(3));
            draw(cx, &ws, (1440., 900.));
            motion::freeze(Some(Duration::from_millis(80)));
            std::thread::sleep(Duration::from_millis(3));
            draw(cx, &ws, (1440., 900.));
            cx.simulate_mouse_up(aim, gpui::MouseButton::Left, gpui::Modifiers::none());
            motion::freeze(Some(Duration::from_millis(50)));
            std::thread::sleep(Duration::from_millis(3));
            draw(cx, &ws, (1440., 900.));
            let target = if same {
                block
            } else {
                block_with_text(&ws, cx, "A short last paragraph")
            };
            let text = body_text(&ws, cx, target);
            let needle = if same { "Nobody" } else { "short" };
            let at = text.find(needle).expect("the new run");
            select_text(&ws, cx, target, at, at + needle.len());
            draw(cx, &ws, (1440., 900.));
            let press = caret_point(&ws, cx, target, at + 2) + point(px(1.), px(6.));
            cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
            assert!(
                !ws.read_with(cx, |w, cx| {
                    w.editor
                        .as_ref()
                        .expect("the note")
                        .read(cx)
                        .text_landing_present()
                }),
                "the press ends the previous landing (same {same}, {level:?})"
            );
            cx.simulate_mouse_move(
                press + point(px(24.), px(0.)),
                Some(gpui::MouseButton::Left),
                gpui::Modifiers::none(),
            );
            draw(cx, &ws, (1440., 900.));
            assert!(
                text_drag_active(&ws, cx),
                "a new drag starts during the landing (same {same}, {level:?})"
            );
            cx.simulate_keystrokes("escape");
            draw(cx, &ws, (1440., 900.));
        }
    }
    motion::freeze(None);
    motion::set_reflow_for_test(false);
    motion::set_test_level(None);
}

/// Releasing mid-glide drops at the shown slot and lands on the shown places:
/// the first frame after the release is the held frame, and the landing ends
/// on the drop.
#[gpui::test]
fn text_drag_v4_release_mid_glide_lands_on_the_shown_slot(cx: &mut TestAppContext) {
    use crate::design::motion;
    use std::time::Duration;
    let note = format!("# Talent is a rumour\n\n{V4_P1}\n\n{V4_P2}\n");
    let (ws, cx, block, _press, source_glyphs) = v4_glide_common_start(cx, &note, "Habits are");
    let aim = v4_glide_aim(&ws, cx, block, "matters");
    cx.simulate_mouse_move(aim, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
    std::thread::sleep(Duration::from_millis(3));
    draw(cx, &ws, (1440., 900.));
    motion::freeze(Some(Duration::from_millis(80)));
    std::thread::sleep(Duration::from_millis(3));
    draw(cx, &ws, (1440., 900.));
    let held = painted_glyphs_at(&ws, cx, block, (1440., 900.));
    let preview_text = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .text_drag_preview_texts_debug()
            .map(|(_, _, text, _)| text.plain_text())
            .expect("the preview")
    });
    // The shown slot moved the words away from their source places.
    let a = v4_sorted_positions(&source_glyphs);
    let b = v4_sorted_positions(&held);
    let away = a
        .iter()
        .zip(&b)
        .filter(|(s, h)| (s.0 - h.0).abs() > 1. || (s.1 - h.1).abs() > 1.)
        .count();
    assert!(
        away > 0,
        "the slot change moved the words before the release"
    );
    cx.simulate_mouse_up(aim, gpui::MouseButton::Left, gpui::Modifiers::none());
    let first = v4_glyphs_frame(&ws, cx, block);
    // No jump at the release: the first normal frame paints the held places.
    let held: std::collections::HashMap<usize, gpui::Bounds<gpui::Pixels>> =
        held.into_iter().collect();
    assert_eq!(
        first.len(),
        held.len(),
        "the first frame paints the same glyphs"
    );
    for (index, b) in &first {
        let h = held.get(index).expect("the held glyph");
        assert!(
            (b.origin.x - h.origin.x).abs() <= px(0.5)
                && (b.origin.y - h.origin.y).abs() <= px(0.5),
            "glyph {index} jumped at the release: {h:?} -> {b:?}"
        );
    }
    motion::freeze(Some(Duration::from_millis(160)));
    std::thread::sleep(Duration::from_millis(3));
    draw(cx, &ws, (1440., 900.));
    let settled = painted_glyphs_at(&ws, cx, block, (1440., 900.));
    let settled: std::collections::HashMap<usize, gpui::Bounds<gpui::Pixels>> =
        settled.into_iter().collect();
    let mut moved = 0;
    for (index, b) in &first {
        let s = settled.get(index).expect("the landed glyph");
        if (b.origin.x - s.origin.x).abs() > px(0.5) || (b.origin.y - s.origin.y).abs() > px(0.5) {
            moved += 1;
        }
    }
    assert!(
        moved > 0,
        "the release interrupted a moving glide: the landing finished it"
    );
    assert_eq!(
        body_text(&ws, cx, block),
        preview_text,
        "the drop is the shown slot's text"
    );
    assert!(!text_drag_active(&ws, cx), "the release ends the drag");
    motion::freeze(None);
    motion::set_reflow_for_test(false);
    motion::set_test_level(None);
}

/// Back (Esc) mid-glide returns the words to the source places, starting from
/// the held places: no jump, and the run is at its source again.
#[gpui::test]
fn text_drag_v4_back_mid_glide_returns_home(cx: &mut TestAppContext) {
    use crate::design::motion;
    use std::time::Duration;
    let note = format!("# Talent is a rumour\n\n{V4_P1}\n\n{V4_P2}\n");
    let (ws, cx, block, _press, source_glyphs) = v4_glide_common_start(cx, &note, "Habits are");
    let original = body_text(&ws, cx, block);
    let aim = v4_glide_aim(&ws, cx, block, "matters");
    cx.simulate_mouse_move(aim, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
    std::thread::sleep(Duration::from_millis(3));
    draw(cx, &ws, (1440., 900.));
    motion::freeze(Some(Duration::from_millis(80)));
    std::thread::sleep(Duration::from_millis(3));
    draw(cx, &ws, (1440., 900.));
    let held = painted_glyphs_at(&ws, cx, block, (1440., 900.));
    cx.simulate_keystrokes("escape");
    let first = v4_glyphs_frame(&ws, cx, block);
    // The cancel restores the source text, whose byte indexes differ from the
    // preview's; the words' painted places are what must not jump.
    let a = v4_sorted_positions(&held);
    let b = v4_sorted_positions(&first);
    assert_eq!(a.len(), b.len(), "the glide home paints the same glyphs");
    for (i, (h, f)) in a.iter().zip(&b).enumerate() {
        assert!(
            (h.0 - f.0).abs() <= 0.5 && (h.1 - f.1).abs() <= 0.5,
            "glyph {i} jumped when the drag cleared: {h:?} -> {f:?}"
        );
    }
    motion::freeze(Some(Duration::from_millis(240)));
    std::thread::sleep(Duration::from_millis(3));
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        body_text(&ws, cx, block),
        original,
        "the source text is back"
    );
    let home = painted_glyphs_at(&ws, cx, block, (1440., 900.));
    let home: std::collections::HashMap<usize, gpui::Bounds<gpui::Pixels>> =
        home.into_iter().collect();
    let source: std::collections::HashMap<usize, gpui::Bounds<gpui::Pixels>> =
        source_glyphs.into_iter().collect();
    for (index, b) in &source {
        let h = home.get(index).expect("the source glyph");
        assert!(
            (b.origin.x - h.origin.x).abs() <= px(0.5)
                && (b.origin.y - h.origin.y).abs() <= px(0.5),
            "glyph {index} did not come home: {b:?} -> {h:?}"
        );
    }
    assert!(!text_drag_active(&ws, cx), "Esc clears the drag");
    motion::freeze(None);
    motion::set_reflow_for_test(false);
    motion::set_test_level(None);
}

/// A second slot mid-glide starts from the painted places: the first frame
/// after the retarget is the frame before it, and the new place is reached.
#[gpui::test]
fn text_drag_v4_retarget_mid_glide_does_not_jump(cx: &mut TestAppContext) {
    use crate::design::motion;
    use std::time::Duration;
    let note = format!("# Talent is a rumour\n\n{V4_P1}\n\n{V4_P2}\n");
    let (ws, cx, block, _press, _source_glyphs) = v4_glide_common_start(cx, &note, "Habits are");
    let aim = v4_glide_aim(&ws, cx, block, "matters");
    cx.simulate_mouse_move(aim, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
    std::thread::sleep(Duration::from_millis(3));
    draw(cx, &ws, (1440., 900.));
    motion::freeze(Some(Duration::from_millis(80)));
    std::thread::sleep(Duration::from_millis(3));
    draw(cx, &ws, (1440., 900.));
    let held = painted_glyphs_at(&ws, cx, block, (1440., 900.));
    // A second slot, still in the same paragraph. The slot moves the run, so
    // the preview text's byte indexes change; compare the painted places.
    let aim2 = v4_glide_aim(&ws, cx, block, "drawing");
    cx.simulate_mouse_move(aim2, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
    let first = v4_glyphs_frame(&ws, cx, block);
    let a = v4_sorted_positions(&held);
    let b = v4_sorted_positions(&first);
    assert_eq!(a.len(), b.len(), "the retarget paints the same glyphs");
    for (i, (h, f)) in a.iter().zip(&b).enumerate() {
        assert!(
            (h.0 - f.0).abs() <= 0.5 && (h.1 - f.1).abs() <= 0.5,
            "glyph {i} jumped on the retarget: {h:?} -> {f:?}"
        );
    }
    motion::freeze(Some(Duration::from_millis(160)));
    std::thread::sleep(Duration::from_millis(3));
    draw(cx, &ws, (1440., 900.));
    let end = painted_glyphs_at(&ws, cx, block, (1440., 900.));
    let c = v4_sorted_positions(&end);
    let d = v4_sorted_positions(&first);
    assert_eq!(c.len(), d.len(), "the landed frame paints the same glyphs");
    let mut moved = 0;
    for (e, f) in c.iter().zip(&d) {
        if (e.0 - f.0).abs() > 1. || (e.1 - f.1).abs() > 1. {
            moved += 1;
        }
    }
    assert!(moved > 0, "the retarget glided to the second slot");
    // The shown slot is a drop the paragraph accepts.
    cx.simulate_mouse_up(aim2, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    assert!(!text_drag_active(&ws, cx), "the drag ends");
    motion::freeze(None);
    motion::set_reflow_for_test(false);
    motion::set_test_level(None);
}

/// A slot change that adds or removes a line moves the rows below by one
/// painted row shift, gliding with the words; the second paragraph's glyphs
/// all carry the same offset, and land on the drop's layout.
#[gpui::test]
fn text_drag_v4_row_shift_moves_the_blocks_below_together(cx: &mut TestAppContext) {
    use crate::design::motion;
    use std::time::Duration;
    let note = format!(
        "# Talent is a rumour\n\n{V4_P1}\n\n{V4_P2}\n\nA short last paragraph below the moved one.\n"
    );
    let run = "matters for drawing, is a set of habits: measuring one thing against another, looking at the gap";
    motion::set_test_level(Some(crate::design::motion::Level::Playful));
    let (ws, cx) = open_files(cx, &[("row-shift".to_owned(), note)]);
    draw(cx, &ws, (390., 1800.));
    motion::set_reflow_for_test(true);
    motion::freeze(Some(Duration::ZERO));
    draw(cx, &ws, (390., 1800.));
    let first = block_with_text(&ws, cx, run);
    let below = block_with_text(&ws, cx, "A short last paragraph");
    let text = body_text(&ws, cx, first);
    let at = text.find(run).expect("the run");
    let source_height = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        let cache = e.cache.borrow();
        cache
            .get(&first)
            .expect("the source layout")
            .bounds
            .size
            .height
    });
    let before = painted_glyphs_at(&ws, cx, below, (390., 1800.));
    select_text(&ws, cx, first, at, at + run.len());
    draw(cx, &ws, (390., 1800.));
    let press = caret_point(&ws, cx, first, at + 2) + point(px(1.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        press + point(px(24.), px(0.)),
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (390., 1800.));
    assert!(text_drag_active(&ws, cx), "the run is held");
    // Find a slot whose preview gains or loses a line: only then do the rows
    // below move.
    let candidates = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        let stable = e
            .text_drag_preview_texts_debug()
            .map(|(_, stable, _, _)| stable)
            .expect("the preview");
        let cache = e.cache.borrow();
        let l = cache.get(&first).expect("the stable layout");
        let mut starts = vec![];
        for (i, c) in stable.text.char_indices() {
            if c.is_whitespace() {
                let s = i + c.len_utf8();
                if s < stable.text.len() && !stable.text[s..].trim().is_empty() {
                    starts.push(s);
                }
            }
        }
        starts
            .iter()
            .map(|s| l.position_for(*s) + point(px(1.), px(6.)))
            .collect::<Vec<_>>()
    });
    let mut chosen = None;
    for aim in &candidates {
        cx.simulate_mouse_move(*aim, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
        draw(cx, &ws, (390., 1800.));
        let height = ws.read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_drag_preview_height_debug()
        });
        if let Some(h) = height
            && (h - source_height).abs() > px(0.5)
        {
            chosen = Some(*aim);
            break;
        }
    }
    let aim = chosen.expect("a slot that changes the paragraph's height");
    // Already aimed: the glide started at the previous frame's place.
    std::thread::sleep(Duration::from_millis(3));
    motion::freeze(Some(Duration::from_millis(80)));
    std::thread::sleep(Duration::from_millis(3));
    draw(cx, &ws, (390., 1800.));
    let mid = painted_glyphs_at(&ws, cx, below, (390., 1800.));
    motion::freeze(Some(Duration::from_millis(160)));
    std::thread::sleep(Duration::from_millis(3));
    draw(cx, &ws, (390., 1800.));
    let end = painted_glyphs_at(&ws, cx, below, (390., 1800.));
    let before: std::collections::HashMap<usize, gpui::Bounds<gpui::Pixels>> =
        before.into_iter().collect();
    let mid: std::collections::HashMap<usize, gpui::Bounds<gpui::Pixels>> =
        mid.into_iter().collect();
    let end: std::collections::HashMap<usize, gpui::Bounds<gpui::Pixels>> =
        end.into_iter().collect();
    let mut shift: Option<f32> = None;
    let mut moved = 0;
    for (index, b) in &before {
        let m = mid
            .get(index)
            .expect("the mid frame paints the last paragraph");
        let e = end
            .get(index)
            .expect("the landing paints the last paragraph");
        let dy = f32::from(m.origin.y) - f32::from(b.origin.y);
        let total = f32::from(e.origin.y) - f32::from(b.origin.y);
        if total.abs() > 1. {
            moved += 1;
            assert!(
                dy.abs() < total.abs() - 0.5,
                "the last paragraph jumped with the row shift: {dy:.1} of {total:.1}"
            );
        }
        match shift {
            Some(prev) => assert!(
                (dy - prev).abs() <= 0.5,
                "the last paragraph's words move by different offsets: {prev:.1} vs {dy:.1}"
            ),
            None => shift = Some(dy),
        }
    }
    assert!(moved > 0, "the slot change moved the last paragraph");
    // The landing is the drop: the below rows at the new paragraph's height.
    cx.simulate_mouse_up(aim, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (390., 1800.));
    let dropped = painted_glyphs_at(&ws, cx, below, (390., 1800.));
    let dropped: std::collections::HashMap<usize, gpui::Bounds<gpui::Pixels>> =
        dropped.into_iter().collect();
    for (index, e) in &end {
        let d = dropped.get(index).expect("the dropped glyph");
        assert!(
            (e.origin.x - d.origin.x).abs() <= px(0.5)
                && (e.origin.y - d.origin.y).abs() <= px(0.5),
            "the below rows jumped at the drop: glyph {index} {e:?} -> {d:?}"
        );
    }
    motion::freeze(None);
    motion::set_reflow_for_test(false);
    motion::set_test_level(None);
}

/// Wall-clock bench: the frame a slot change costs, on a normal paragraph
/// and a 30k-character one. Run with `--ignored --nocapture`.
#[gpui::test]
#[ignore = "wall-clock bench: run with --ignored --nocapture"]
fn frame_cost_of_a_slot_change(cx: &mut TestAppContext) {
    use crate::design::motion;
    use std::time::{Duration, Instant};
    let big = "alpha beta gamma delta ".repeat(1500);
    for (name, body) in [("normal", V4_P2.to_owned()), ("30k", big)] {
        motion::set_test_level(Some(motion::Level::Playful));
        let note = format!("# N\n\n{body}\n");
        let (ws, cx) = open_files(cx, &[(format!("slot-cost-{name}"), note)]);
        draw(cx, &ws, (1440., 900.));
        motion::set_reflow_for_test(true);
        motion::freeze(Some(Duration::ZERO));
        let needle = if name == "normal" { "Nobody" } else { "alpha" };
        let block = block_with_text(&ws, cx, needle);
        let text = body_text(&ws, cx, block);
        let at = text.find(needle).expect("the run");
        let run = at..(at + needle.len() + 10).min(text.len());
        select_text(&ws, cx, block, run.start, run.end);
        draw(cx, &ws, (1440., 900.));
        let press = caret_point(&ws, cx, block, at + 2) + point(px(1.), px(6.));
        cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
        cx.simulate_mouse_move(
            press + point(px(24.), px(0.)),
            Some(gpui::MouseButton::Left),
            gpui::Modifiers::none(),
        );
        draw(cx, &ws, (1440., 900.));
        let aims = ws.read_with(cx, |w, cx| {
            let e = w.editor.as_ref().expect("the note").read(cx);
            let stable = e
                .text_drag_preview_texts_debug()
                .map(|(_, stable, _, _)| stable)
                .expect("the preview");
            let cache = e.cache.borrow();
            let l = cache.get(&block).expect("the stable layout");
            let mut starts = vec![];
            for (i, c) in stable.text.char_indices().take(2000) {
                if c.is_whitespace() {
                    let s = i + c.len_utf8();
                    if s < stable.text.len() {
                        starts.push(s);
                    }
                }
            }
            let band = (l.bounds.top() + px(4.))..(l.bounds.top() + px(160.));
            let mut out: Vec<_> = starts
                .iter()
                .filter_map(|s| {
                    let p = l.position_for(*s);
                    band.contains(&p.y).then(|| p + point(px(1.), px(6.)))
                })
                .collect();
            out.truncate(12);
            out
        });
        let mut times = Vec::new();
        for aim in aims {
            cx.simulate_mouse_move(aim, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
            let t = Instant::now();
            frame(&ws, cx);
            times.push(t.elapsed().as_secs_f64() * 1000.);
        }
        assert!(!times.is_empty(), "{name}: no slots were timed");
        times.sort_by(|a, b| a.total_cmp(b));
        let p50 = times[times.len() / 2];
        let p95 = times[(times.len() * 95 / 100).min(times.len() - 1)];
        let max = times[times.len() - 1];
        println!(
            "slot change {name}: {} frames, p50 {p50:.2} ms, p95 {p95:.2} ms, max {max:.2} ms",
            times.len()
        );
        motion::freeze(None);
        motion::set_reflow_for_test(false);
        motion::set_test_level(None);
    }
}

/// Once the glide lands nothing asks for a frame.
#[gpui::test]
fn text_drag_v4_glide_frames_stop_after_landing(cx: &mut TestAppContext) {
    use crate::design::motion;
    use std::time::Duration;
    let note = format!("# Talent is a rumour\n\n{V4_P1}\n\n{V4_P2}\n");
    let (ws, cx, block, _press, _source_glyphs) = v4_glide_common_start(cx, &note, "Habits are");
    let aim = v4_glide_aim(&ws, cx, block, "matters");
    cx.simulate_mouse_move(aim, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
    std::thread::sleep(Duration::from_millis(3));
    draw(cx, &ws, (1440., 900.));
    motion::freeze(Some(Duration::from_millis(160)));
    std::thread::sleep(Duration::from_millis(3));
    draw(cx, &ws, (1440., 900.));
    assert!(
        !ws.read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_drag_moving_debug()
        }),
        "the glide has landed"
    );
    // A landed glide starts no leg and asks for no frame of its own. (The
    // window may still have unrelated rest timers; count the glide's starts.)
    let before = ws
        .read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_drag_glide_requests()
        })
        .expect("the held preview");
    frame(&ws, cx);
    let after = ws
        .read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_drag_glide_requests()
        })
        .expect("the held preview");
    assert_eq!(after, before, "a landed glide starts no frame");
    motion::freeze(None);
    motion::set_reflow_for_test(false);
    motion::set_test_level(None);
}

#[gpui::test]
fn text_drag_v4_held_is_dropped_1000_playful(cx: &mut TestAppContext) {
    v4_held_frame_is_the_dropped_paragraph(cx, crate::design::motion::Level::Playful, 1000.);
}

/// QA F2 case C: a pointer at a row's start must drop at that row's first
/// word edge, never at a later row's word. The slot is read in the
/// paragraph without the run.
#[gpui::test]
fn text_drag_v4_a_pointer_at_a_row_start_drops_at_that_row(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_text(cx, &format!("# Talent is a rumour\n\n{V4_P1}\n\n{V4_P2}\n"));
    draw(cx, &ws, (1440., 900.));
    let blocks = text_blocks(&ws, cx);
    let (p2, _) = blocks[1];
    let text = body_text(&ws, cx, p2);
    let run = text.find("measuring one thing").expect("the run");
    select_text(&ws, cx, p2, run, run + "measuring one thing".len());
    draw(cx, &ws, (1440., 900.));
    let press = caret_point(&ws, cx, p2, run + 2) + point(px(1.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        press + point(px(20.), px(0.)),
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1440., 900.));
    assert!(text_drag_active(&ws, cx), "the run is held");
    // QA F2 case C: the pointer sits at the start of the fifth row.
    let (aim, first_edge) = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        let (_, stable, _, _) = e
            .text_drag_preview_texts_debug()
            .expect("the same-block preview");
        let cache = e.cache.borrow();
        let l = cache.get(&p2).expect("the stable layout");
        let rows = l.rows.clone();
        let row = rows.get(4).or_else(|| rows.last()).expect("a row");
        let mut edge = row.range.start;
        let is_edge = |text: &str, o: usize| {
            o == 0
                || o == text.len()
                || text[..o]
                    .chars()
                    .next_back()
                    .is_some_and(char::is_whitespace)
                || text[o..].chars().next().is_some_and(char::is_whitespace)
        };
        if !is_edge(&stable.text, edge) {
            for (i, c) in stable.text[row.range.clone()].char_indices() {
                if c.is_whitespace() {
                    edge = row.range.start + i;
                    break;
                }
            }
        }
        (l.position_for(edge) + point(px(1.), px(6.)), edge)
    });
    cx.simulate_mouse_move(aim, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    let (slot, want) = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        (
            e.text_drag_preview_debug().map(|(_, slot, _)| slot),
            e.text_drag_preview_real_debug(first_edge),
        )
    });
    assert_eq!(
        slot, want,
        "a row-start pointer drops at that row's first word edge, never a later row's"
    );
    let preview_plain = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .text_drag_preview_texts_debug()
            .map(|(_, _, t, _)| t.plain_text())
    });
    cx.simulate_mouse_up(aim, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        Some(body_text(&ws, cx, p2)),
        preview_plain,
        "the drop is the held paragraph"
    );
    crate::design::motion::set_test_level(None);
}

/// The run's own place is a real slot: home. The held paragraph is the document's own and a
/// release there edits nothing at all — no edit, no undo step, and every glyph stays put.
#[gpui::test]
fn text_drag_v4_the_runs_own_seam_is_home_and_a_release_there_edits_nothing(
    cx: &mut TestAppContext,
) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_text(cx, "# N\n\none two three four five\n");
    draw(cx, &ws, (1200., 800.));
    let (block, _) = text_block(&ws, cx);
    let text = body_text(&ws, cx, block);
    let two = text.find("two").expect("the run");
    select_text(&ws, cx, block, two, two + 3);
    draw(cx, &ws, (1200., 800.));
    let before = painted_glyphs_at(&ws, cx, block, (1200., 800.));
    let press = caret_point(&ws, cx, block, two + 1) + point(px(1.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        press + point(px(20.), px(0.)),
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1200., 800.));
    let stable_four = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        let (_, stable, _, _) = e.text_drag_preview_texts_debug().expect("the preview");
        stable.text.find("four").expect("the stable slot")
    });
    let aim = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        let cache = e.cache.borrow();
        let l = cache.get(&block).expect("the stable layout");
        l.position_for(stable_four) + point(px(1.), px(6.))
    });
    cx.simulate_mouse_move(aim, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    assert!(
        ws.read_with(cx, |w, cx| w
            .editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .text_drag_preview_home_debug())
            == Some(false),
        "four is an aimed slot, not home"
    );
    // The stable cut at the start of "three" maps to the run's own start: home.
    let cut = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        let (_, stable, _, _) = e.text_drag_preview_texts_debug().unwrap();
        let off = stable.text.find("three").expect("the stable cut");
        let cache = e.cache.borrow();
        let l = cache.get(&block).unwrap();
        l.position_for(off) + point(px(1.), px(6.))
    });
    cx.simulate_mouse_move(cut, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        assert_eq!(
            e.text_drag_preview_home_debug(),
            Some(true),
            "the run's own seam is home"
        );
        assert_eq!(e.text_drag_target_debug(), None, "home is not a move");
        assert_eq!(
            e.text_drag_preview_texts_debug()
                .map(|(_, _, t, _)| t.plain_text()),
            Some(text.clone()),
            "the held paragraph is the document's own"
        );
    });
    let held = painted_glyphs_at(&ws, cx, block, (1200., 800.));
    let by_index = |v: Vec<(usize, gpui::Bounds<gpui::Pixels>)>| {
        v.into_iter().collect::<std::collections::HashMap<_, _>>()
    };
    assert_eq!(
        by_index(held),
        by_index(before.clone()),
        "every held glyph is the original's"
    );
    cx.simulate_mouse_up(cut, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    assert_eq!(
        body_text(&ws, cx, block),
        "one two three four five",
        "a release at home edits nothing"
    );
    let undone = ws.update(cx, |w, cx| {
        let Some(ed) = w.editor.clone() else {
            return false;
        };
        ed.update(cx, |e, _| e.core.undo())
    });
    assert!(!undone, "home left no undo step");
    assert_eq!(
        by_index(painted_glyphs_at(&ws, cx, block, (1200., 800.))),
        by_index(before),
        "nothing moved"
    );
    crate::design::motion::set_test_level(None);
}

/// Out to another paragraph, back in, out again, drop: the two modes leave
/// nothing behind, and the drop uses the mode that is showing.
#[gpui::test]
fn text_drag_v4_switches_between_preview_and_cross_block_carry(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_text(
        cx,
        "# N\n\none two three four five\n\nsix seven eight nine ten\n",
    );
    draw(cx, &ws, (1200., 800.));
    let blocks = text_blocks(&ws, cx);
    let (p1, _) = blocks[0];
    let (p2, p2_len) = blocks[1];
    let text = body_text(&ws, cx, p1);
    let two = text.find("two").expect("the run");
    let four = text.find("four").expect("the slot");
    select_text(&ws, cx, p1, two, two + 3);
    draw(cx, &ws, (1200., 800.));
    let press = caret_point(&ws, cx, p1, two + 1) + point(px(1.), px(6.));
    let out = caret_point(&ws, cx, p2, p2_len.saturating_sub(3)) + point(px(1.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        press + point(px(20.), px(0.)),
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1200., 800.));
    assert!(
        ws.read_with(cx, |w, cx| w
            .editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .text_drag_preview_texts_debug()
            .is_some()),
        "a same-block lift shows the preview"
    );
    cx.simulate_mouse_move(out, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    let (preview, gap, carried) = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        (
            e.text_drag_preview_texts_debug().is_some(),
            e.text_drag_gap_debug().map(|(id, _)| id),
            e.text_drag_legacy_carry_debug(),
        )
    });
    assert!(!preview, "the preview is cleared while the pointer is away");
    assert_eq!(
        gap,
        Some(p2),
        "the old cross-block gap is in the target paragraph"
    );
    assert!(carried, "the old carry owns the run while away");
    // Back in: start the preview again, then aim at the stable word edge.
    let back = caret_point(&ws, cx, p1, four) + point(px(1.), px(6.));
    cx.simulate_mouse_move(back, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    let stable_four = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        let (_, stable, _, _) = e
            .text_drag_preview_texts_debug()
            .expect("the preview again");
        stable.text.find("four").expect("the stable slot")
    });
    let aim = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        let cache = e.cache.borrow();
        let l = cache.get(&p1).expect("the stable layout");
        l.position_for(stable_four) + point(px(1.), px(6.))
    });
    cx.simulate_mouse_move(aim, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    let (preview, gap, carried, slot) = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        (
            e.text_drag_preview_texts_debug().is_some(),
            e.text_drag_gap_debug().is_some(),
            e.text_drag_legacy_carry_debug(),
            e.text_drag_preview_debug().map(|(_, slot, _)| slot),
        )
    });
    assert!(preview, "the preview returns on the paragraph");
    assert!(!gap, "the old gap is gone when the preview returns");
    assert!(!carried, "the old carry is gone when the preview returns");
    assert_eq!(
        slot,
        Some(four),
        "the preview's slot is the stable word edge"
    );
    // Out again, then drop into the other paragraph.
    cx.simulate_mouse_move(out, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    assert!(ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        e.text_drag_preview_texts_debug().is_none() && e.text_drag_gap_debug().is_some()
    }));
    cx.simulate_mouse_up(out, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    assert_eq!(body_text(&ws, cx, p1), "one three four five");
    assert!(body_text(&ws, cx, p2).contains("two"));
    crate::design::motion::set_test_level(None);
}

/// Esc from the preview and Esc from the cross-block carry both clear every
/// flag and make no edit.
#[gpui::test]
fn text_drag_v4_esc_from_preview_or_carry_clears(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_text(
        cx,
        "# N\n\none two three four five\n\nsix seven eight nine ten\n",
    );
    draw(cx, &ws, (1200., 800.));
    let blocks = text_blocks(&ws, cx);
    let (p1, _) = blocks[0];
    let (p2, p2_len) = blocks[1];
    let before = (body_text(&ws, cx, p1), body_text(&ws, cx, p2));
    let text = before.0.clone();
    let two = text.find("two").unwrap();
    let four = text.find("four").unwrap();
    let press = caret_point(&ws, cx, p1, two + 1) + point(px(1.), px(6.));
    // Escape with the preview showing.
    select_text(&ws, cx, p1, two, two + 3);
    draw(cx, &ws, (1200., 800.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        press + point(px(20.), px(0.)),
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1200., 800.));
    assert!(text_drag_active(&ws, cx));
    cx.simulate_keystrokes("escape");
    draw(cx, &ws, (1200., 800.));
    assert!(!text_drag_active(&ws, cx), "Esc clears the preview");
    assert_eq!((body_text(&ws, cx, p1), body_text(&ws, cx, p2)), before);
    cx.simulate_mouse_up(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    assert_eq!((body_text(&ws, cx, p1), body_text(&ws, cx, p2)), before);
    // Escape with the cross-block carry showing.
    let out = caret_point(&ws, cx, p2, p2_len.saturating_sub(3)) + point(px(1.), px(6.));
    let _ = four;
    select_text(&ws, cx, p1, two, two + 3);
    draw(cx, &ws, (1200., 800.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(out, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    assert!(ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .text_drag_gap_debug()
            .is_some()
    }));
    cx.simulate_keystrokes("escape");
    draw(cx, &ws, (1200., 800.));
    assert!(
        !text_drag_active(&ws, cx),
        "Esc clears the cross-block carry"
    );
    assert_eq!((body_text(&ws, cx, p1), body_text(&ws, cx, p2)), before);
    cx.simulate_mouse_up(out, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    assert_eq!((body_text(&ws, cx, p1), body_text(&ws, cx, p2)), before);
    crate::design::motion::set_test_level(None);
}

/// The same phone, same paragraph: the held frame is the drop, and the touch
/// handles are gone while it moves.
#[gpui::test]
fn text_drag_v4_phone_held_is_dropped(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_text(cx, "# N\n\none two three four five\n");
    draw(cx, &ws, (390., 844.));
    let (block, _) = text_block(&ws, cx);
    let text = body_text(&ws, cx, block);
    let two = text.find("two").unwrap();
    let four = text.find("four").unwrap();
    select_text(&ws, cx, block, two, two + 3);
    draw(cx, &ws, (390., 844.));
    let press = caret_point(&ws, cx, block, two + 1) + point(px(1.), px(6.));
    cx.simulate_event(gpui::LongPressEvent {
        phase: gpui::TouchPhase::Started,
        start_position: press,
        position: press,
    });
    draw(cx, &ws, (390., 844.));
    assert!(text_drag_active(&ws, cx), "the long press holds the run");
    let stable_four = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        let (_, stable, _, _) = e.text_drag_preview_texts_debug().expect("the preview");
        stable.text.find("four").expect("the stable slot")
    });
    let aim = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        let cache = e.cache.borrow();
        let l = cache.get(&block).expect("the stable layout");
        l.position_for(stable_four) + point(px(1.), px(6.))
    });
    cx.simulate_event(gpui::LongPressEvent {
        phase: gpui::TouchPhase::Moved,
        start_position: press,
        position: aim,
    });
    draw(cx, &ws, (390., 844.));
    let slot = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .text_drag_preview_debug()
    });
    assert_eq!(slot.expect("the preview").1, four);
    assert!(
        cx.debug_bounds("hs").is_none(),
        "the handles hide while moving"
    );
    cx.simulate_event(gpui::LongPressEvent {
        phase: gpui::TouchPhase::Ended,
        start_position: press,
        position: aim,
    });
    draw(cx, &ws, (390., 844.));
    assert_eq!(body_text(&ws, cx, block), "one three two four five");
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
    crate::design::motion::set_test_level(None);
}

/// Past a row's right edge the slot is that row's end (F8), never the next
/// row's start: the stable slot stays inside the pointer's row.
#[gpui::test]
fn text_drag_v4_past_a_rows_end_is_that_rows_end(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_text(cx, &format!("# Talent is a rumour\n\n{V4_P1}\n\n{V4_P2}\n"));
    draw(cx, &ws, (1440., 900.));
    let blocks = text_blocks(&ws, cx);
    let (p2, _) = blocks[1];
    let text = body_text(&ws, cx, p2);
    let run = text.find("Habits are").expect("the run");
    select_text(&ws, cx, p2, run, run + "Habits are".len());
    draw(cx, &ws, (1440., 900.));
    let press = caret_point(&ws, cx, p2, run + 2) + point(px(1.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        press + point(px(20.), px(0.)),
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1440., 900.));
    let (aim, row) = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        let cache = e.cache.borrow();
        let l = cache.get(&p2).expect("the stable layout");
        let rows = l.rows.clone();
        let row = rows.get(1).or_else(|| rows.last()).expect("a row").clone();
        let aim = point(l.bounds.right() + px(200.), l.bounds.top() + row.y + px(6.));
        (aim, row.range)
    });
    cx.simulate_mouse_move(aim, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    let stable_slot = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .text_drag_preview_stable_slot_debug()
    });
    let stable_slot = stable_slot.expect("the preview");
    assert!(
        stable_slot >= row.start && stable_slot <= row.end,
        "a past-the-edge pointer stays on its row (its end is row.end): slot {stable_slot:?} row {row:?}"
    );
    crate::design::motion::set_test_level(None);
}

fn window_bounds(cx: &mut VisualTestContext) -> gpui::Bounds<gpui::Pixels> {
    let mut b = gpui::Bounds::default();
    cx.update(|window, _| b = window.bounds());
    b
}

fn drag_frame(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> Option<(
    gpui::Point<gpui::Pixels>,
    gpui::Point<gpui::Pixels>,
    delu_doc::model::BlockId,
    usize,
    bool,
    Vec<gpui::Bounds<gpui::Pixels>>,
    Option<gpui::Bounds<gpui::Pixels>>,
)> {
    let wb = window_bounds(cx);
    ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .text_drag_frame_debug(wb)
    })
}

fn overlay_bounds(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> Option<gpui::Bounds<gpui::Pixels>> {
    let wb = window_bounds(cx);
    ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .text_drag_overlay_debug(wb)
    })
}

fn glyph_rects(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    block: delu_doc::model::BlockId,
) -> Vec<gpui::Bounds<gpui::Pixels>> {
    ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .text_drag_glyphs_debug(block)
    })
}

fn scroll_top(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> gpui::Pixels {
    ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .text_drag_scroll_debug()
    })
}

fn overlap(a: &gpui::Bounds<gpui::Pixels>, b: &gpui::Bounds<gpui::Pixels>) -> bool {
    let w = (a.right().min(b.right()) - a.left().max(b.left())).max(gpui::px(0.));
    let h = (a.bottom().min(b.bottom()) - a.top().max(b.top())).max(gpui::px(0.));
    w > gpui::px(0.5) && h > gpui::px(0.5)
}

fn assert_disjoint(rects: &[gpui::Bounds<gpui::Pixels>], what: &str) {
    for (i, a) in rects.iter().enumerate() {
        for b in &rects[i + 1..] {
            assert!(!overlap(a, b), "{what}: {a:?} overlaps {b:?}");
        }
    }
}

fn block_bounds(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    block: delu_doc::model::BlockId,
) -> gpui::Bounds<gpui::Pixels> {
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        e.cache.borrow().get(&block).expect("laid out").bounds
    })
}

fn painted_glyphs_at(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    block: delu_doc::model::BlockId,
    size: (f32, f32),
) -> Vec<(usize, gpui::Bounds<gpui::Pixels>)> {
    gpui::start_glyph_probe();
    draw(cx, ws, size);
    let mut last: std::collections::HashMap<usize, (usize, gpui::Bounds<gpui::Pixels>)> =
        std::collections::HashMap::new();
    for (tag, index, origin, size) in gpui::take_glyph_probe() {
        if tag != block.0 || index == usize::MAX {
            continue;
        }
        last.insert(index, (index, gpui::Bounds::new(origin, size)));
    }
    last.into_values().collect()
}

fn painted_glyphs(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    block: delu_doc::model::BlockId,
) -> Vec<(usize, gpui::Bounds<gpui::Pixels>)> {
    painted_glyphs_at(ws, cx, block, (1200., 800.))
}

/// The vendor row window (patch 0130) through the app's own text system: the vendored crates sit
/// outside the workspace's test graph, so this is the gate's hook to the same `paint_rows` paths.
/// Painting one row of a wrapped line draws that row's glyphs at the whole line's origins and
/// walks none of the rows before it.
#[gpui::test]
fn a_wrapped_line_paints_one_row_at_the_whole_lines_origins(cx: &mut TestAppContext) {
    use gpui::{AppContext as _, Styled as _};
    struct LineView(std::rc::Rc<dyn Fn(&mut gpui::Window, &mut gpui::App)>);
    impl gpui::Render for LineView {
        fn render(
            &mut self,
            _: &mut gpui::Window,
            _: &mut gpui::Context<Self>,
        ) -> impl gpui::IntoElement {
            let paint = self.0.clone();
            gpui::canvas(|_, _, _| {}, move |_, _, window, cx| paint(window, cx)).size_full()
        }
    }
    crate::test_state::fresh(cx);
    let window = cx.add_window(|_, _| {
        LineView(std::rc::Rc::new(
            |window: &mut gpui::Window, cx: &mut gpui::App| {
                let text: gpui::SharedString =
                    "the quick brown fox jumps over the lazy dog and keeps running until the line is long enough to wrap several times"
                        .into();
                let run = gpui::TextRun {
                    len: text.len(),
                    font: gpui::font(".AppleSystemUIFont"),
                    color: gpui::black(),
                    ..Default::default()
                };
                let lines = window
                    .text_system()
                    .shape_text(text, gpui::px(16.), &[run], Some(gpui::px(160.)), None)
                    .expect("the line shapes");
                let line = &lines[0];
                let rows = line.wrap_boundaries().len() + 1;
                assert!(rows > 2, "the line wraps: {rows} rows");
                let lh = gpui::px(20.);
                let tops: Vec<_> = (0..rows).map(|i| lh * i as f32).collect();
                let origin = gpui::point(gpui::px(10.), gpui::px(10.));
                let collected = || {
                    let mut out = std::collections::HashMap::new();
                    for (_, index, at, _) in gpui::take_glyph_probe() {
                        if index != usize::MAX {
                            out.insert(index, at);
                        }
                    }
                    out
                };
                gpui::start_glyph_probe();
                line.paint_rows(origin, lh, &tops, gpui::TextAlign::Left, None, window, cx)
                    .expect("the whole line paints");
                let whole = collected();
                gpui::start_glyph_probe();
                line.paint_rows_window(
                    origin,
                    lh,
                    1,
                    &tops[1..],
                    gpui::TextAlign::Left,
                    None,
                    window,
                    cx,
                )
                .expect("one row paints");
                let one = collected();
                assert!(whole.len() > 20, "the whole line paints: {}", whole.len());
                assert!(
                    one.len() > 3 && one.len() < whole.len(),
                    "one row paints: {}",
                    one.len()
                );
                let first = *whole.keys().min().expect("glyphs");
                assert!(
                    one.keys().all(|i| *i > first),
                    "a glyph of the row above the window was walked: {:?} vs {first}",
                    one.keys().min()
                );
                for (index, at) in &one {
                    let want = whole.get(index).expect("a painted glyph");
                    assert!(
                        (at.x - want.x).abs() < gpui::px(0.01)
                            && (at.y - want.y).abs() < gpui::px(0.01),
                        "glyph {index} moved: {want:?} -> {at:?}"
                    );
                }
            },
        ))
    });
    cx.update_window(window.into(), |_, window, cx| {
        window.draw(cx).clear(cx);
    })
    .expect("the line's frame");
}

/// The painted rows of a block, in window coordinates: byte range and top.
fn painted_rows(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    block: delu_doc::model::BlockId,
) -> Vec<(usize, usize, gpui::Pixels)> {
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        e.cache
            .borrow()
            .get(&block)
            .map(|l| {
                // The rows this frame painted: the built map includes the page's overdraw,
                // which shows nothing and is not a row the tests may point at.
                l.window_range()
                    .filter_map(|ri| l.rows.get(ri.checked_sub(l.first_row)?))
                    .map(|r| (r.range.start, r.range.end, l.bounds.top() + r.y + r.base_dy))
                    .collect()
            })
            .unwrap_or_default()
    })
}

macro_rules! carry_word_selectors {
    ($($n:expr),* $(,)?) => {
        const CARRY_WORD_SELECTORS: &[&str] = &[
            $(concat!("text-drag-carry-word-", stringify!($n))),*
        ];
    };
}
carry_word_selectors!(
    0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25,
    26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49,
    50, 51, 52, 53, 54, 55, 56, 57, 58, 59, 60, 61, 62, 63,
);

/// The painted word divs of the carried run, in window coordinates.
fn carried_word_rects(cx: &mut VisualTestContext) -> Vec<gpui::Bounds<gpui::Pixels>> {
    let mut out = Vec::new();
    for selector in CARRY_WORD_SELECTORS {
        match cx.debug_bounds(selector) {
            Some(b) => out.push(b),
            None => break,
        }
    }
    out
}

fn carry_info(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> (
    gpui::Point<gpui::Pixels>,
    gpui::Point<gpui::Pixels>,
    u32,
    usize,
) {
    ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .text_drag_carry_debug()
            .expect("a carried shape")
    })
}

fn word_starts(text: &str) -> Vec<usize> {
    let mut out = Vec::new();
    let mut in_word = false;
    for (i, c) in text.char_indices() {
        if c.is_whitespace() {
            in_word = false;
        } else if !in_word {
            out.push(i);
            in_word = true;
        }
    }
    out
}

#[gpui::test]
#[gpui::test]
#[gpui::test]
#[gpui::test]
#[gpui::test]
fn text_drag_settles_without_overlaps(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Playful));
    let (ws, cx) = open_with_text(
        cx,
        "# N\n\nfirst paragraph one two three four five\n\nsecond paragraph six seven eight nine ten\n",
    );
    draw(cx, &ws, (1200., 800.));
    let blocks = text_blocks(&ws, cx);
    let (a, _) = blocks[0];
    let (b, b_len) = blocks[1];
    select_text(&ws, cx, a, 4, 13);
    draw(cx, &ws, (1200., 800.));
    let press = caret_point(&ws, cx, a, 6) + point(px(2.), px(6.));
    let target = caret_point(&ws, cx, b, b_len.saturating_sub(3)) + point(px(2.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        target,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1200., 800.));
    for _ in 0..60 {
        draw(cx, &ws, (1200., 800.));
        std::thread::sleep(std::time::Duration::from_millis(8));
    }
    draw(cx, &ws, (1200., 800.));
    let moving = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        (e.text_drag_moving_debug(), e.text_drag_closing_debug())
    });
    assert_eq!(moving, (false, false), "the drag settled");
    assert_disjoint(&glyph_rects(&ws, cx, a), "source glyphs");
    assert_disjoint(&glyph_rects(&ws, cx, b), "target glyphs");
}

#[gpui::test]
fn text_drag_run_ending_in_punctuation_gets_one_space(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Playful));
    let (ws, cx) = open_with_text(cx, "# N\n\nwalk to the ferry.\n\nnew st\n");
    draw(cx, &ws, (1200., 800.));
    let blocks = text_blocks(&ws, cx);
    let (a, _) = blocks[0];
    let (b, _) = blocks[1];
    select_text(&ws, cx, a, 12, 18);
    draw(cx, &ws, (1200., 800.));
    let press = caret_point(&ws, cx, a, 14) + point(px(1.), px(1.));
    let target = caret_point(&ws, cx, b, 0);
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    cx.simulate_mouse_move(target, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    cx.simulate_mouse_up(target, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    assert_eq!(body_text(&ws, cx, a), "walk to the");
    assert_eq!(body_text(&ws, cx, b), "ferry. new st");
}

#[gpui::test]
fn text_drag_release_left_of_the_column_targets_the_block_start(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_text(
        cx,
        "# N\n\none\n\ntwo\n\nthree\n\nfour\n\nfive starts here\n",
    );
    draw(cx, &ws, (1200., 800.));
    let blocks = text_blocks(&ws, cx);
    let (a, _) = blocks[0];
    let (target_block, _) = *blocks.last().expect("the fifth paragraph");
    select_text(&ws, cx, a, 0, 3);
    draw(cx, &ws, (1200., 800.));
    let press = caret_point(&ws, cx, a, 1) + point(px(1.), px(1.));
    let b = block_bounds(&ws, cx, target_block);
    let target = point(b.left() - px(20.), b.top() + px(8.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        target,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1200., 800.));
    let (_, _, block, slot, _, gaps, _) = drag_frame(&ws, cx).expect("a frame");
    assert_eq!(block, target_block, "the left-of-column row answers");
    assert_eq!(slot, 0, "the block start");
    assert!(!gaps.is_empty(), "the gap shows at the block start");
    cx.simulate_mouse_up(target, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    assert!(body_text(&ws, cx, target_block).starts_with("one "));
}

#[gpui::test]
fn text_drag_hidden_source_run_is_not_painted(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_text(
        cx,
        "# N\n\nSomebody else on this and the before-and-after portraits are the best argument.\n\nNobody is born seeing better than anybody else.\n",
    );
    draw(cx, &ws, (1200., 800.));
    let blocks = text_blocks(&ws, cx);
    let (a, _) = blocks[0];
    let (b, _) = blocks[1];
    select_text(&ws, cx, a, 0, 5);
    draw(cx, &ws, (1200., 800.));
    let press = caret_point(&ws, cx, a, 2) + point(px(1.), px(1.));
    let target = caret_point(&ws, cx, b, 4);
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        target,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    let painted = painted_glyphs(&ws, cx, a);
    assert!(
        painted.iter().all(|(index, _)| !(0..5).contains(index)),
        "the hidden source run was painted: {painted:?}"
    );
}

fn text_drag_deadline_snaps(
    cx: &mut TestAppContext,
    level: crate::design::motion::Level,
    width: f32,
) {
    crate::design::motion::set_test_level(Some(level));
    let (ws, cx) = open_with_text(
        cx,
        "# N\n\nfirst paragraph one two three four five six seven eight nine ten\n\nsecond paragraph eleven twelve thirteen fourteen fifteen sixteen\n\nthird paragraph seventeen eighteen nineteen twenty\n",
    );
    draw(cx, &ws, (width, 800.));
    let blocks = text_blocks(&ws, cx);
    let (a, _) = blocks[0];
    let (b, _) = blocks[1];
    select_text(&ws, cx, a, 4, 13);
    draw(cx, &ws, (width, 800.));
    let press = caret_point(&ws, cx, a, 6) + point(px(2.), px(6.));
    let target = caret_point(&ws, cx, b, 8);
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        target,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (width, 800.));
    // The executor clock is the test clock: advance past the 470 ms
    // deadline and drain the timer task. Retry only the clock drain, never a
    // real sleep, so a busy machine cannot change the outcome.
    let mut settled_without_a_frame = (true, true);
    for _ in 0..4 {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(520));
        cx.run_until_parked();
        settled_without_a_frame = ws.read_with(cx, |w, cx| {
            let e = w.editor.as_ref().expect("the note").read(cx);
            (e.text_drag_moving_debug(), e.text_drag_closing_debug())
        });
        if settled_without_a_frame == (false, false) {
            break;
        }
    }
    assert_eq!(
        settled_without_a_frame,
        (false, false),
        "the deadline timer snapped without a frame at {level:?}"
    );
    let source = painted_glyphs(&ws, cx, a);
    let target = painted_glyphs(&ws, cx, b);
    assert!(!source.is_empty() && !target.is_empty());
    let heavy = |a: &gpui::Bounds<gpui::Pixels>, b: &gpui::Bounds<gpui::Pixels>| {
        let w = (a.right().min(b.right()) - a.left().max(b.left())).max(px(0.));
        let same_row = (a.top() - b.top()).abs() < px(1.);
        same_row && w > px(6.)
    };
    for (i, (_, a)) in source.iter().enumerate() {
        for (_, b) in &source[i + 1..] {
            assert!(
                !heavy(a, b),
                "source overlap after the deadline: {a:?} {b:?}"
            );
        }
    }
    for (i, (_, a)) in target.iter().enumerate() {
        for (_, b) in &target[i + 1..] {
            assert!(
                !heavy(a, b),
                "target overlap after the deadline: {a:?} {b:?}"
            );
        }
    }
    let moving = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        (e.text_drag_moving_debug(), e.text_drag_closing_debug())
    });
    assert_eq!(moving, (false, false), "the deadline snapped at {level:?}");
}

/// The drag's springs and its 450 ms deadline run on the pinnable motion clock: one frame with
/// that clock frozen past the deadline snaps the held run, however long the machine took between
/// frames. (The executor's 470 ms snap task is a separate, test-clock path, covered above.)
#[gpui::test]
fn a_frozen_clock_past_the_drag_deadline_snaps_the_run(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Playful));
    crate::design::motion::set_reflow_for_test(true);
    crate::design::motion::freeze(Some(std::time::Duration::ZERO));
    let (ws, cx) = open_with_text(
        cx,
        "# N\n\nfirst paragraph one two three four five six seven eight nine ten\n\nsecond paragraph eleven twelve thirteen fourteen fifteen sixteen\n",
    );
    draw(cx, &ws, (1200., 800.));
    let blocks = text_blocks(&ws, cx);
    let (a, _) = blocks[0];
    let (b, _) = blocks[1];
    select_text(&ws, cx, a, 4, 13);
    draw(cx, &ws, (1200., 800.));
    let press = caret_point(&ws, cx, a, 6) + point(px(2.), px(6.));
    let target = caret_point(&ws, cx, b, 8);
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        target,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1200., 800.));
    let moving = |cx: &mut VisualTestContext| {
        ws.read_with(cx, |w, cx| {
            let e = w.editor.as_ref().expect("the note").read(cx);
            (e.text_drag_moving_debug(), e.text_drag_closing_debug())
        })
    };
    assert!(moving(cx).0, "the held run glides before the deadline");
    // The deadline is motion time: the pinned clock at 0 holds the springs; at 520 ms one frame
    // snaps them, with no real time involved.
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(520)));
    draw(cx, &ws, (1200., 800.));
    let after = moving(cx);
    assert_eq!(
        after,
        (false, false),
        "a frozen clock past the deadline did not snap the run: {after:?}"
    );
    crate::design::motion::set_test_level(None);
    crate::design::motion::freeze(None);
    crate::design::motion::set_reflow_for_test(false);
}

#[gpui::test]
fn text_drag_deadline_snaps_at_off(cx: &mut TestAppContext) {
    text_drag_deadline_snaps(cx, crate::design::motion::Level::Off, 1200.);
}

#[gpui::test]
fn text_drag_deadline_snaps_at_gentle(cx: &mut TestAppContext) {
    text_drag_deadline_snaps(cx, crate::design::motion::Level::Gentle, 1200.);
}

#[gpui::test]
fn text_drag_deadline_snaps_at_playful_on_a_wrap(cx: &mut TestAppContext) {
    text_drag_deadline_snaps(cx, crate::design::motion::Level::Playful, 390.);
}

#[gpui::test]
fn text_drag_grab_is_press_minus_the_painted_run(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Gentle));
    crate::design::motion::set_reflow_for_test(true);
    let (ws, cx) = open_with_text(cx, "# N\n\nfirst paragraph one two three\n");
    draw(cx, &ws, (1200., 800.));
    let (block, _) = text_block(&ws, cx);
    select_text(&ws, cx, block, 4, 13);
    draw(cx, &ws, (1200., 800.));
    let (selection, expected) = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        let range = e
            .core
            .range_in(block, &e.core.units())
            .expect("a selection");
        let expected = e
            .cache
            .borrow()
            .get(&block)
            .expect("laid out")
            .rects_for(range)
            .into_iter()
            .reduce(|a, b| {
                gpui::Bounds::from_corners(
                    point(a.left().min(b.left()), a.top().min(b.top())),
                    point(a.right().max(b.right()), a.bottom().max(b.bottom())),
                )
            });
        (e.text_drag_selection_bounds_debug(), expected)
    });
    assert_eq!(
        selection, expected,
        "selection bounds are the painted rects"
    );
    let press = caret_point(&ws, cx, block, 6) + point(px(2.), px(6.));
    let target = caret_point(&ws, cx, block, 20);
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    // A resize between the press and the move repaints the run at a shifted
    // place. The grab must still be the press-time one.
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(80)));
    draw(cx, &ws, (1000., 800.));
    cx.simulate_mouse_move(
        target,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    let grab = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .text_drag_grab_debug()
    });
    assert_eq!(grab, selection.map(|b| press - b.origin));
    crate::design::motion::freeze(None);
    crate::design::motion::set_reflow_for_test(false);
    crate::design::motion::set_test_level(None);
}
#[gpui::test]
fn text_drag_carries_a_wrapped_run_in_the_opening_shape(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_text(
        cx,
        "# N\n\nfirst paragraph one two three four five six seven eight nine ten eleven twelve\n\nsecond paragraph target\n",
    );
    draw(cx, &ws, (390., 800.));
    let blocks = text_blocks(&ws, cx);
    let (a, _) = blocks[0];
    let (b, _) = blocks[1];
    select_text(&ws, cx, a, 4, 45);
    draw(cx, &ws, (390., 800.));
    let press = caret_point(&ws, cx, a, 8) + point(px(1.), px(1.));
    let target = caret_point(&ws, cx, b, 2);
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        target,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (390., 800.));
    let words = carried_word_rects(cx);
    assert!(!words.is_empty(), "the shaped carry is painted");
    let (_, _, _, count) = carry_info(&ws, cx);
    assert_eq!(words.len(), count, "every shaped word is painted");
    let rows: std::collections::HashSet<i32> = words
        .iter()
        .map(|w| f32::from(w.top()).round() as i32)
        .collect();
    assert!(rows.len() >= 2, "the carry wraps to the column: {words:?}");
    let win = window_bounds(cx);
    for w in &words {
        assert!(w.left() >= win.left() && w.right() <= win.right(), "{w:?}");
    }
    crate::design::motion::set_test_level(None);
}

#[gpui::test]
fn text_drag_left_of_the_column_targets_the_block_start(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_text(
        cx,
        "# N\n\none\n\ntwo\n\nthree\n\nfour\n\nfive\n\nsix\n\nseven\n\neight\n\nnine\n\nten\n\neleven\n\ntwelve\n",
    );
    draw(cx, &ws, (1440., 900.));
    let blocks = text_blocks(&ws, cx);
    let (a, _) = blocks[0];
    let (under, _) = blocks
        .iter()
        .map(|(id, _)| (*id, block_bounds(&ws, cx, *id)))
        .min_by(|(_, a), (_, b)| {
            let da = (a.center().y - px(687.)).abs();
            let db = (b.center().y - px(687.)).abs();
            f32::from(da).total_cmp(&f32::from(db))
        })
        .expect("a paragraph near y 687");
    select_text(&ws, cx, a, 0, 3);
    draw(cx, &ws, (1440., 900.));
    // Bounds after the selection's own layout pass: the page may have scrolled under the test.
    let under_bounds = block_bounds(&ws, cx, under);
    let press = caret_point(&ws, cx, a, 1) + point(px(1.), px(1.));
    let target = point(px(350.), under_bounds.top() + px(8.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        target,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1440., 900.));
    let (pointer, _, block, _, inline, gaps, _) = drag_frame(&ws, cx).expect("a frame");
    assert_eq!(block, under, "the row under the pointer answers");
    let drop_target = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .text_drag_target_debug()
    });
    assert_eq!(
        drop_target.map(|p| p.offset),
        Some(0),
        "the drop lands at the block start"
    );
    assert!(!gaps.is_empty(), "the gap shows at the block start");
    if !inline {
        let b = overlay_bounds(&ws, cx).expect("the carried overlay");
        assert!(
            b.contains(&pointer),
            "the run stays under the pointer: {b:?} {pointer:?}"
        );
    }
    cx.simulate_mouse_up(target, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    assert!(body_text(&ws, cx, under).starts_with("one "));
}

#[gpui::test]
fn text_drag_multi_block_undo_restores_the_source_break(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_text(
        cx,
        "# N\n\none two three\n\nNobody is born seeing better\n\nseven eight nine ten\n",
    );
    draw(cx, &ws, (1200., 800.));
    let blocks = text_blocks(&ws, cx);
    let (a, a_len) = blocks[0];
    let (b, _) = blocks[1];
    let (t, _) = blocks[2];
    let before = text_blocks(&ws, cx);
    select_across(&ws, cx, (a, a_len), (b, 2));
    draw(cx, &ws, (1200., 800.));
    let press = caret_point(&ws, cx, b, 1);
    let target = caret_point(&ws, cx, t, 6);
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        target,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1200., 800.));
    cx.simulate_mouse_up(target, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    cx.simulate_keystrokes("cmd-z");
    draw(cx, &ws, (1200., 800.));
    assert_eq!(text_blocks(&ws, cx), before, "one undo restores the blocks");
    let indices = |text: &str| {
        text.char_indices()
            .map(|(i, _)| i)
            .collect::<std::collections::HashSet<_>>()
    };
    for (id, text) in [
        (a, "one two three"),
        (b, "Nobody is born seeing better"),
        (t, "seven eight nine ten"),
    ] {
        let painted = painted_glyphs(&ws, cx, id)
            .into_iter()
            .map(|(i, _)| i)
            .collect::<std::collections::HashSet<_>>();
        assert_eq!(painted, indices(text), "painted glyphs restored the block");
    }
}

#[gpui::test]
fn text_drag_keeps_the_grabbed_point_under_the_pointer(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_text(
        cx,
        "# N\n\nEdwards built a whole course on this.\n\nNobody is born seeing better than anybody else.\n",
    );
    draw(cx, &ws, (1440., 900.));
    let blocks = text_blocks(&ws, cx);
    let (a, _) = blocks[0];
    let (target, _) = blocks[1];
    let text = body_text(&ws, cx, a);
    let run = text.find("built").expect("the word to carry");
    select_text(&ws, cx, a, run, run + 5);
    draw(cx, &ws, (1440., 900.));
    let start = caret_point(&ws, cx, a, run);
    // QA 75 N41: press 12 px into the word, not on its left edge.
    let press = point(start.x + px(12.), start.y + px(6.));
    let pointer = caret_point(&ws, cx, target, 7) + point(px(2.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        pointer,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1440., 900.));
    let words = carried_word_rects(cx);
    assert_eq!(words.len(), 1, "one carried word: {words:?}");
    assert!(
        (words[0].left() - (pointer.x - px(12.))).abs() <= px(1.),
        "the pressed point stays 12 px into the carried word: {:?}, pointer {:?}",
        words[0],
        pointer
    );
    crate::design::motion::set_test_level(None);
}

/// A multi-block drop must leave the editor focused: one cmd-Z then undoes
/// the move even if the pointer-up moved focus off the note (QA 75 N35).
#[gpui::test]
fn text_drag_multi_block_drop_restores_focus_for_one_undo(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_text(
        cx,
        "# N\n\none two three\n\nNobody is born seeing better\n\nseven eight nine ten\n",
    );
    draw(cx, &ws, (1200., 800.));
    let blocks = text_blocks(&ws, cx);
    let (a, a_len) = blocks[0];
    let (b, _) = blocks[1];
    let (t, _) = blocks[2];
    let before = text_blocks(&ws, cx);
    select_across(&ws, cx, (a, a_len), (b, 2));
    draw(cx, &ws, (1200., 800.));
    let press = caret_point(&ws, cx, b, 1);
    let pointer = caret_point(&ws, cx, t, 6);
    let stale = cx.update(|window, cx| {
        let h = cx.focus_handle();
        window.focus(&h, cx);
        h
    });
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        pointer,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    // The pointer-up moved focus off the note in QA 75: model it just before
    // the release, so the drop has to restore the editor itself.
    cx.update(|window, cx| {
        window.focus(&stale, cx);
    });
    cx.simulate_mouse_up(pointer, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    let focused = cx.update(|window, cx| {
        ws.read_with(cx, |w, _| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .focus
                .is_focused(window)
        })
    });
    assert!(focused, "the editor owns focus right after the drop");
    cx.simulate_keystrokes("cmd-z");
    draw(cx, &ws, (1200., 800.));
    assert_eq!(text_blocks(&ws, cx), before, "one undo restores the move");
    crate::design::motion::set_test_level(None);
}

/// QA 75 N36: X5 empties P2, so the first frame after the drop must measure
/// that paragraph at one empty row, not keep the three rows it had while the
/// run was held. The band cleared only after another click in the web build.
#[gpui::test]
fn text_drag_multi_block_drop_leaves_no_blank_band(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_text(
        cx,
        "# N\n\nWhen an adult says \"I can't draw\", they are reporting a rumour they heard about themselves at the age of nine.\n\nNobody is born seeing better than anybody else. Seeing is a set of habits: measuring one thing against another, looking at the gap instead of the object, believing your eye over your idea. Habits are learned. Edwards built a whole course on this.\n\nI am my own small experiment.\n\nCan anyone really learn?\n\nI think anyone, but I notice I am arguing with myself and have not worked out which of us is right.\n",
    );
    draw(cx, &ws, (1200., 800.));
    let blocks = text_blocks(&ws, cx);
    let (a, _) = blocks[1];
    let (b, _) = blocks[2];
    let (t, _) = blocks[4];
    assert!(painted_rows(&ws, cx, a).len() >= 3, "the source wraps");
    select_across(&ws, cx, (a, 0), (b, 1));
    draw(cx, &ws, (1200., 800.));
    let press = caret_point(&ws, cx, b, 1);
    let pointer = caret_point(&ws, cx, t, 6);
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        pointer,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    cx.simulate_mouse_up(pointer, gpui::MouseButton::Left, gpui::Modifiers::none());
    let ids: Vec<_> = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .core
            .units()
            .into_iter()
            .map(|u| u.id)
            .collect()
    });
    assert!(
        !ids.contains(&a),
        "the fully moved source paragraph must not leave an empty band"
    );
    assert!(
        text_blocks(&ws, cx).iter().all(|(_, len)| *len > 0),
        "a move left an empty paragraph behind"
    );
}

#[gpui::test]
fn text_drag_refused_slot_keeps_the_shown_gap(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_text(
        cx,
        "# N\n\none two three\n\nfour five six\n\nseven eight nine ten\n",
    );
    draw(cx, &ws, (1200., 800.));
    let blocks = text_blocks(&ws, cx);
    let (a, _) = blocks[0];
    let (b, _) = blocks[1];
    let before = blocks
        .iter()
        .map(|(id, _)| (*id, body_text(&ws, cx, *id)))
        .collect::<Vec<_>>();
    select_across(&ws, cx, (a, 7), (b, 4));
    draw(cx, &ws, (1200., 800.));
    let press = caret_point(&ws, cx, a, 9) + point(px(1.), px(6.));
    // This point is inside the carried run, so the shown slot is refused.
    let at = caret_point(&ws, cx, b, 2) + point(px(4.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(at, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    let (_, _, frame_block, _, _, gaps, _) = drag_frame(&ws, cx).expect("a frame");
    assert_eq!(frame_block, b, "the gap stays on the pointer's block");
    assert!(!gaps.is_empty(), "the gap stays open on refusal");
    let target = ws
        .read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_drag_target_debug()
        })
        .expect("a target even when the move is refused");
    assert_eq!(target.block, b, "no distant fallback slot");
    let can_move = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .core
            .can_move_range(
                (
                    crate::editor::core::Pos::new(a, 7),
                    crate::editor::core::Pos::new(b, 4),
                ),
                target,
            )
    });
    assert!(!can_move, "the shown slot is a refused move");

    cx.simulate_mouse_up(at, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    let actual = blocks
        .iter()
        .map(|(id, _)| (*id, body_text(&ws, cx, *id)))
        .collect::<Vec<_>>();
    assert_eq!(actual, before, "a refused drop changes no characters");
    crate::design::motion::set_test_level(None);
}

#[gpui::test]
fn text_drag_gap_does_not_cover_painted_glyphs(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_text(
        cx,
        "# N\n\nWhen an adult says no, they report a rumour. Somebody in the class could do horses.\n\nNobody is born seeing better than anybody else. Seeing is a set of habits: measuring one thing against another, looking at the gap instead of the object. Habits are learned. Edwards built a whole course on this.\n\nI could not draw a bicycle.\n",
    );
    draw(cx, &ws, (1440., 900.));
    let blocks = text_blocks(&ws, cx);
    let (b, _) = blocks[1];
    let (c, _) = blocks[2];
    select_text(&ws, cx, c, 0, 8);
    draw(cx, &ws, (1440., 900.));
    let press = caret_point(&ws, cx, c, 3) + point(px(1.), px(1.));
    let target = caret_point(&ws, cx, b, 90);
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        target,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1440., 900.));
    let (_, _, _, _, _, gaps, _) = drag_frame(&ws, cx).expect("a frame");
    assert!(!gaps.is_empty(), "a gap is shown");
    let target_pos = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .text_drag_target_debug()
    });
    let Some(target_pos) = target_pos else {
        panic!("a target");
    };
    let text = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .core
            .text_of(target_pos.block)
            .map(|t| t.text.clone())
            .unwrap_or_default()
    });
    assert!(
        target_pos.offset == 0
            || text[..target_pos.offset]
                .chars()
                .next_back()
                .is_some_and(char::is_whitespace),
        "the gap is at a word edge: {target_pos:?}"
    );
    let painted = painted_glyphs_at(&ws, cx, b, (1440., 900.))
        .into_iter()
        .map(|(i, _)| i)
        .collect::<std::collections::HashSet<_>>();
    let expected = text
        .char_indices()
        .map(|(i, _)| i)
        .collect::<std::collections::HashSet<_>>();
    assert_eq!(painted, expected, "the held gap hides no painted glyph");
}

#[gpui::test]
fn text_drag_cross_block_gap_opens_on_the_painted_row(cx: &mut TestAppContext) {
    for level in [
        crate::design::motion::Level::Off,
        crate::design::motion::Level::Playful,
    ] {
        crate::design::motion::set_test_level(Some(level));
        let (ws, cx) = open_with_text(
            cx,
            "# N\n\nNobody is born seeing better than anybody else. Seeing is a set of habits: measuring one thing against another, looking at the gap instead of the object. Habits are learned. Edwards built a whole course on this.\n\nSomebody else.\n",
        );
        draw(cx, &ws, (1440., 900.));
        let blocks = text_blocks(&ws, cx);
        let (target, _) = blocks[0];
        let (source, _) = blocks[1];
        let rows = painted_rows(&ws, cx, target);
        assert!(rows.len() >= 2, "the target paragraph wraps: {rows:?}");
        let (row_start, row_end, row_top) = rows[1];
        select_text(&ws, cx, source, 0, 8);
        draw(cx, &ws, (1440., 900.));
        let press = caret_point(&ws, cx, source, 3) + point(px(2.), px(6.));
        let x = caret_point(&ws, cx, target, (row_start + row_end) / 2).x;
        let pointer = point(x, row_top);
        cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
        cx.simulate_mouse_move(
            pointer,
            Some(gpui::MouseButton::Left),
            gpui::Modifiers::none(),
        );
        draw(cx, &ws, (1440., 900.));
        let (_, _, frame_block, _, _, gaps, _) = drag_frame(&ws, cx).expect("a frame");
        assert_eq!(frame_block, target, "the panel under the pointer answers");
        let target_pos = ws.read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_drag_target_debug()
        });
        let Some(target_pos) = target_pos else {
            panic!("a painted gap must always have a drop target at {level:?}");
        };
        let info = ws.read_with(cx, |w, cx| {
            let e = w.editor.as_ref().expect("the note").read(cx);
            let cache = e.cache.borrow();
            let l = cache.get(&target).expect("target layout");
            let local = pointer.y - l.bounds.top();
            format!(
                "pointer {pointer:?} bounds_top {:?} local {local:?} first {} built {} total {} rows0 {:?}",
                l.bounds.top(),
                l.first_row,
                l.rows.len(),
                l.total_rows,
                l.rows.first().map(|r| (r.y, r.h))
            )
        });
        assert!(
            (row_start..=row_end).contains(&target_pos.offset),
            "the drop is on the pointer's row: {target_pos:?} in {rows:?} ({info})"
        );
        assert!(
            gaps.iter().any(|g| (g.top() - row_top).abs() < px(1.)),
            "the gap opens on the painted row 2 at {level:?}: {gaps:?}, row top {row_top:?}"
        );
        let expected = ws.read_with(cx, |w, cx| {
            let e = w.editor.as_ref().expect("the note").read(cx);
            let mut core = e.core.clone();
            let from = crate::editor::core::Pos::new(source, 0);
            let to = crate::editor::core::Pos::new(source, 8);
            core.move_range((from, to), target_pos).expect("the move");
            core.text_of(target)
                .map(|t| t.text.clone())
                .unwrap_or_default()
        });
        cx.simulate_mouse_up(pointer, gpui::MouseButton::Left, gpui::Modifiers::none());
        draw(cx, &ws, (1440., 900.));
        assert_eq!(
            body_text(&ws, cx, target),
            expected,
            "the run lands where the gap showed at {level:?}"
        );
    }
    crate::design::motion::set_test_level(None);
}

#[gpui::test]
fn text_drag_frame_starved_springs_snap_once(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Playful));
    let (ws, cx) = open_with_text(
        cx,
        "# N\n\nNobody is born seeing better than anybody else. Seeing is a set of habits: measuring one thing against another, looking at the gap instead of the object.\n\nSomebody else.\n",
    );
    // QA sets the viewport after load; drag geometry must follow the resize.
    draw(cx, &ws, (1200., 800.));
    draw(cx, &ws, (1440., 900.));
    let blocks = text_blocks(&ws, cx);
    let (target, _) = blocks[0];
    let (source, _) = blocks[1];
    let expected: std::collections::HashSet<usize> = body_text(&ws, cx, target)
        .char_indices()
        .map(|(i, _)| i)
        .collect();
    select_text(&ws, cx, source, 0, 8);
    draw(cx, &ws, (1440., 900.));
    let press = caret_point(&ws, cx, source, 3) + point(px(2.), px(6.));
    let pointer = caret_point(&ws, cx, target, 90) + point(px(4.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        pointer,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    // No draw during the hold: the tab advances only the executor clock.
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(520));
    cx.run_until_parked();
    let forced = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .text_drag_forced_frames_debug()
    });
    assert_eq!(forced, 1, "the snap requests exactly one repaint");
    draw(cx, &ws, (1440., 900.));
    let forced_after = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .text_drag_forced_frames_debug()
    });
    assert_eq!(forced_after, 1, "nothing repaints at rest");
    let moving = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        (e.text_drag_moving_debug(), e.text_drag_closing_debug())
    });
    assert_eq!(moving, (false, false), "the springs snapped and stopped");
    let painted = painted_glyphs_at(&ws, cx, target, (1440., 900.));
    let indices: std::collections::HashSet<_> = painted.iter().map(|(i, _)| *i).collect();
    assert_eq!(indices, expected, "no glyph is left in a spring hole");
    for (i, (_, a)) in painted.iter().enumerate() {
        for (_, b) in &painted[i + 1..] {
            if (a.top() - b.top()).abs() < px(1.) && a.left() < b.right() && b.left() < a.right() {
                panic!("painted glyph boxes overlap after the hold: {a:?} {b:?}");
            }
        }
    }
    crate::design::motion::set_test_level(None);
}

#[gpui::test]
fn text_drag_mid_word_gap_keeps_target_glyphs_visible(cx: &mut TestAppContext) {
    for level in [
        crate::design::motion::Level::Off,
        crate::design::motion::Level::Gentle,
        crate::design::motion::Level::Playful,
    ] {
        crate::design::motion::set_test_level(Some(level));
        let (ws, cx) = open_with_text(
            cx,
            "# N\n\nWhat makes a room when the city is kind.\n\nNobody is born seeing better than anybody else. Seeing is a set of habits: measuring one thing against another, looking at the gap instead of the object. Habits are learned.\n\nSomebody else.\n",
        );
        draw(cx, &ws, (1440., 900.));
        let blocks = text_blocks(&ws, cx);
        let (target, _) = blocks[1];
        let (source, _) = blocks[2];
        let before = painted_glyphs_at(&ws, cx, target, (1440., 900.));
        select_text(&ws, cx, source, 0, 8);
        draw(cx, &ws, (1440., 900.));
        let press = caret_point(&ws, cx, source, 3) + point(px(2.), px(6.));
        let pointer = caret_point(&ws, cx, target, 90) + point(px(4.), px(6.));
        cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
        cx.simulate_mouse_move(
            pointer,
            Some(gpui::MouseButton::Left),
            gpui::Modifiers::none(),
        );
        draw(cx, &ws, (1440., 900.));
        // The 470 ms deadline is driven by the test executor clock; no sleep.
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(520));
        cx.run_until_parked();
        let (_, _, _, _, _, gaps, _) = drag_frame(&ws, cx).expect("a frame");
        assert!(!gaps.is_empty(), "the gap is shown at {level:?}");
        let target_pos = ws
            .read_with(cx, |w, cx| {
                w.editor
                    .as_ref()
                    .expect("the note")
                    .read(cx)
                    .text_drag_target_debug()
            })
            .unwrap_or_else(|| panic!("a target at {level:?}"));
        let text = body_text(&ws, cx, target);
        assert!(
            target_pos.offset == 0
                || text[..target_pos.offset]
                    .chars()
                    .next_back()
                    .is_some_and(char::is_whitespace),
            "the drop is a word edge at {level:?}: {target_pos:?}"
        );
        // A settled frame may reuse cached glyph layers; force one full
        // repaint before asking the paint probe for every visible glyph.
        ws.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        let painted = painted_glyphs_at(&ws, cx, target, (1440., 900.));
        for (index, _) in &before {
            assert!(
                painted.iter().any(|(i, _)| i == index),
                "glyph {index} vanished behind the held gap at {level:?}"
            );
        }
        for (index, rect) in &painted {
            if *index >= target_pos.offset {
                assert!(
                    !gaps.iter().any(|g| g.contains(&rect.center())),
                    "the thin gap covers glyph {index} at {level:?}: {rect:?} in {gaps:?}"
                );
            }
        }
    }
    crate::design::motion::set_test_level(None);
}

#[gpui::test]
fn text_drag_hits_the_painted_paragraph_after_a_gap_opens(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Playful));
    // Pin the springs at their settled age: the executor clock is real time
    // and a busy full-suite run can leave the gap mid-flight.
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(520)));
    let (ws, cx) = open_with_text(
        cx,
        "# N\n\none two three four five\n\nI could not draw a bicycle today.\n\nNobody is born seeing better than anybody else. Seeing is a set of habits: measuring one thing against another, looking at the gap instead of the object. Habits are learned. Edwards built a whole course on this.\n\nI am going to start here with a simplest sentence and keep going for a while so this row wraps too.\n",
    );
    draw(cx, &ws, (1440., 900.));
    let blocks = text_blocks(&ws, cx);
    let (source, _) = blocks[2];
    let (target, _) = blocks[3];
    select_text(&ws, cx, source, 0, 6);
    draw(cx, &ws, (1440., 900.));
    let press = caret_point(&ws, cx, source, 3) + point(px(2.), px(6.));
    let source_text = body_text(&ws, cx, source);
    let source_paint = painted_glyphs_at(&ws, cx, source, (1440., 900.));
    let source_glyph = source_text
        .find("habits")
        .expect("a word in the source block");
    let source_at = source_paint
        .iter()
        .find(|(index, _)| *index == source_glyph + 2)
        .map(|(_, r)| r.origin + point(px(2.), px(6.)))
        .expect("a painted source glyph");
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        source_at,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1440., 900.));

    // The gap in the source block shifts the last block down; its painted
    // row is now below the stale cache bounds.
    let target_paint = painted_glyphs_at(&ws, cx, target, (1440., 900.));
    let first = target_paint
        .iter()
        .min_by_key(|(_, r)| (r.top(), r.left()))
        .map(|(_, r)| r.origin + point(px(2.), px(6.)))
        .expect("a painted glyph in the last block");
    cx.simulate_mouse_move(
        first,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1440., 900.));
    let (_, _, frame_block, _, _, gaps, _) = drag_frame(&ws, cx).expect("a frame");
    assert_eq!(
        frame_block, target,
        "the painted last block answers, not {source:?}"
    );
    let target_pos = ws
        .read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_drag_target_debug()
        })
        .expect("a drop target");
    assert_eq!(target_pos.block, target);
    let row = painted_rows(&ws, cx, target)
        .into_iter()
        .find(|(_, _, top)| gaps.iter().any(|g| (g.top() - *top).abs() <= px(1.)))
        .expect("the gap opens on a painted row of the last block");
    assert!(row.0 <= target_pos.offset && target_pos.offset <= row.1);
    cx.simulate_mouse_up(first, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    assert!(
        body_text(&ws, cx, target).starts_with("Nobody "),
        "the run lands at the start of the last block: {:?}",
        body_text(&ws, cx, target)
    );
    crate::design::motion::freeze(None);
    crate::design::motion::set_test_level(None);
}

const QA71_TALENT: &str = "When an adult says \"I can't draw\", they are reporting a rumour they heard about themselves at the age of nine. Somebody in the class could do horses. Everybody else concluded that drawing was a thing you either had or did not have, and went off to be good at something else.\n\nNobody is born seeing better than anybody else. Seeing, in the sense that matters for drawing, is a set of habits: measuring one thing against another, looking at the gap instead of the object, believing your eye over your idea. Habits are learned. [[Edwards — Drawing on the Right Side of the Brain|Edwards]] built a whole course on this and the before-and-after portraits in her book are the best argument I know.\n\nI am my own small experiment. On 1 September I could not draw a mug. Twelve weeks on I can draw a mug, a hand on a bad day, and most of a bicycle. Nothing about my eyes changed. I just looked for longer. The record is in [[Learning to draw at thirty-four]].\n\nCan anyone really learn to draw, or only the people who already see?\n\nI think anyone. But I notice I am arguing against [[Some people just see better|my own note about Ines]], and I have not worked out which of us is right.\n";
/// A shorter version of QA 73's note: the native test text system wraps wider
/// than the web build, so these rows put P3/P4/P5 at QA's y 531/640/687.
const QA73_TALENT: &str = "When an adult says \"I can't draw\", they are reporting a rumour they heard about themselves at the age of nine.\n\nNobody is born seeing better than anybody else. Seeing is a set of habits: measuring one thing against another, looking at the gap instead of the object, believing your eye over your idea. Habits are learned. Edwards built a course on this and the before-and-after portraits in her book are the best argument I know.\n\nI could not draw a mug. Twelve weeks on I can draw a mug and most of a bicycle. I just looked for longer. The record is here.\n\nCan anyone really learn to draw?\n\nI think anyone, but I notice I am arguing with myself and have not worked out which of us is right.\n";
#[gpui::test]
fn qa73_drop_at_350_687_without_a_draw_lands_in_p5(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_text(cx, QA73_TALENT);
    // QA loads at the browser's default size, then sets 1440x900 after load.
    draw(cx, &ws, (1200., 800.));
    draw(cx, &ws, (1440., 900.));
    let blocks = text_blocks(&ws, cx);
    let (source, _) = blocks[1];
    let (p5, _) = blocks[4];
    let text = body_text(&ws, cx, source);
    let run = text.find("built").expect("the word built");
    select_text(&ws, cx, source, run, run + 5);
    draw(cx, &ws, (1440., 900.));
    let press = caret_point(&ws, cx, source, run + 2) + point(px(2.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        point(px(600.), px(560.)),
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    // No draw between the events: the cached rows still hold the first gap.
    let pointer = point(px(350.), px(687.));
    cx.simulate_mouse_move(
        pointer,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    let target = ws
        .read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_drag_target_debug()
        })
        .expect("a held target");
    assert_eq!(target.block, p5, "QA's (350, 687) is P5 in the held layout");
    cx.simulate_mouse_up(pointer, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    assert!(
        body_text(&ws, cx, p5).starts_with("built "),
        "the run lands at P5's start: {:?}",
        body_text(&ws, cx, p5)
    );
    crate::design::motion::set_test_level(None);
}

#[gpui::test]
fn qa73_drop_at_905_640_without_a_draw_lands_in_p4(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_text(cx, QA73_TALENT);
    draw(cx, &ws, (1200., 800.));
    draw(cx, &ws, (1440., 900.));
    let blocks = text_blocks(&ws, cx);
    let (source, _) = blocks[1];
    let (p4, _) = blocks[3];
    let text = body_text(&ws, cx, source);
    let run = text.find("built").expect("the word built");
    select_text(&ws, cx, source, run, run + 5);
    draw(cx, &ws, (1440., 900.));
    let press = caret_point(&ws, cx, source, run + 2) + point(px(2.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        point(px(700.), px(560.)),
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    // No draw between the events: the cached rows still hold the first gap.
    let pointer = point(px(905.), px(640.));
    cx.simulate_mouse_move(
        pointer,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    let target = ws
        .read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_drag_target_debug()
        })
        .expect("a held target");
    assert_eq!(target.block, p4, "QA's (905, 640) is P4 in the held layout");
    cx.simulate_mouse_up(pointer, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    assert!(
        body_text(&ws, cx, p4).ends_with(" built"),
        "the run lands at P4's end: {:?}",
        body_text(&ws, cx, p4)
    );
    crate::design::motion::set_test_level(None);
}

#[gpui::test]
fn qa73_held_gap_and_hit_test_share_one_origin(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Playful));
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(520)));
    let (ws, cx) = open_with_text(cx, QA73_TALENT);
    draw(cx, &ws, (1200., 800.));
    draw(cx, &ws, (1440., 900.));
    let blocks = text_blocks(&ws, cx);
    let (source, _) = blocks[1];
    let text = body_text(&ws, cx, source);
    let run = text.find("built").expect("the word built");
    select_text(&ws, cx, source, run, run + 5);
    draw(cx, &ws, (1440., 900.));
    let press = caret_point(&ws, cx, source, run + 2) + point(px(2.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    // QA's four held frames, in order, after its post-load resize.
    for pointer in [
        point(px(400.), px(531.)),
        point(px(560.), px(531.)),
        point(px(900.), px(561.)),
        point(px(600.), px(688.)),
    ] {
        cx.simulate_mouse_move(
            pointer,
            Some(gpui::MouseButton::Left),
            gpui::Modifiers::none(),
        );
        draw(cx, &ws, (1440., 900.));
        // The frozen clock settles the springs without depending on the
        // executor's wall clock under a parallel suite.
        let (frame_pointer, _, frame_block, _, _, gaps, _) =
            drag_frame(&ws, cx).unwrap_or_else(|| panic!("a held frame at {pointer:?}"));
        assert_eq!(frame_pointer, pointer);
        let hit = ws
            .read_with(cx, |w, cx| {
                w.editor
                    .as_ref()
                    .expect("the note")
                    .read(cx)
                    .text_drag_hit_debug(pointer)
            })
            .expect("a hit block");
        let target = ws
            .read_with(cx, |w, cx| {
                w.editor
                    .as_ref()
                    .expect("the note")
                    .read(cx)
                    .text_drag_target_debug()
            })
            .expect("a held target");
        assert_eq!(
            frame_block, hit,
            "the slot and the hit test answer the same block at {pointer:?}"
        );
        let caret = caret_point(&ws, cx, target.block, target.offset);
        let gap = gaps.first().expect("a painted gap");
        assert!(
            (gap.left() - caret.x).abs() <= px(0.5),
            "the gap's x is the caret's x at {pointer:?}: {gap:?} {caret:?}"
        );
        assert!(
            (gap.top() - caret.y).abs() <= px(0.5),
            "the gap's y is the caret's y at {pointer:?}: {gap:?} {caret:?}"
        );
    }
    crate::design::motion::freeze(None);
    crate::design::motion::set_test_level(None);
}

#[gpui::test]
fn qa71_release_at_p5_start_lands_in_p5(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_text(cx, QA71_TALENT);
    draw(cx, &ws, (1440., 1400.));
    // QA sets the viewport after load: change it again before the drag.
    draw(cx, &ws, (1200., 800.));
    draw(cx, &ws, (1440., 1400.));
    let blocks = text_blocks(&ws, cx);
    let (source, _) = blocks[1];
    let (p5, _) = blocks[4];
    let text = body_text(&ws, cx, source);
    let run = text.find("built").expect("the whole word built");
    select_text(&ws, cx, source, run, run + 5);
    draw(cx, &ws, (1440., 1400.));
    let press = caret_point(&ws, cx, source, run + 2) + point(px(2.), px(6.));
    // QA's (350, 687) is the start of P5 in its 1440 layout; this worktree
    // lays the note out a few rows differently, so take it from painted text.
    let pointer = caret_point(&ws, cx, p5, 0) + point(px(0.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        pointer,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1440., 1400.));
    let target = ws
        .read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_drag_target_debug()
        })
        .expect("a held target");
    assert_eq!(
        target.block, p5,
        "the gap and the target are in paragraph 5"
    );
    cx.simulate_mouse_up(pointer, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1440., 1400.));
    assert!(
        body_text(&ws, cx, p5).starts_with("built "),
        "the drop lands at the start of paragraph 5: {:?}",
        body_text(&ws, cx, p5)
    );
    crate::design::motion::set_test_level(None);
}

#[gpui::test]
fn text_drag_gap_and_drop_share_one_word_edge(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Playful));
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(520)));
    let (ws, cx) = open_with_text(
        cx,
        "# N\n\nNobody is born seeing better than anybody else. Seeing is a set of habits: measuring one thing against another, looking at the gap instead of the object.\n\nSomebody else.\n",
    );
    draw(cx, &ws, (1440., 900.));
    let blocks = text_blocks(&ws, cx);
    let (target, _) = blocks[0];
    let (source, _) = blocks[1];
    let text = body_text(&ws, cx, target);
    let before = painted_glyphs_at(&ws, cx, target, (1440., 900.));
    let word = text.find("measuring").expect("the word under the pointer");
    let inside = word + 3;
    let glyph = before
        .iter()
        .find(|(index, _)| *index == inside)
        .map(|(_, r)| *r)
        .expect("a painted glyph inside the word");
    let pointer = glyph.origin + point(px(2.), px(6.));
    let start = text[..inside].rfind(' ').map_or(0, |i| i + 1);
    let end = text[inside..].find(' ').map_or(text.len(), |i| inside + i);

    select_text(&ws, cx, source, 0, 8);
    draw(cx, &ws, (1440., 900.));
    let press = caret_point(&ws, cx, source, 3) + point(px(2.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        pointer,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1440., 900.));
    // The frozen clock lands the springs on this frame.
    draw(cx, &ws, (1440., 900.));

    let (_, _, frame_block, _, _, gaps, _) = drag_frame(&ws, cx).expect("a frame");
    assert_eq!(frame_block, target, "the pointer's block answers");
    let target_pos = ws
        .read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_drag_target_debug()
        })
        .expect("a drop target");
    assert_eq!(target_pos.block, target);
    assert!(
        target_pos.offset == start || target_pos.offset == end,
        "the drop is the word edge around {inside}, not inside the word: {target_pos:?}, {start}..{end}"
    );
    let edge_glyph = if target_pos.offset == start {
        start
    } else {
        end + 1
    };
    // The stable layout before the gap: the moved words are pushed right by
    // the gap's width, so their new x is not the slot's x.
    let edge_x = before
        .iter()
        .find(|(index, _)| *index == edge_glyph)
        .map(|(_, r)| r.left())
        .expect("the painted word edge");
    assert!(
        gaps.iter().any(|g| (g.left() - edge_x).abs() <= px(1.)),
        "the gap opens at the dropped word edge: {gaps:?}, x {edge_x:?}"
    );
    let painted = painted_glyphs_at(&ws, cx, target, (1440., 900.));
    for (index, _) in &before {
        assert!(
            painted.iter().any(|(i, _)| i == index),
            "the held gap hid painted glyph {index}"
        );
    }

    let expected = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        let mut core = e.core.clone();
        core.move_range(
            (
                crate::editor::core::Pos::new(source, 0),
                crate::editor::core::Pos::new(source, 8),
            ),
            target_pos,
        )
        .expect("the move");
        core.text_of(target)
            .map(|t| t.text.clone())
            .unwrap_or_default()
    });
    cx.simulate_mouse_up(pointer, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        body_text(&ws, cx, target),
        expected,
        "the drop lands in the gap"
    );
    crate::design::motion::freeze(None);
    crate::design::motion::set_test_level(None);
}

/// A neighbour writes the look between the painted word under the pointer and
/// the drop that answers it. The drop must still be the edge of that word and
/// the gap must still open at it.
#[gpui::test]
fn text_drag_mid_word_edge_is_isolated_from_a_neighbouring_thread(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Playful));
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(520)));
    let (ws, cx) = open_with_text(
        cx,
        "# N\n\nNobody is born seeing better than anybody else. Seeing is a set of habits: measuring one thing against another, looking at the gap instead of the object.\n\nSomebody else.\n",
    );
    draw(cx, &ws, (1440., 900.));
    let blocks = text_blocks(&ws, cx);
    let (target, _) = blocks[0];
    let (source, _) = blocks[1];
    let text = body_text(&ws, cx, target);
    let before = painted_glyphs_at(&ws, cx, target, (1440., 900.));
    let word = text.find("measuring").expect("the word under the pointer");
    let inside = word + 3;
    let glyph = before
        .iter()
        .find(|(index, _)| *index == inside)
        .map(|(_, r)| *r)
        .expect("a painted glyph inside the word");
    let pointer = glyph.origin + point(px(2.), px(6.));
    let start = text[..inside].rfind(' ').map_or(0, |i| i + 1);
    let end = text[inside..].find(' ').map_or(text.len(), |i| inside + i);
    std::thread::spawn(|| crate::themes::set_doc_size("large"))
        .join()
        .expect("the neighbouring thread changes the size");

    select_text(&ws, cx, source, 0, 8);
    draw(cx, &ws, (1440., 900.));
    let press = caret_point(&ws, cx, source, 3) + point(px(2.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        pointer,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1440., 900.));
    draw(cx, &ws, (1440., 900.));
    let (_, _, frame_block, _, _, gaps, _) = drag_frame(&ws, cx).expect("a frame");
    assert_eq!(frame_block, target, "the pointer's block answers");
    let target_pos = ws
        .read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_drag_target_debug()
        })
        .expect("a drop target");
    assert!(
        target_pos.offset == start || target_pos.offset == end,
        "the drop is the word edge around {inside}, not inside the word: {target_pos:?}, {start}..{end}"
    );
    let edge_glyph = if target_pos.offset == start {
        start
    } else {
        end + 1
    };
    let edge_x = before
        .iter()
        .find(|(index, _)| *index == edge_glyph)
        .map(|(_, r)| r.left())
        .expect("the painted word edge");
    assert!(
        gaps.iter().any(|g| (g.left() - edge_x).abs() <= px(1.)),
        "the gap opens at the dropped word edge: {gaps:?}, x {edge_x:?}"
    );
    crate::design::motion::freeze(None);
    crate::design::motion::set_test_level(None);
}

#[gpui::test]
#[gpui::test]
fn text_drag_carry_takes_the_would_be_wrap(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Playful));
    crate::design::motion::set_reflow_for_test(true);
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(520)));
    let note = "# N\n\nNobody is born seeing better than anybody else. Seeing is a set of habits: measuring one thing against another, looking at the gap instead of the object. Habits are learned. Edwards built a whole course on this.\n\nWhat makes a room when the city is kind. The argument is not about buildings but about who gets to stay; a whole course on this idea has been built over the last decade, and the notes are still worth reading today.\n";
    let (ws, cx) = open_with_text(cx, note);
    draw(cx, &ws, (1440., 900.));
    let blocks = text_blocks(&ws, cx);
    let (source, _) = blocks[0];
    let (target, _) = blocks[1];
    let source_text = body_text(&ws, cx, source);
    let start = source_text.find("Seeing is a set").expect("the run");
    let end = source_text
        .find(" instead of the object")
        .expect("the run end");
    let run = source_text[start..end].to_owned();
    select_text(&ws, cx, source, start, end);
    draw(cx, &ws, (1440., 900.));
    // Press at the run's left edge: a press inside it now keeps that point
    // under the pointer, so the drop slot is not the carry's origin.
    let press = caret_point(&ws, cx, source, start) + point(px(0.), px(6.));
    let target_text = body_text(&ws, cx, target);
    let slot = target_text.find(" who gets to stay").expect("the slot") + 1;
    let pointer = caret_point(&ws, cx, target, slot) + point(px(0.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        pointer,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1440., 900.));
    // Frozen clock: the would-be rows are settled on this frame.

    let carried = carried_word_rects(cx);
    let starts = word_starts(&run);
    assert_eq!(carried.len(), starts.len(), "one div per run word");
    let (carry_origin, gap_origin, _, words) = carry_info(&ws, cx);
    assert_eq!(words, carried.len(), "the frame holds the painted words");
    let translation = gap_origin - carry_origin;

    let (_, _, _, _, _, held_gaps, _) = drag_frame(&ws, cx).expect("the held frame");

    cx.simulate_mouse_up(pointer, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    let dropped = body_text(&ws, cx, target);
    let run_at = dropped.find(&run).expect("the run lands in the target");
    let painted = painted_glyphs_at(&ws, cx, target, (1440., 900.));
    let dy = carried[0].origin.y + translation.y
        - painted
            .iter()
            .find(|(i, _)| *i == run_at + starts[0])
            .map(|(_, b)| b.origin.y)
            .expect("the first dropped glyph");
    for (i, start) in starts.iter().enumerate() {
        let glyph = painted
            .iter()
            .find(|(index, _)| *index == run_at + start)
            .map(|(_, b)| *b)
            .unwrap_or_else(|| panic!("painted word {i} after the drop"));
        let held = carried[i].origin + translation;
        assert!(
            (held.x - glyph.origin.x).abs() <= px(0.5),
            "carried word {i} is not where the drop puts it: {held:?} vs {glyph:?}"
        );
        assert!(
            (held.y - dy - glyph.origin.y).abs() <= px(0.5),
            "carried word {i} sits on the wrong row: {held:?} vs {glyph:?}"
        );
    }
    let mut dropped_rows: Vec<(gpui::Pixels, gpui::Pixels, gpui::Pixels)> = Vec::new();
    for (_, b) in painted
        .iter()
        .filter(|(i, _)| (run_at..run_at + run.len()).contains(i))
    {
        match dropped_rows
            .iter_mut()
            .find(|(y, _, _)| (*y - b.origin.y).abs() < px(6.))
        {
            Some((_, lo, hi)) => {
                *lo = px(f32::from(*lo).min(f32::from(b.left())));
                *hi = px(f32::from(*hi).max(f32::from(b.right())));
            }
            None => dropped_rows.push((b.origin.y, b.left(), b.right())),
        }
    }
    // `painted_glyphs_at` returns a hash map; put the rows back in paint order.
    dropped_rows.sort_by(|a, b| f32::from(a.0).total_cmp(&f32::from(b.0)));
    assert_eq!(
        held_gaps.len(),
        dropped_rows.len(),
        "one gap per dropped row"
    );
    for (gap, (_, lo, _)) in held_gaps.iter().zip(&dropped_rows) {
        assert!(
            (gap.left() - *lo).abs() <= px(0.5),
            "the opening starts on the run's row: {gap:?} vs {lo:?}"
        );
    }
    crate::design::motion::freeze(None);
    crate::design::motion::set_test_level(None);
    crate::design::motion::set_reflow_for_test(false);
}

/// Same-block drag, slot with room after it: the carried words are painted
/// at the opening's own place (on the slot's row, right of the slot word),
/// and the paragraph tail follows the carried last word. A pointer anchor
/// put the run `grab_in_word` left of the slot and the tail could not follow.
/// Same-block drag at a row-end slot: the opening starts after the row's last
/// glyph (`position_for` would move it to the next row's start), and the
/// carried run takes the same rows the drop will.
#[gpui::test]
#[gpui::test]
#[gpui::test]
fn text_drag_carry_glides_on_a_slot_change_and_snaps_at_off(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Playful));
    crate::design::motion::set_reflow_for_test(true);
    let note = "# N\n\nNobody is born seeing better than anybody else. Seeing is a set of habits: measuring one thing against another, looking at the gap instead of the object. Habits are learned.\n\nWhat makes a room when the city is kind. The argument is not about buildings but about who gets to stay; a whole course on this idea has been built over the last decade.\n";
    let (ws, cx) = open_with_text(cx, note);
    draw(cx, &ws, (1440., 900.));
    let (source, _) = text_blocks(&ws, cx)[0];
    let (target, _) = text_blocks(&ws, cx)[1];
    let text = body_text(&ws, cx, source);
    let (start, end) = (
        text.find("Seeing is a set").expect("the run"),
        text.find(" instead of the object").expect("the run end"),
    );
    select_text(&ws, cx, source, start, end);
    draw(cx, &ws, (1440., 900.));
    let press = caret_point(&ws, cx, source, start + 3) + point(px(2.), px(6.));
    let target_text = body_text(&ws, cx, target);
    let a = target_text.find("buildings").expect("slot A") + 1;
    let b = target_text.find(" has been built").expect("slot B") + 1;
    let at_a = caret_point(&ws, cx, target, a) + point(px(4.), px(18.));
    let at_b = caret_point(&ws, cx, target, b) + point(px(0.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(at_a, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(520));
    cx.run_until_parked();
    ws.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    let old = carried_word_rects(cx);
    let calls = carry_info(&ws, cx).2;
    let nudged = at_a + point(px(0.4), px(0.));
    cx.simulate_mouse_move(
        nudged,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1440., 900.));
    let same_slot = carried_word_rects(cx);
    assert_eq!(
        carry_info(&ws, cx).2,
        calls,
        "a pointer move inside the slot never shapes again"
    );
    assert_eq!(same_slot.len(), old.len());
    for (before, after) in old.iter().zip(&same_slot) {
        assert!(
            (after.origin.x - before.origin.x).abs() <= px(0.01),
            "a sub-pixel nudge neither shapes nor moves the run: {before:?} to {after:?}"
        );
    }

    crate::design::motion::freeze(Some(std::time::Duration::from_millis(60)));
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Playful));
    crate::design::motion::set_reflow_for_test(true);
    cx.simulate_mouse_move(at_b, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    // reflow_anim ignores a same-frame age; give the leg one real frame before
    // reading the frozen 60 ms position.
    std::thread::sleep(std::time::Duration::from_millis(3));
    draw(cx, &ws, (1440., 900.));
    let mid = carried_word_rects(cx);
    crate::design::motion::freeze(None);
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(520));
    cx.run_until_parked();
    ws.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    let settled = carried_word_rects(cx);
    let gliding = mid.iter().zip(&settled).zip(&old).any(|((m, s), o)| {
        (m.origin.x - s.origin.x).abs() > px(1.) && (m.origin.x - o.origin.x).abs() > px(1.)
    });
    assert!(
        gliding,
        "the words are between the old and new shape mid-glide"
    );
    for ((m, s), o) in mid.iter().zip(&settled).zip(&old) {
        let lo = o.origin.x.min(s.origin.x) - px(1.);
        let hi = o.origin.x.max(s.origin.x) + px(1.);
        assert!(
            m.origin.x >= lo && m.origin.x <= hi,
            "no overshoot on a text glide: {m:?} between {o:?} and {s:?}"
        );
    }
    crate::design::motion::set_test_level(None);
    crate::design::motion::set_reflow_for_test(false);
}

#[gpui::test]
fn text_drag_carry_snaps_at_off(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let note = "# N\n\nNobody is born seeing better than anybody else. Seeing is a set of habits: measuring one thing against another, looking at the gap instead of the object.\n\nWhat makes a room when the city is kind. The argument is not about buildings but about who gets to stay; a whole course on this idea has been built over the last decade.\n";
    let (ws, cx) = open_with_text(cx, note);
    draw(cx, &ws, (1440., 900.));
    let (source, _) = text_blocks(&ws, cx)[0];
    let (target, _) = text_blocks(&ws, cx)[1];
    let text = body_text(&ws, cx, source);
    let (start, end) = (
        text.find("Seeing is a set").expect("the run"),
        text.find(" instead of the object").expect("the run end"),
    );
    select_text(&ws, cx, source, start, end);
    draw(cx, &ws, (1440., 900.));
    let press = caret_point(&ws, cx, source, start + 3) + point(px(2.), px(6.));
    let target_text = body_text(&ws, cx, target);
    let at_a = caret_point(
        &ws,
        cx,
        target,
        target_text.find(" who gets").expect("slot") + 1,
    ) + point(px(0.), px(6.));
    let at_b = caret_point(
        &ws,
        cx,
        target,
        target_text.find(" has been built").expect("slot") + 1,
    ) + point(px(0.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(at_a, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    cx.simulate_mouse_move(at_b, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    let (_, _, _, words) = carry_info(&ws, cx);
    let snapped = carried_word_rects(cx);
    assert_eq!(snapped.len(), words, "the shape is painted at once at Off");
    crate::design::motion::set_test_level(None);
}

#[gpui::test]
fn text_drag_horizontal_move_does_not_scroll(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Playful));
    let (ws, cx) = open_with_text(
        cx,
        "# N\n\nfirst paragraph one two three four five\n\nsecond paragraph six seven eight nine ten\n",
    );
    draw(cx, &ws, (1200., 800.));
    let blocks = text_blocks(&ws, cx);
    let (a, _) = blocks[0];
    let (b, _) = blocks[1];
    select_text(&ws, cx, a, 4, 13);
    draw(cx, &ws, (1200., 800.));
    let press = caret_point(&ws, cx, a, 6) + point(px(2.), px(6.));
    let row = caret_point(&ws, cx, b, 0);
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    let before = scroll_top(&ws, cx);
    for i in 0..16 {
        let x = row.x + px(i as f32 * 12.);
        let target = point(x, row.y + px(6.));
        cx.simulate_mouse_move(
            target,
            Some(gpui::MouseButton::Left),
            gpui::Modifiers::none(),
        );
        draw(cx, &ws, (1200., 800.));
        assert_eq!(
            scroll_top(&ws, cx),
            before,
            "a horizontal move never scrolls"
        );
    }
}

#[gpui::test]
fn text_drag_phone_glyphs_stay_in_the_column(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Playful));
    let (ws, cx) = open_with_text(
        cx,
        "# N\n\nfirst paragraph one two three four five six seven eight nine ten\n\nsecond paragraph eleven twelve thirteen fourteen fifteen sixteen\n",
    );
    draw(cx, &ws, (390., 844.));
    let blocks = text_blocks(&ws, cx);
    let (a, _) = blocks[0];
    let (b, b_len) = blocks[1];
    select_text(&ws, cx, a, 4, 13);
    draw(cx, &ws, (390., 844.));
    let press = caret_point(&ws, cx, a, 6) + point(px(2.), px(6.));
    let target = caret_point(&ws, cx, b, b_len.saturating_sub(3)) + point(px(2.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        target,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (390., 844.));
    let (_, _, block, _, _, gaps, _) = drag_frame(&ws, cx).expect("a frame");
    assert_eq!(block, b);
    let b = block_bounds(&ws, cx, block);
    for g in &gaps {
        assert!(
            g.left() >= b.left() - px(1.) && g.right() <= b.right() + px(1.),
            "a gap row fits the phone column: {g:?} in {b:?}"
        );
    }
    for r in glyph_rects(&ws, cx, block) {
        assert!(
            r.left() >= b.left() - px(1.) && r.right() <= b.right() + px(1.),
            "a phone glyph stays in the column: {r:?} in {b:?}"
        );
    }
}

fn text_block(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> (delu_doc::model::BlockId, usize) {
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note is open").read(cx);
        let u = e
            .core
            .units()
            .into_iter()
            .find(|u| {
                u.text
                    && u.id != crate::editor::core::TITLE
                    && !matches!(
                        e.core.kind_of(u.id),
                        Some(crate::model::BlockKind::Heading { .. })
                    )
            })
            .expect("a body paragraph");
        (u.id, e.core.text_of(u.id).map_or(0, |t| t.len()))
    })
}

fn caret_point(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    block: delu_doc::model::BlockId,
    offset: usize,
) -> gpui::Point<gpui::Pixels> {
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note is open").read(cx);
        let cache = e.cache.borrow();
        let l = cache.get(&block).expect("the paragraph was laid out");
        l.position_for(offset)
    })
}

fn select_text(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    block: delu_doc::model::BlockId,
    a: usize,
    b: usize,
) {
    ws.update(cx, |w, cx| {
        if let Some(ed) = w.editor.clone() {
            ed.update(cx, |e, cx| {
                e.core.sel = crate::editor::core::Selection {
                    anchor: crate::editor::core::Pos::new(block, a),
                    head: crate::editor::core::Pos::new(block, b),
                };
                cx.notify();
            });
        }
    });
}

fn text_blocks(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> Vec<(delu_doc::model::BlockId, usize)> {
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note is open").read(cx);
        e.core
            .units()
            .into_iter()
            .filter(|u| {
                u.text
                    && u.id != crate::editor::core::TITLE
                    && !matches!(
                        e.core.kind_of(u.id),
                        Some(crate::model::BlockKind::Heading { .. })
                    )
            })
            .map(|u| (u.id, e.core.text_of(u.id).map_or(0, |t| t.len())))
            .collect()
    })
}

fn heading_block(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> Option<delu_doc::model::BlockId> {
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note is open").read(cx);
        e.core
            .units()
            .into_iter()
            .find(|u| {
                u.text
                    && matches!(
                        e.core.kind_of(u.id),
                        Some(crate::model::BlockKind::Heading { .. })
                    )
            })
            .map(|u| u.id)
    })
}

fn select_across(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    a: (delu_doc::model::BlockId, usize),
    b: (delu_doc::model::BlockId, usize),
) {
    ws.update(cx, |w, cx| {
        if let Some(ed) = w.editor.clone() {
            ed.update(cx, |e, cx| {
                e.core.sel = crate::editor::core::Selection {
                    anchor: crate::editor::core::Pos::new(a.0, a.1),
                    head: crate::editor::core::Pos::new(b.0, b.1),
                };
                cx.notify();
            });
        }
    });
}

fn body_text(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    block: delu_doc::model::BlockId,
) -> String {
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note is open").read(cx);
        e.core
            .text_of(block)
            .map_or_else(String::new, |t| t.text.clone())
    })
}

fn text_drag_active(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> bool {
    ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note is open")
            .read(cx)
            .text_drag_active()
    })
}

#[gpui::test]
fn text_drag_does_not_lift_below_the_threshold(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, "# N\n\none two three four five\n");
    draw(cx, &ws, (1200., 800.));
    let (block, _) = text_block(&ws, cx);
    select_text(&ws, cx, block, 4, 13);
    draw(cx, &ws, (1200., 800.));
    let press = caret_point(&ws, cx, block, 6) + point(px(2.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    cx.simulate_mouse_move(
        press + point(px(1.), px(0.)),
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1200., 800.));
    let phase = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .text_drag_phase_debug()
    });
    assert!(
        phase.0 != Some("moving"),
        "one point is below the lift threshold: {phase:?}"
    );
    cx.simulate_mouse_up(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    assert_eq!(body_text(&ws, cx, block), "one two three four five");
}

#[gpui::test]
fn text_drag_lifts_drops_and_undoes_as_one_step(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, "# N\n\none two three four five\n");
    draw(cx, &ws, (1200., 800.));
    let (block, len) = text_block(&ws, cx);
    select_text(&ws, cx, block, 4, 13);
    draw(cx, &ws, (1200., 800.));
    let press = caret_point(&ws, cx, block, 6) + point(px(2.), px(6.));
    let target = caret_point(&ws, cx, block, len.saturating_sub(3)) + point(px(2.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        target,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1200., 800.));
    assert!(text_drag_active(&ws, cx), "the run is lifted");
    let debug = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .text_drag_debug(target)
    });
    assert!(
        debug.1.is_some(),
        "a valid target is kept for the drop: {debug:?}"
    );
    cx.simulate_mouse_up(target, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    let moved = body_text(&ws, cx, block);
    assert_ne!(moved, "one two three four five", "the run moved: {moved:?}");
    assert!(
        moved.starts_with("one four"),
        "the source closed: {moved:?}"
    );
    assert!(moved.contains("two three"), "the run landed: {moved:?}");
    let selected = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .core
            .selected_text()
    });
    assert_eq!(selected, "two three");
    ws.update(cx, |w, cx| {
        if let Some(ed) = w.editor.clone() {
            ed.update(cx, |e, _| assert!(e.core.undo()));
        }
    });
    assert_eq!(body_text(&ws, cx, block), "one two three four five");
}

#[gpui::test]
fn text_drag_escape_cancels_without_an_edit(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, "# N\n\none two three four five\n");
    draw(cx, &ws, (1200., 800.));
    let (block, len) = text_block(&ws, cx);
    select_text(&ws, cx, block, 4, 13);
    draw(cx, &ws, (1200., 800.));
    let press = caret_point(&ws, cx, block, 6) + point(px(2.), px(6.));
    let target = caret_point(&ws, cx, block, len.saturating_sub(3)) + point(px(2.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        target,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1200., 800.));
    assert!(text_drag_active(&ws, cx));
    cx.simulate_keystrokes("escape");
    draw(cx, &ws, (1200., 800.));
    let phase = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .text_drag_phase_debug()
    });
    assert_eq!(phase.0, None, "Escape cancels at once: {phase:?}");
    assert_eq!(body_text(&ws, cx, block), "one two three four five");
}

fn text_drag_escape_settles(cx: &mut TestAppContext, level: crate::design::motion::Level) {
    crate::design::motion::set_test_level(Some(level));
    let (ws, cx) = open_with_text(cx, "# N\n\none two three four five\n");
    draw(cx, &ws, (1200., 800.));
    let (block, len) = text_block(&ws, cx);
    select_text(&ws, cx, block, 4, 13);
    draw(cx, &ws, (1200., 800.));
    let press = caret_point(&ws, cx, block, 6) + point(px(2.), px(6.));
    let target = caret_point(&ws, cx, block, len.saturating_sub(3)) + point(px(2.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        target,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1200., 800.));
    cx.simulate_keystrokes("escape");
    for _ in 0..80 {
        draw(cx, &ws, (1200., 800.));
        let phase = ws.read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_drag_phase_debug()
        });
        if phase.0.is_none() {
            assert_eq!(body_text(&ws, cx, block), "one two three four five");
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(4));
    }
    panic!("Escape did not settle at {level:?}");
}

#[gpui::test]
fn text_drag_escape_settles_at_playful(cx: &mut TestAppContext) {
    text_drag_escape_settles(cx, crate::design::motion::Level::Playful);
}

#[gpui::test]
fn text_drag_escape_settles_at_gentle(cx: &mut TestAppContext) {
    text_drag_escape_settles(cx, crate::design::motion::Level::Gentle);
}

#[gpui::test]
fn text_drag_two_line_mid_word_run_moves_exactly_and_undoes(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(
        cx,
        "# Talent is a rumour\n\nA first paragraph with a few words.\n\nSomebody else on this and the before-and-after portraits in her book are the best argument I know.\n",
    );
    draw(cx, &ws, (1200., 800.));
    let blocks = text_blocks(&ws, cx);
    let (p1, p1_len) = blocks[0];
    let (p2, _) = blocks[1];
    let before = (body_text(&ws, cx, p1), body_text(&ws, cx, p2));
    let text = before.1.clone();
    let a = text.find("se on this").expect("the run starts mid-word");
    let b = text.find("argument I kn").expect("the run ends mid-word") + "argument I kn".len();
    let run = text[a..b].to_owned();
    select_text(&ws, cx, p2, a, b);
    draw(cx, &ws, (1200., 800.));
    let press = caret_point(&ws, cx, p2, a + 2) + point(px(2.), px(6.));
    let target = caret_point(&ws, cx, p1, p1_len) + point(px(2.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        target,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1200., 800.));
    assert!(text_drag_active(&ws, cx));
    assert!(
        ws.read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_drag_carried_rows_debug()
                >= 2
        }),
        "the run spans two lines"
    );
    cx.simulate_mouse_up(target, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    let selected = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .core
            .selected_text()
    });
    assert_eq!(selected, run, "the dropped run is exactly the lifted text");
    ws.update(cx, |w, cx| {
        if let Some(ed) = w.editor.clone() {
            ed.update(cx, |e, _| assert!(e.core.undo()));
        }
    });
    assert_eq!(
        (body_text(&ws, cx, p1), body_text(&ws, cx, p2)),
        before,
        "one undo restores both paragraphs exactly"
    );
}

#[gpui::test]
fn text_drag_drops_into_a_heading_at_a_word_edge(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, "# N\n\n## A heading here\n\none two three four five\n");
    draw(cx, &ws, (1200., 800.));
    let (p1, _) = text_blocks(&ws, cx)[0];
    let heading = heading_block(&ws, cx).expect("the heading");
    select_text(&ws, cx, p1, 4, 13);
    draw(cx, &ws, (1200., 800.));
    let press = caret_point(&ws, cx, p1, 6) + point(px(2.), px(6.));
    let target = caret_point(&ws, cx, heading, 3) + point(px(2.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        target,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1200., 800.));
    let gap = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .text_drag_gap_debug()
    });
    assert_eq!(
        gap.map(|(b, _)| b),
        Some(heading),
        "the heading opens the gap"
    );
    cx.simulate_mouse_up(target, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    let text = body_text(&ws, cx, heading);
    assert!(
        text.contains(" two three") || text.starts_with("two three"),
        "the run lands on a word edge in the heading: {text:?}"
    );
}

#[gpui::test]
fn text_drag_reduced_motion_has_a_gap_and_settles_at_once(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_text(
        cx,
        "# N\n\none two three four five\n\nsix seven eight nine ten\n",
    );
    draw(cx, &ws, (1200., 800.));
    let blocks = text_blocks(&ws, cx);
    let (p1, _) = blocks[0];
    let (p2, p2_len) = blocks[1];
    select_text(&ws, cx, p1, 4, 13);
    draw(cx, &ws, (1200., 800.));
    let press = caret_point(&ws, cx, p1, 6) + point(px(2.), px(6.));
    let target = caret_point(&ws, cx, p2, p2_len.saturating_sub(3)) + point(px(2.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        target,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1200., 800.));
    assert!(text_drag_active(&ws, cx));
    assert!(
        ws.read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_drag_gap_debug()
                .is_some()
        }),
        "reduced motion still shows the gap"
    );
    cx.simulate_mouse_up(target, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    assert!(!text_drag_active(&ws, cx));
    crate::design::motion::set_test_level(None);
}

#[gpui::test]
#[gpui::test]
#[gpui::test]
#[gpui::test]
fn text_drag_springs_settle_while_the_pointer_rests(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(
        cx,
        "# N\n\none two three four five\n\nsix seven eight nine ten\n",
    );
    draw(cx, &ws, (1200., 800.));
    let blocks = text_blocks(&ws, cx);
    let (p1, _) = blocks[0];
    let (p2, p2_len) = blocks[1];
    select_text(&ws, cx, p1, 4, 13);
    draw(cx, &ws, (1200., 800.));
    let press = caret_point(&ws, cx, p1, 6) + point(px(2.), px(6.));
    let target = caret_point(&ws, cx, p2, p2_len.saturating_sub(3)) + point(px(2.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        target,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1200., 800.));
    for _ in 0..60 {
        draw(cx, &ws, (1200., 800.));
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    draw(cx, &ws, (1200., 800.));
    assert!(
        !ws.read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_drag_moving_debug()
        }),
        "the springs settle while the pointer rests"
    );
}

#[gpui::test]
fn text_drag_outside_the_column_shows_the_row_end_gap_and_drops_there(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(
        cx,
        "# N\n\none two three four five\n\nsix seven eight nine ten\n",
    );
    draw(cx, &ws, (1200., 800.));
    let blocks = text_blocks(&ws, cx);
    let (p1, _) = blocks[0];
    let (p2, p2_len) = blocks[1];
    select_text(&ws, cx, p1, 4, 13);
    draw(cx, &ws, (1200., 800.));
    let press = caret_point(&ws, cx, p1, 6) + point(px(2.), px(6.));
    let row = caret_point(&ws, cx, p2, 0);
    let target = point(
        caret_point(&ws, cx, p2, p2_len).x + px(120.),
        row.y + px(6.),
    );
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        target,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1200., 800.));
    assert!(text_drag_active(&ws, cx));
    let gap = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .text_drag_gap_debug()
    });
    let (gap_block, gap_rects) = gap.expect("the row-end gap is shown");
    assert_eq!(gap_block, p2, "the gap is in the block under the pointer");
    assert!(
        gap_rects
            .iter()
            .any(|b| target.y >= b.top() && target.y <= b.bottom()),
        "the gap is on the pointer's row: {gap_rects:?} at {target:?}"
    );
    cx.simulate_mouse_up(target, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    let p2_text = body_text(&ws, cx, p2);
    assert!(
        p2_text.ends_with("two three"),
        "the run lands at the row end the gap showed: {p2_text:?}"
    );
}

#[gpui::test]
fn text_drag_escape_after_crossing_a_block_restores_exactly(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(
        cx,
        "# N\n\none two three four five\n\nsix seven eight nine ten\n",
    );
    draw(cx, &ws, (1200., 800.));
    let blocks = text_blocks(&ws, cx);
    let (p1, _) = blocks[0];
    let (p2, p2_len) = blocks[1];
    let before = (body_text(&ws, cx, p1), body_text(&ws, cx, p2));
    select_text(&ws, cx, p1, 4, 13);
    draw(cx, &ws, (1200., 800.));
    let press = caret_point(&ws, cx, p1, 6) + point(px(2.), px(6.));
    let target = caret_point(&ws, cx, p2, p2_len.saturating_sub(3)) + point(px(2.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        target,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1200., 800.));
    assert!(text_drag_active(&ws, cx));
    cx.simulate_keystrokes("escape");
    for _ in 0..20 {
        draw(cx, &ws, (1200., 800.));
    }
    assert!(!text_drag_active(&ws, cx), "Escape ends the drag");
    assert_eq!(
        (body_text(&ws, cx, p1), body_text(&ws, cx, p2)),
        before,
        "Escape restores both paragraphs exactly"
    );
}

#[gpui::test]
#[gpui::test]
fn text_drag_release_outside_the_page_still_ends(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, "# N\n\none two three four five\n");
    draw(cx, &ws, (1200., 800.));
    let (block, len) = text_block(&ws, cx);
    select_text(&ws, cx, block, 4, 13);
    draw(cx, &ws, (1200., 800.));
    let press = caret_point(&ws, cx, block, 6) + point(px(2.), px(6.));
    let target = caret_point(&ws, cx, block, len.saturating_sub(3)) + point(px(2.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        target,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1200., 800.));
    assert!(text_drag_active(&ws, cx));
    // The pointer left the editor before the release; the window-level
    // listener, not a hitbox on the page, must end the drag.
    cx.simulate_mouse_up(
        point(px(-40.), px(-40.)),
        gpui::MouseButton::Left,
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1200., 800.));
    assert!(
        !text_drag_active(&ws, cx),
        "a release outside the page ends the drag"
    );
}

#[gpui::test]
fn text_drag_no_target_clears_the_frame(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_text(cx, "# N\n\none two three\n\nfour five six seven\n");
    draw(cx, &ws, (1200., 800.));
    let blocks = text_blocks(&ws, cx);
    let (a, _) = blocks[0];
    let (b, _) = blocks[1];
    let before = text_blocks(&ws, cx);
    select_text(&ws, cx, a, 0, 7);
    draw(cx, &ws, (1200., 800.));
    let press = caret_point(&ws, cx, a, 2) + point(px(1.), px(6.));
    let valid = caret_point(&ws, cx, b, 4);
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        valid,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1200., 800.));
    assert!(drag_frame(&ws, cx).is_some(), "a valid target has a frame");
    let outside = point(px(1300.), px(5.));
    cx.simulate_mouse_move(
        outside,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1200., 800.));
    assert!(
        drag_frame(&ws, cx).is_none(),
        "no target clears the previous frame"
    );
    cx.simulate_mouse_up(outside, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    assert_eq!(text_blocks(&ws, cx), before, "a stale frame cannot drop");
    crate::design::motion::set_test_level(None);
}

#[gpui::test]
fn text_drag_hard_break_target_still_drops(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_files(
        cx,
        &[(
            "hard.xml".to_owned(),
            "<title>Hard</title>\n<p>five six seven</p>\n<p>one two<br/>three four</p>\n"
                .to_owned(),
        )],
    );
    draw(cx, &ws, (1200., 800.));
    let blocks = text_blocks(&ws, cx);
    let (source, _) = blocks[0];
    let (target, _) = blocks[1];
    assert!(
        body_text(&ws, cx, target).contains('\n'),
        "the target block owns a hard break"
    );
    select_text(&ws, cx, source, 0, 4);
    draw(cx, &ws, (1200., 800.));
    let press = caret_point(&ws, cx, source, 1) + point(px(1.), px(6.));
    let at = caret_point(&ws, cx, target, 2) + point(px(4.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(at, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    let target_pos = ws
        .read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_drag_target_debug()
        })
        .expect("a hard-break target still has a plain-text drop point");
    assert_eq!(target_pos.block, target);
    let broken = body_text(&ws, cx, target);
    assert!(
        target_pos.offset == 0
            || target_pos.offset == broken.len()
            || broken[..target_pos.offset]
                .chars()
                .next_back()
                .is_some_and(char::is_whitespace)
            || broken[target_pos.offset..]
                .chars()
                .next()
                .is_some_and(char::is_whitespace),
        "the plain-text drop still snaps to a word edge: {target_pos:?}"
    );
    let expected = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        let mut core = e.core.clone();
        core.move_range(
            (
                crate::editor::core::Pos::new(source, 0),
                crate::editor::core::Pos::new(source, 4),
            ),
            target_pos,
        )
        .expect("the move");
        core.text_of(target)
            .map(|t| t.text.clone())
            .unwrap_or_default()
    });
    cx.simulate_mouse_up(at, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    assert_eq!(
        body_text(&ws, cx, target),
        expected,
        "the run lands in the broken paragraph"
    );
    crate::design::motion::set_test_level(None);
}

#[gpui::test]
fn text_drag_release_over_the_gap_drops(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, "# N\n\none two three four five\n");
    draw(cx, &ws, (1200., 800.));
    let (block, len) = text_block(&ws, cx);
    select_text(&ws, cx, block, 4, 13);
    draw(cx, &ws, (1200., 800.));
    let press = caret_point(&ws, cx, block, 6) + point(px(2.), px(6.));
    let target = caret_point(&ws, cx, block, len.saturating_sub(3)) + point(px(2.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        target,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1200., 800.));
    assert!(text_drag_active(&ws, cx));
    // The release lands on the carried words themselves, not on a plain
    // part of the paragraph.
    cx.simulate_mouse_up(target, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    assert!(!text_drag_active(&ws, cx), "the release dropped the run");
    let moved = body_text(&ws, cx, block);
    assert_ne!(moved, "one two three four five", "the run moved: {moved:?}");
}

#[gpui::test]
fn text_drag_lost_button_on_move_drops(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, "# N\n\none two three four five\n");
    draw(cx, &ws, (1200., 800.));
    let (block, len) = text_block(&ws, cx);
    select_text(&ws, cx, block, 4, 13);
    draw(cx, &ws, (1200., 800.));
    let press = caret_point(&ws, cx, block, 6) + point(px(2.), px(6.));
    let target = caret_point(&ws, cx, block, len.saturating_sub(3)) + point(px(2.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        target,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1200., 800.));
    assert!(text_drag_active(&ws, cx));
    // A move with no button held means the up was missed: end the drag.
    cx.simulate_mouse_move(target, None, gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    assert!(!text_drag_active(&ws, cx), "a buttonless move drops");
    assert_ne!(
        body_text(&ws, cx, block),
        "one two three four five",
        "the missed release still dropped at the last target"
    );
}

#[gpui::test]
fn text_drag_second_press_drops_a_stuck_run(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, "# N\n\none two three four five\n");
    draw(cx, &ws, (1200., 800.));
    let (block, len) = text_block(&ws, cx);
    select_text(&ws, cx, block, 4, 13);
    draw(cx, &ws, (1200., 800.));
    let press = caret_point(&ws, cx, block, 6) + point(px(2.), px(6.));
    let target = caret_point(&ws, cx, block, len.saturating_sub(3)) + point(px(2.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        target,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1200., 800.));
    assert!(text_drag_active(&ws, cx));
    // The pointerup never arrived; the next press ends the drag at its
    // current target instead of starting a second gesture.
    cx.simulate_mouse_down(target, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    assert!(!text_drag_active(&ws, cx), "the second press ends the drag");
    assert_ne!(
        body_text(&ws, cx, block),
        "one two three four five",
        "the stuck run dropped at its last target"
    );
}

#[gpui::test]
fn text_drag_window_loss_cancels(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, "# N\n\none two three four five\n");
    draw(cx, &ws, (1200., 800.));
    let (block, len) = text_block(&ws, cx);
    select_text(&ws, cx, block, 4, 13);
    draw(cx, &ws, (1200., 800.));
    let press = caret_point(&ws, cx, block, 6) + point(px(2.), px(6.));
    let target = caret_point(&ws, cx, block, len.saturating_sub(3)) + point(px(2.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        target,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1200., 800.));
    assert!(text_drag_active(&ws, cx));
    // The platform's active-status change runs on the foreground executor
    // in the real app; call the same handler it invokes. (The test platform's
    // deactivate_window does not pump that executor.)
    ws.update(cx, |w, cx| {
        if let Some(ed) = w.editor.clone() {
            ed.update(cx, |e, cx| e.abandon_text_drag(cx));
        }
    });
    draw(cx, &ws, (1200., 800.));
    assert!(!text_drag_active(&ws, cx), "window loss cancels");
    assert_eq!(body_text(&ws, cx, block), "one two three four five");
}

#[gpui::test]
#[gpui::test]
fn text_drag_opens_a_gap_in_another_paragraph(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(
        cx,
        "# N\n\none two three four five\n\nsix seven eight nine ten\n",
    );
    draw(cx, &ws, (1200., 800.));
    let blocks = text_blocks(&ws, cx);
    let (p1, _) = blocks[0];
    let (p2, p2_len) = blocks[1];
    select_text(&ws, cx, p1, 4, 13);
    draw(cx, &ws, (1200., 800.));
    let press = caret_point(&ws, cx, p1, 6) + point(px(2.), px(6.));
    let target = caret_point(&ws, cx, p2, p2_len.saturating_sub(3)) + point(px(2.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        target,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1200., 800.));
    assert!(text_drag_active(&ws, cx));
    assert!(
        ws.read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_drag_carried_debug()
        }),
        "a cross-paragraph run uses the carried text"
    );
    let (_, debug_target) = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .text_drag_debug(target)
    });
    assert_eq!(
        debug_target.map(|(b, _)| b),
        Some(p2),
        "the gap targets the paragraph under the pointer"
    );
    cx.simulate_mouse_up(target, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    let p2_text = body_text(&ws, cx, p2);
    assert!(
        p2_text.contains("two three"),
        "the run landed in the other paragraph: {p2_text:?}"
    );
    assert!(
        !p2_text.contains("  "),
        "the drop keeps prose spacing: {p2_text:?}"
    );
}

#[gpui::test]
fn text_drag_moves_a_multi_block_run_as_carried_text(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(
        cx,
        "# N\n\none two three four\n\nfive six seven eight\n\nnine ten eleven twelve\n",
    );
    draw(cx, &ws, (1200., 800.));
    let blocks = text_blocks(&ws, cx);
    let (p1, _) = blocks[0];
    let (p2, _) = blocks[1];
    let (p3, p3_len) = blocks[2];
    let before = (
        body_text(&ws, cx, p1),
        body_text(&ws, cx, p2),
        body_text(&ws, cx, p3),
    );
    select_across(&ws, cx, (p1, 4), (p2, blocks[1].1));
    draw(cx, &ws, (1200., 800.));
    let selected_before = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .core
            .selected_text()
    });
    assert_eq!(
        selected_before, "two three four\nfive six seven eight",
        "the test selected both blocks"
    );
    let press = caret_point(&ws, cx, p1, 6) + point(px(2.), px(6.));
    let target = caret_point(&ws, cx, p3, p3_len.saturating_sub(3)) + point(px(2.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        target,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1200., 800.));
    assert!(
        ws.read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_drag_carried_debug()
        }),
        "a multi-block run is carried as text"
    );
    cx.simulate_mouse_up(target, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    let after: Vec<String> = text_blocks(&ws, cx)
        .into_iter()
        .map(|(b, _)| body_text(&ws, cx, b))
        .collect();
    let joined = after.join("\n");
    assert!(
        joined.contains("two three four") && joined.contains("five six seven eight"),
        "the multi-block run is preserved: {joined:?}"
    );
    assert!(
        after.iter().any(|t| t.contains("two three four")),
        "the first carried block sits inline at the slot: {after:?}"
    );
    ws.update(cx, |w, cx| {
        if let Some(ed) = w.editor.clone() {
            ed.update(cx, |e, _| assert!(e.core.undo()));
        }
    });
    assert_eq!(
        (
            body_text(&ws, cx, p1),
            body_text(&ws, cx, p2),
            body_text(&ws, cx, p3)
        ),
        before,
        "one undo restores all three source/target blocks"
    );
}

#[gpui::test]
fn text_drag_autoscrolls_near_the_edge(cx: &mut TestAppContext) {
    let mut text = String::from("# N\n\n");
    for i in 0..80 {
        text.push_str(&format!("paragraph {i} has a few words to fill a line\n\n"));
    }
    let (ws, cx) = open_with_text(cx, &text);
    draw(cx, &ws, (800., 600.));
    let (block, _) = text_block(&ws, cx);
    select_text(&ws, cx, block, 0, 4);
    draw(cx, &ws, (800., 600.));
    let before = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .page
            .scroll_px_offset_for_scrollbar()
            .y
    });
    let press = caret_point(&ws, cx, block, 1) + point(px(2.), px(6.));
    let bottom = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        e.page.viewport_bounds().bottom() - px(10.)
    });
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        point(press.x, bottom),
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    for _ in 0..24 {
        draw(cx, &ws, (800., 600.));
    }
    let after = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .page
            .scroll_px_offset_for_scrollbar()
            .y
    });
    assert!(
        after != before,
        "the page scrolled under the pointer: {before:?} -> {after:?}"
    );
    cx.simulate_mouse_up(
        point(press.x, bottom),
        gpui::MouseButton::Left,
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (800., 600.));
}

#[gpui::test]
fn a_mouse_selection_drag_keeps_its_first_character(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, "# N\n\nroom: you pass through it.\n");
    draw(cx, &ws, (1200., 800.));
    let (block, _) = text_block(&ws, cx);
    let press = caret_point(&ws, cx, block, 0) + point(px(1.), px(6.));
    let end = caret_point(&ws, cx, block, 22) + point(px(1.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(end, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    cx.simulate_mouse_up(end, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    let selected = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .core
            .selected_text()
    });
    assert_eq!(selected, "room: you pass through");
}

#[gpui::test]
fn a_key_after_a_press_inside_a_selection_does_not_move_the_run(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, "# N\n\none two three four five\n");
    draw(cx, &ws, (1200., 800.));
    let (block, _) = text_block(&ws, cx);
    select_text(&ws, cx, block, 4, 13);
    draw(cx, &ws, (1200., 800.));
    let press = caret_point(&ws, cx, block, 6) + point(px(2.), px(6.));
    // A press inside the selection arms a move; a key before the mouse up
    // settles the click to a caret, so the shortcut cannot move the old run.
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_keystrokes("cmd-alt-down");
    draw(cx, &ws, (1200., 800.));
    assert_eq!(body_text(&ws, cx, block), "one two three four five");
    cx.simulate_mouse_up(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
}

#[gpui::test]
fn text_drag_touch_long_press_on_a_selection_moves_it(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, "# N\n\none two three four five\n");
    draw(cx, &ws, (1200., 800.));
    let (block, len) = text_block(&ws, cx);
    select_text(&ws, cx, block, 4, 13);
    draw(cx, &ws, (1200., 800.));
    let press = caret_point(&ws, cx, block, 6) + point(px(2.), px(6.));
    let target = caret_point(&ws, cx, block, len.saturating_sub(3)) + point(px(2.), px(6.));
    let arm = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .can_arm_debug(press)
    });
    // A real touch, held for the recognizer's long-press delay.
    cx.simulate_event(gpui::TouchEvent {
        id: gpui::TouchId(1),
        phase: gpui::TouchPhase::Started,
        position: press,
        predicted_position: None,
        force: None,
    });
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(600));
    cx.run_until_parked();
    draw(cx, &ws, (1200., 800.));
    let phase = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .text_drag_phase_debug()
    });
    assert!(
        text_drag_active(&ws, cx),
        "a long press on a selection lifts it: {arm:?} {phase:?}"
    );
    cx.simulate_event(gpui::TouchEvent {
        id: gpui::TouchId(1),
        phase: gpui::TouchPhase::Moved,
        position: target,
        predicted_position: None,
        force: None,
    });
    draw(cx, &ws, (1200., 800.));
    cx.simulate_event(gpui::TouchEvent {
        id: gpui::TouchId(1),
        phase: gpui::TouchPhase::Ended,
        position: target,
        predicted_position: None,
        force: None,
    });
    draw(cx, &ws, (1200., 800.));
    let moved = body_text(&ws, cx, block);
    assert_ne!(moved, "one two three four five", "the run moved: {moved:?}");
    let selected = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .core
            .selected_text()
    });
    assert_eq!(selected, "two three");
}

#[gpui::test]
#[gpui::test]
fn text_drag_touch_cancel_returns_without_an_edit(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, "# N\n\none two three four five\n");
    draw(cx, &ws, (1200., 800.));
    let (block, _) = text_block(&ws, cx);
    select_text(&ws, cx, block, 4, 13);
    draw(cx, &ws, (1200., 800.));
    let press = caret_point(&ws, cx, block, 6) + point(px(2.), px(6.));
    cx.simulate_event(gpui::TouchEvent {
        id: gpui::TouchId(2),
        phase: gpui::TouchPhase::Started,
        position: press,
        predicted_position: None,
        force: None,
    });
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(600));
    cx.run_until_parked();
    draw(cx, &ws, (1200., 800.));
    assert!(text_drag_active(&ws, cx));
    cx.simulate_event(gpui::TouchEvent {
        id: gpui::TouchId(2),
        phase: gpui::TouchPhase::Cancelled,
        position: press,
        predicted_position: None,
        force: None,
    });
    draw(cx, &ws, (1200., 800.));
    assert!(!text_drag_active(&ws, cx), "touch cancel ends the drag");
    assert_eq!(body_text(&ws, cx, block), "one two three four five");
}

#[gpui::test]
fn text_drag_touch_long_press_on_unselected_text_still_selects_a_word(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, "# N\n\none two three four five\n");
    draw(cx, &ws, (1200., 800.));
    let (block, _) = text_block(&ws, cx);
    let press = caret_point(&ws, cx, block, 5) + point(px(2.), px(6.));
    cx.simulate_event(gpui::LongPressEvent {
        phase: gpui::TouchPhase::Started,
        start_position: press,
        position: press,
    });
    draw(cx, &ws, (1200., 800.));
    assert!(
        !text_drag_active(&ws, cx),
        "unselected text gets a word selection, not a lift"
    );
    let selected = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .core
            .selected_text()
    });
    assert_eq!(selected, "two");
}
/// The owner's phone recording: a held touch carries "with Ines started as a mistake" from the
/// second paragraph, past two other paragraphs, into the last one. The run must stay one piece
/// under the finger at every slot, with motion playing as it does on the phone (not Off).
#[gpui::test]
fn phone_touch_drag_keeps_the_carried_words_under_the_finger(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Playful));
    // This test checks where the carry settles under the finger, not how long a glide took.
    // Pin the clock past the 160 ms glide: an unpaused clock, or another test's freeze, could
    // otherwise leave the words at the old slot when the assertion reads them.
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(200)));
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let note = "# Maker\n\nEvery good thing in the last year arrived in a gap I had not scheduled.\n\nThe Sunday call in a calendar. The because the ferry was late. The drawing habit survived only because I stopped trying with Ines started as a mistake to fit it into the evening.\n\nA calendar with no gaps is not a plan. It is a prediction, and a bad one.\n\nThe third place is a doorway is the city version. A slower website is the software version. What the walk is for is the personal version, and this note is the one I keep forgetting.\n\nThe hard part is that gaps look like waste from the outside. They are the only place the unplanned can land.\n";
    let (ws, cx) = open_with_text(cx, note);
    draw(cx, &ws, (390., 844.));
    let blocks = text_blocks(&ws, cx);
    let (source, _) = blocks[1];
    let (through, _) = blocks[2];
    let (last, _) = blocks[4];
    let last_text = body_text(&ws, cx, last);
    let source_text = body_text(&ws, cx, source);
    let start = source_text.find("with Ines").expect("the run");
    let end = source_text.find(" to fit it into").expect("the run end");
    let run = &source_text[start..end];
    select_text(&ws, cx, source, start, end);
    draw(cx, &ws, (390., 844.));
    // The finger rests on "started", the third word of the run.
    let press = caret_point(&ws, cx, source, start + 12) + point(px(2.), px(6.));
    let finger = press + point(px(6.), px(2.));
    cx.simulate_event(gpui::LongPressEvent {
        phase: gpui::TouchPhase::Started,
        start_position: press,
        position: finger,
    });
    assert!(text_drag_active(&ws, cx), "the long press lifts the run");
    draw(cx, &ws, (390., 844.));

    let through_text = body_text(&ws, cx, through);
    let slots = [
        (
            through,
            through_text.find("prediction").expect("a mid-row slot"),
        ),
        (last, last_text.find("waste").expect("a row slot")),
        (last, last_text.find("unplanned").expect("a later row slot")),
    ];
    let mut pointer = finger;
    for (block, byte) in slots {
        pointer = caret_point(&ws, cx, block, byte) + point(px(2.), px(6.));
        cx.simulate_event(gpui::LongPressEvent {
            phase: gpui::TouchPhase::Moved,
            start_position: press,
            position: pointer,
        });
        for _ in 0..120 {
            draw(cx, &ws, (390., 844.));
            let moving = ws.read_with(cx, |w, cx| {
                w.editor
                    .as_ref()
                    .expect("the note")
                    .read(cx)
                    .text_drag_moving_debug()
            });
            if !moving {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(4));
        }
        let words = carried_word_rects(cx);
        let (_, _, frame_block, _, _, gaps, _) = drag_frame(&ws, cx).expect("a held frame");
        let (target, hit) = ws.read_with(cx, |w, cx| {
            let e = w.editor.as_ref().expect("the note").read(cx);
            (e.text_drag_target_debug(), e.text_drag_hit_debug(pointer))
        });
        let target = target.expect("a held target");
        assert_eq!(frame_block, hit.expect("a hit block"), "the finger's block");
        let caret = caret_point(&ws, cx, target.block, target.offset);
        let gap = gaps.first().expect("a painted gap");
        assert!(
            (gap.left() - caret.x).abs() <= px(0.5),
            "the gap shares the caret's column on the phone: {gap:?} {caret:?} {pointer:?}"
        );
        let (_, shaped_gap, _, _) = carry_info(&ws, cx);
        assert!(
            (gap.top() - shaped_gap.y).abs() <= px(3.),
            "the painted gap and the carry's opening share one row: {gap:?} {shaped_gap:?} {pointer:?}"
        );
        assert_eq!(words.len(), run.split_whitespace().count());
        for pair in words.windows(2) {
            if f32::from(pair[0].top() - pair[1].top()).abs() < 1. {
                assert!(
                    pair[0].right() <= pair[1].left() + px(1.),
                    "carried words keep the space the opening gives them: {words:?}"
                );
            }
        }
        let grabbed = words[2];
        assert!(
            grabbed.left() - px(2.) <= pointer.x
                && pointer.x <= grabbed.right() + px(2.)
                && grabbed.top() - px(2.) <= pointer.y
                && pointer.y <= grabbed.bottom() + px(2.),
            "the grabbed word stays under the finger: {grabbed:?} {pointer:?}"
        );
        let top = words
            .iter()
            .map(|w| f32::from(w.top()))
            .fold(f32::INFINITY, f32::min);
        let bottom = words
            .iter()
            .map(|w| f32::from(w.bottom()))
            .fold(f32::NEG_INFINITY, f32::max);
        assert!(
            bottom - top <= 3. * 26.,
            "the carry stays one run, not words left at old slots: {words:?}"
        );
    }
    cx.simulate_event(gpui::LongPressEvent {
        phase: gpui::TouchPhase::Ended,
        start_position: press,
        position: pointer,
    });
    draw(cx, &ws, (390., 844.));
    assert!(
        body_text(&ws, cx, last).contains(run),
        "the run lands where the gap was"
    );
    assert!(
        !body_text(&ws, cx, source).contains(run),
        "the source gives up the run"
    );
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
    crate::design::motion::freeze(None);
    crate::design::motion::set_test_level(None);
}
/// Y1: on a phone, holding a finger on plain text selects the word under it and raises the
/// selection's handles and bar. The gesture is a raw touch, so GPUI's recognizer supplies the
/// press/hold, not a synthesized `LongPressEvent`.
#[gpui::test]
fn phone_long_press_on_plain_text_selects_the_word(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_text(cx, "# N\n\none two three four five\n");
    draw(cx, &ws, (390., 844.));
    let (block, _) = text_block(&ws, cx);
    let press = caret_point(&ws, cx, block, 5) + point(px(2.), px(6.));
    cx.simulate_event(gpui::TouchEvent {
        id: gpui::TouchId(3),
        phase: gpui::TouchPhase::Started,
        position: press,
        predicted_position: None,
        force: None,
    });
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(600));
    cx.run_until_parked();
    // The layer reads the geometry the editor painted, so its handles arrive one frame later.
    draw(cx, &ws, (390., 844.));
    let (selected, dragging) = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        (e.core.selected_text(), e.text_drag_active())
    });
    assert_eq!(selected, "two", "the word under the finger is selected");
    assert!(!dragging, "a press on unselected text does not carry it");
    assert!(cx.debug_bounds("hs").is_some(), "the start handle is drawn");
    assert!(cx.debug_bounds("he").is_some(), "the end handle is drawn");
    // Lifting the finger keeps the word selected (the claimed long press is not a tap).
    cx.simulate_event(gpui::TouchEvent {
        id: gpui::TouchId(3),
        phase: gpui::TouchPhase::Ended,
        position: press,
        predicted_position: None,
        force: None,
    });
    draw(cx, &ws, (390., 844.));
    assert_eq!(
        ws.read_with(cx, |w, cx| w
            .editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .core
            .selected_text()),
        "two",
        "the word stays selected after the finger lifts"
    );
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// Android extends a word selection a whole word at a time as the finger moves.
#[gpui::test]
fn phone_long_press_then_move_extends_by_words(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_text(cx, "# N\n\none two three four five\n");
    draw(cx, &ws, (390., 844.));
    let (block, _) = text_block(&ws, cx);
    let press = caret_point(&ws, cx, block, 5) + point(px(2.), px(6.));
    let far = caret_point(&ws, cx, block, 16) + point(px(2.), px(6.));
    let near = caret_point(&ws, cx, block, 10) + point(px(2.), px(6.));
    let touch = |phase, position| gpui::TouchEvent {
        id: gpui::TouchId(4),
        phase,
        position,
        predicted_position: None,
        force: None,
    };
    cx.simulate_event(touch(gpui::TouchPhase::Started, press));
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(600));
    cx.run_until_parked();
    draw(cx, &ws, (390., 844.));
    cx.simulate_event(touch(gpui::TouchPhase::Moved, far));
    draw(cx, &ws, (390., 844.));
    let selected = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .core
            .selected_text()
    });
    assert_eq!(
        selected, "two three four",
        "the finger extends by whole words"
    );
    cx.simulate_event(touch(gpui::TouchPhase::Moved, near));
    draw(cx, &ws, (390., 844.));
    let selected = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .core
            .selected_text()
    });
    assert_eq!(selected, "two three", "moving back gives a whole word back");
    cx.simulate_event(touch(gpui::TouchPhase::Ended, near));
    draw(cx, &ws, (390., 844.));
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// A raw press-and-hold at `offset` in a phone note: the word it selects and whether it carried.
fn phone_long_press_word(cx: &mut TestAppContext, note: &str, offset: usize) -> (String, bool) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_text(cx, note);
    draw(cx, &ws, (390., 844.));
    let (block, _) = text_block(&ws, cx);
    let press = caret_point(&ws, cx, block, offset) + point(px(2.), px(6.));
    cx.simulate_event(gpui::TouchEvent {
        id: gpui::TouchId(6),
        phase: gpui::TouchPhase::Started,
        position: press,
        predicted_position: None,
        force: None,
    });
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(600));
    cx.run_until_parked();
    draw(cx, &ws, (390., 844.));
    let got = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        (e.core.selected_text(), e.text_drag_active())
    });
    cx.simulate_event(gpui::TouchEvent {
        id: gpui::TouchId(6),
        phase: gpui::TouchPhase::Ended,
        position: press,
        predicted_position: None,
        force: None,
    });
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
    got
}

/// Links, checkboxes and code blocks hold text too: a long press selects a word in each, and
/// none of them opens a link, ticks the box, or starts a text drag on the phone.
#[gpui::test]
fn phone_long_press_selects_words_in_links_todos_and_code(cx: &mut TestAppContext) {
    for (kind, note) in [
        ("link", "# N\n\n[one two three](https://example.com)\n"),
        ("checkbox", "# N\n\n- [ ] one two three\n"),
        ("code", "# N\n\n```rust\none two three\n```\n"),
    ] {
        let (selected, dragging) = phone_long_press_word(cx, note, 5);
        assert_eq!(selected, "two", "{kind}: the word under the finger");
        assert!(!dragging, "{kind}: no text drag");
    }
}

/// A raw press-and-hold at the right edge of a note's title (the file has no body block, so the
/// file name is the title). The hit lands on the word's last byte.
fn phone_long_press_title_word(cx: &mut TestAppContext) -> String {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_text(cx, "alpha beta gamma delta");
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    let press = caret_point(&ws, cx, crate::editor::core::TITLE, 8) + point(px(2.), px(6.));
    cx.simulate_event(gpui::TouchEvent {
        id: gpui::TouchId(10),
        phase: gpui::TouchPhase::Started,
        position: press,
        predicted_position: None,
        force: None,
    });
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(600));
    cx.run_until_parked();
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    let selected = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .core
            .selected_text()
    });
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
    selected
}

/// B2: the last pixel of a word is still on that word, at the end of the text as anywhere else.
#[gpui::test]
fn phone_long_press_at_a_title_word_end_selects_the_word(cx: &mut TestAppContext) {
    assert_eq!(
        phone_long_press_title_word(cx),
        "Parking",
        "the word ending under the finger is selected"
    );
}

/// The same boundary inside a body paragraph selects the word to the left.
#[gpui::test]
fn phone_long_press_at_a_body_word_end_selects_the_word_to_the_left(cx: &mut TestAppContext) {
    let (selected, _) = phone_long_press_word(cx, "# Untitled\n\nalpha beta gamma delta\n", 10);
    assert_eq!(selected, "beta", "the word to the left is selected");
}

/// B2: the fresh one-line note from the phone report, with the IME still up.
#[gpui::test]
fn phone_long_press_in_a_one_line_note_with_the_keyboard_up_selects_the_word(
    cx: &mut TestAppContext,
) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    crate::delu_mobile::set_keyboard(320.);
    let (ws, cx) = open_with_text(cx, "# Untitled\n\nalpha beta gamma delta\n");
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    let (block, _) = text_block(&ws, cx);
    let press = caret_point(&ws, cx, block, 8) + point(px(2.), px(6.));
    cx.simulate_event(gpui::TouchEvent {
        id: gpui::TouchId(11),
        phase: gpui::TouchPhase::Started,
        position: press,
        predicted_position: None,
        force: None,
    });
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(600));
    cx.run_until_parked();
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    let selected = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .core
            .selected_text()
    });
    crate::delu_mobile::set_keyboard(0.);
    assert_eq!(selected, "beta", "the word under the finger is selected");
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// The same press-and-hold on a selection still lifts it, so word selection does not take over
/// the text drag that the phone already has.
#[gpui::test]
fn phone_long_press_on_a_selection_still_starts_the_drag(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_text(cx, "# N\n\none two three four five\n");
    draw(cx, &ws, (390., 844.));
    let (block, len) = text_block(&ws, cx);
    select_text(&ws, cx, block, 4, 13);
    draw(cx, &ws, (390., 844.));
    let press = caret_point(&ws, cx, block, 6) + point(px(2.), px(6.));
    let target = caret_point(&ws, cx, block, len - 3) + point(px(2.), px(6.));
    cx.simulate_event(gpui::TouchEvent {
        id: gpui::TouchId(7),
        phase: gpui::TouchPhase::Started,
        position: press,
        predicted_position: None,
        force: None,
    });
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(600));
    cx.run_until_parked();
    draw(cx, &ws, (390., 844.));
    assert!(text_drag_active(&ws, cx), "the selection lifted");
    cx.simulate_event(gpui::TouchEvent {
        id: gpui::TouchId(7),
        phase: gpui::TouchPhase::Moved,
        position: target,
        predicted_position: None,
        force: None,
    });
    draw(cx, &ws, (390., 844.));
    cx.simulate_event(gpui::TouchEvent {
        id: gpui::TouchId(7),
        phase: gpui::TouchPhase::Ended,
        position: target,
        predicted_position: None,
        force: None,
    });
    draw(cx, &ws, (390., 844.));
    assert_ne!(
        body_text(&ws, cx, block),
        "one two three four five",
        "the held run moved"
    );
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// The page scrollbar: at rest its thumb is not drawn; dragged half way down the track, the page
/// stands half way through it. Phase 1's check that the page element still feeds the same thumb
/// and lands a drag where it did (`docs/plans/note-page-element.md`).
#[gpui::test]
fn dragging_the_page_thumb_lands_the_page_where_the_thumb_goes(cx: &mut TestAppContext) {
    use crate::design::scroll::{PAD, THUMB, WINDOW_R, ends_for};
    let text: String = (0..40)
        .map(|i| {
            format!(
                "Paragraph {i}: cities keep copying the same parking quota from each other and nobody checks the numbers.\n\n"
            )
        })
        .collect();
    let (ws, cx) = open_with_text(cx, &text);
    draw(cx, &ws, (1000., 700.));
    draw(cx, &ws, (1000., 700.));
    let (view, content) = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        let (_, content, _) = e.page.estimated_scroll_metrics();
        (e.page.viewport_bounds(), content)
    });
    assert!(content > view.size.height, "the note scrolls: {content:?}");
    // At rest the bar draws nothing: the thumb fades in on hover.
    let quads = cx.update(|window, _| window.painted_quads());
    let right = f32::from(view.right());
    let lane = (right - PAD - THUMB - 1., right - PAD + 1.);
    assert!(
        !quads.iter().any(|q| {
            let (x, w) = (q.bounds.origin.x.as_f32(), q.bounds.size.width.as_f32());
            let h = q.bounds.size.height.as_f32();
            x >= lane.0 && x + w <= lane.1 && w <= THUMB + 1. && h >= 32.
        }),
        "a thumb drawn at rest in {lane:?}"
    );
    // Press the thumb at its top (f = 0), then drag to half the track's travel.
    let x = view.right() - px(PAD + THUMB / 2.);
    let top = view.top() + px(PAD);
    let track = view.size.height - px(2. * ends_for(WINDOW_R));
    let thumb = (view.size.height * (view.size.height / content))
        .max(px(32.))
        .min(track);
    let press = point(x, top + px(1.));
    cx.simulate_mouse_move(press, None, gpui::Modifiers::none());
    draw(cx, &ws, (1000., 700.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    let travel = (track - thumb).max(px(1.));
    let to = point(x, press.y + travel * 0.5);
    cx.simulate_mouse_move(to, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
    draw(cx, &ws, (1000., 700.));
    cx.simulate_mouse_up(to, gpui::MouseButton::Left, gpui::Modifiers::none());
    for _ in 0..10 {
        draw(cx, &ws, (1000., 700.));
    }
    let (offset, content, view_h) = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .page
            .estimated_scroll_metrics()
    });
    let f = f32::from(offset) / f32::from(content - view_h);
    assert!(
        (f - 0.5).abs() < 0.12,
        "the drag stopped at {f} ({offset:?} of {content:?} less {view_h:?})"
    );
}

/// No held text drag must not look up a block's page row: the lookup scans every page row, and
/// a table cell is never a row, so it ran the whole document per cell per frame on the scroll
/// path (plan §14 follow-up). Counts lookups, never times.
#[gpui::test]
fn a_table_draw_without_a_text_drag_looks_up_no_page_rows(cx: &mut TestAppContext) {
    let mut text = String::from("# N\n\n| a | b |\n|---|---|\n| c | d |\n\n");
    for i in 0..400 {
        text.push_str(&format!("paragraph {i} with a few words on the page\n\n"));
    }
    let (ws, cx) = open_with_text(cx, &text);
    draw(cx, &ws, (1200., 800.));
    assert!(
        ws.read_with(cx, |w, cx| {
            let e = w.editor.as_ref().expect("the note is open").read(cx);
            e.cache
                .borrow()
                .iter()
                .any(|(id, _)| e.core.text_of(*id).is_some_and(|t| t.text == "c"))
        }),
        "the table's cells were drawn"
    );
    let _ = crate::editor::take_row_lookups();
    draw(cx, &ws, (1200., 800.));
    draw(cx, &ws, (1200., 800.));
    let lookups = crate::editor::take_row_lookups();
    assert_eq!(
        lookups, 0,
        "with no text drag the drag paint shift must not resolve a page row"
    );
}

/// A wheel or trackpad step over the phone's chrome: GPUI's delta for a wheel down is negative
/// (the web negates the DOM's), so `dy` here is a step *down* the list.
fn wheel_at(cx: &mut VisualTestContext, (x, y): (f32, f32), dy: f32) {
    cx.simulate_event(gpui::ScrollEvent {
        position: point(px(x), px(y)),
        delta: gpui::ScrollDelta::Pixels(point(px(0.), px(dy))),
        modifiers: gpui::Modifiers::none(),
        touch_phase: gpui::TouchPhase::Moved,
        source: gpui::ScrollSource::Pointer,
    });
}

/// QA 60 F1: the phone's library shows the notes a `Folder/*` line hides, under a "Show all n" row
/// as the desktop sidebar does, and the row brings them in. The drawer over a note has it too.
#[gpui::test]
fn the_phone_library_reveals_the_notes_its_folders_hide(cx: &mut TestAppContext) {
    let (ws, cx) = open_files(
        cx,
        &[
            ("Essays/A".to_owned(), "# A\n\nOne.\n".to_owned()),
            ("Essays/B".to_owned(), "# B\n\nTwo.\n".to_owned()),
            ("Essays/C".to_owned(), "# C\n\nThree.\n".to_owned()),
            ("Essays/D".to_owned(), "# D\n\nFour.\n".to_owned()),
            (
                ".delu/folder-order".to_owned(),
                "Essays\nEssays/*\nEssays/A.md\nEssays/B.md\n".to_owned(),
            ),
        ],
    );
    // the layout has to be the phone's before the view changes
    draw(cx, &ws, (390., 844.));
    ws.update(cx, |w, cx| {
        w.show_view(View::Default, cx);
        w.mobile.drawer = false;
        w.sidebar_open = false;
        w.sidebar_auto_hidden = false;
    });
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    let essays = ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .find(|e| e.meta.folder.is_some() && e.title.eq_ignore_ascii_case("Essays"))
            .map(|e| e.id.clone())
            .expect("the folder")
    });
    let (hidden, items, rows) = ws.read_with(cx, |w, _| {
        (
            w.sidebar_model.rows.iter().position(|r| r.hidden.is_some()),
            w.mobile.library_list.as_ref().map_or(0, |l| l.item_count()),
            w.sidebar_model.rows.len(),
        )
    });
    let at = hidden.expect("the phone's rows carry the reveal row");
    assert_eq!(
        ws.read_with(cx, |w, _| w.sidebar_model.rows[at].hidden),
        Some(2)
    );
    assert_eq!(
        items,
        rows + 5,
        "the tree plus the quick rows and the label"
    );
    let name: &'static str = Box::leak(format!("tr-show-all-{essays}").into_boxed_str());
    let row = cx.debug_bounds(name).expect("the Show all row is drawn");
    for hidden_note in ["C", "D"] {
        let id = ws.read_with(cx, |w, _| {
            w.entries
                .iter()
                .find(|e| e.title == hidden_note)
                .map(|e| e.id.clone())
        });
        if let Some(id) = id {
            let drawn: &'static str = Box::leak(format!("tr-doc-{id}").into_boxed_str());
            assert!(
                cx.debug_bounds(drawn).is_none(),
                "the hidden note {hidden_note} has no row of its own"
            );
        }
    }
    cx.simulate_click(row.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    draw(cx, &ws, (390., 844.));
    ws.read_with(cx, |w, _| {
        assert!(
            w.sidebar_model.rows.iter().all(|r| r.hidden.is_none()),
            "the reveal row goes"
        );
        let names: Vec<&str> = w
            .sidebar_model
            .rows
            .iter()
            .map(|r| r.title.as_ref())
            .collect();
        assert!(
            names.contains(&"C") && names.contains(&"D"),
            "the hidden notes came in: {names:?}"
        );
    });
    let drawn = cx.debug_bounds(name);
    assert!(drawn.is_none(), "the row is gone after the reveal");
    // the drawer over a note carries the same row, for the same folder
    let note = ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .find(|e| e.title == "A")
            .map(|e| e.id.clone())
    });
    let note = note.expect("A");
    ws.update_in(cx, |w, window, cx| {
        w.open(&note, window, cx);
        w.show_all_folders.clear();
        w.mobile.drawer = true;
        cx.notify();
    });
    std::thread::sleep(std::time::Duration::from_millis(400));
    draw(cx, &ws, (390., 844.));
    let row = cx.debug_bounds(name).expect("the drawer's Show all row");
    cx.simulate_click(row.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    draw(cx, &ws, (390., 844.));
    ws.read_with(cx, |w, _| {
        assert!(
            w.sidebar_model.rows.iter().all(|r| r.hidden.is_none()),
            "the drawer's row reveals the notes too"
        );
    });
}

/// QA 60 F2: after the phone drawer's list reaches its end, a wheel back up moves it: the quick
/// rows and the label scroll in the same box, so a wheel over them is a wheel over the list.
#[gpui::test]
fn the_phone_drawer_scrolls_back_up_from_its_end(cx: &mut TestAppContext) {
    let files: Vec<(String, String)> = (0..40)
        .map(|i| (format!("Note {i}"), format!("# Note {i}\n\nx\n")))
        .collect();
    let (ws, cx) = open_files(cx, &files);
    draw(cx, &ws, (390., 844.));
    ws.update(cx, |w, cx| {
        w.mobile.drawer = true;
        cx.notify();
    });
    std::thread::sleep(std::time::Duration::from_millis(400));
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    let offset = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| {
        ws.read_with(cx, |w, _| f32::from(w.list_scroll.offset().y))
    };
    let mut last = f32::INFINITY;
    for _ in 0..40 {
        wheel_at(cx, (150., 500.), -3000.);
        draw(cx, &ws, (390., 844.));
        let y = offset(&ws, cx);
        if y == last {
            break;
        }
        last = y;
    }
    let end = offset(&ws, cx);
    let max = ws.read_with(cx, |w, _| f32::from(w.list_scroll.max_offset().y));
    assert!(
        end < -100. && (end - -max).abs() < 1.,
        "the list reached its end: {end} of {max}"
    );
    // the point QA's wheel used: over the quick rows, inside the one scroller
    wheel_at(cx, (150., 300.), 800.);
    draw(cx, &ws, (390., 844.));
    let up = offset(&ws, cx);
    assert!(
        up > end,
        "a wheel up over the drawer moves its list: {end} -> {up}"
    );
    for _ in 0..8 {
        wheel_at(cx, (150., 300.), 800.);
        draw(cx, &ws, (390., 844.));
    }
    assert_eq!(offset(&ws, cx), 0., "enough ups reach the top");
}

/// QA 60 F3: a tap lands on the row drawn under it after the phone list scrolls, and after a list
/// change puts new rows in view. The drawn row is the hit row, and the tap opens that note.
#[gpui::test]
fn phone_rows_answer_where_they_paint_after_a_scroll_or_a_change(cx: &mut TestAppContext) {
    let files: Vec<(String, String)> = (0..30)
        .map(|i| (format!("Note {i:02}"), format!("# Note {i:02}\n\nx\n")))
        .collect();
    let (ws, cx) = open_files(cx, &files);
    draw(cx, &ws, (390., 844.));
    ws.update(cx, |w, cx| {
        w.show_view(View::Default, cx);
        w.mobile.drawer = false;
        w.sidebar_open = false;
        w.sidebar_auto_hidden = false;
    });
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    // scroll the list, then take a row in view: its box is what a finger sees
    for _ in 0..3 {
        wheel_at(cx, (150., 500.), -700.);
        draw(cx, &ws, (390., 844.));
    }
    let ids: Vec<String> = ws.read_with(cx, |w, _| {
        w.sidebar_model.rows.iter().map(|r| r.id.clone()).collect()
    });
    let drawn: Vec<(&'static str, String, gpui::Bounds<gpui::Pixels>)> = ids
        .iter()
        .filter_map(|id| {
            let name: &'static str = Box::leak(format!("tr-doc-{id}").into_boxed_str());
            cx.debug_bounds(name).map(|b| (name, id.clone(), b))
        })
        .collect();
    assert!(
        drawn.len() >= 3,
        "the scrolled list draws its rows: {}",
        drawn.len()
    );
    let (name, id, b) = drawn
        .into_iter()
        // the row nearest the middle of the window: surely on screen, never one only in the overdraw
        .min_by_key(|(_, _, b)| (f32::from(b.center().y) - 500.).abs() as i32)
        .expect("a drawn row");
    let hits = cx.update(|window, _| window.debug_hit(b.center()));
    assert!(
        hits.iter().any(|h| h == name),
        "{name} does not answer at its painted centre after a scroll: {b:?} hits {hits:?}"
    );
    cx.simulate_click(b.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    draw(cx, &ws, (390., 844.));
    assert_eq!(
        ws.read_with(cx, |w, _| w.current.clone()),
        Some(id),
        "the tap opened the row drawn under it"
    );
    // a list change: the open note's row is drawn in the drawer, which scrolls to it
    std::thread::sleep(std::time::Duration::from_millis(400));
    ws.update(cx, |w, cx| {
        w.mobile.drawer = true;
        cx.notify();
    });
    std::thread::sleep(std::time::Duration::from_millis(400));
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    let cur = ws.read_with(cx, |w, _| w.current.clone().expect("a note is open"));
    let name: &'static str = Box::leak(format!("tr-doc-{cur}").into_boxed_str());
    let b = cx
        .debug_bounds(name)
        .expect("the current note's row in the drawer");
    let hits = cx.update(|window, _| window.debug_hit(b.center()));
    assert!(
        hits.iter().any(|h| h == name),
        "{name} does not answer at its painted centre in the opened drawer: {b:?} hits {hits:?}"
    );
}

/// QA 60 F8: at 390 the library footer's words ended in "155 fi…", the count cut mid-word under
/// the New note button. The library's name gives way first: the count keeps its whole width at
/// every window size, and every part of the footer sits inside it, before the buttons.
#[gpui::test]
fn the_phone_footer_keeps_the_file_count_whole_at_390(cx: &mut TestAppContext) {
    let files: Vec<(String, String)> = (0..155)
        .map(|i| {
            (
                format!("Umbrella Notes/Note {i:03}"),
                format!("# Note {i:03}\n\nx\n"),
            )
        })
        .collect();
    let (ws, cx) = open_files(cx, &files);
    draw(cx, &ws, (390., 844.));
    ws.update(cx, |w, cx| {
        w.show_view(View::Default, cx);
        w.mobile.drawer = false;
        w.sidebar_open = false;
        w.sidebar_auto_hidden = false;
    });
    let widths = |cx: &mut VisualTestContext, at: (f32, f32)| {
        draw(cx, &ws, at);
        draw(cx, &ws, at);
        (
            cx.debug_bounds("lib-foot-name").expect("the footer's name"),
            cx.debug_bounds("lib-foot-count")
                .expect("the footer's count"),
        )
    };
    let (name, count) = widths(cx, (390., 844.));
    let bar = cx.debug_bounds("lib-footer").expect("the footer");
    let folder = cx.debug_bounds("lib-folder").expect("the folder button");
    let new = cx.debug_bounds("lib-new").expect("New note");
    assert!(
        count.right() <= folder.left(),
        "the count ends before the folder button: {count:?} vs {folder:?}"
    );
    assert!(
        name.right() <= count.left() && name.right() <= folder.left(),
        "the name ends before the count and the buttons: {name:?} {count:?}"
    );
    assert!(
        new.right() <= bar.right() && folder.right() <= new.left(),
        "the footer's buttons stay inside it: {bar:?} {folder:?} {new:?}"
    );
    assert!(name.size.width > px(40.), "a real name run: {name:?}");
    // the count is the same size in a window with room to spare (a phone one class wider): it is
    // never the part cut
    let (wide_name, wide_count) = widths(cx, (560., 844.));
    assert_eq!(
        count.size.width, wide_count.size.width,
        "the count is whole at 390: {count:?} vs {wide_count:?}"
    );
    assert!(
        name.size.width < wide_name.size.width,
        "the name is what gives way: {name:?} vs {wide_name:?}"
    );
}

/// QA 60 F3, the cached-region half: a cached view replays its prepaint and paint, hitboxes included,
/// with the element offset of the frame it recorded, and a slide's offset is not in its cache key (the
/// phone bars' bug, 9e402e09). A sidebar on its way in renders inline, so at 1100 x 800 with a finger
/// its rows answer where they paint through the slide, a tap mid-slide acts on the row under it, and
/// once the slide lands the row answers at its rest place.
#[gpui::test]
fn the_touch_sidebar_answers_where_it_paints_through_its_slide(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let files: Vec<(String, String)> = (0..12)
        .map(|i| (format!("Note {i}"), format!("# Note {i}\n\nx\n")))
        .collect();
    let (ws, cx) = open_files(cx, &files);
    ws.update(cx, |w, _| {
        w.sidebar_open = false;
        w.sidebar_auto_hidden = false;
        w.sidebar_user = false;
    });
    crate::design::motion::freeze(Some(std::time::Duration::ZERO));
    draw(cx, &ws, (1100., 800.));
    draw(cx, &ws, (1100., 800.));
    assert_eq!(
        crate::delu_mobile::metrics::current(),
        crate::delu_mobile::Layout::Docked,
        "the touch sidebar's width"
    );
    assert!(
        cx.debug_bounds("sb-settings").is_none(),
        "the sidebar starts hidden"
    );
    // the row the tap will take: a note that is not the open one
    let (id, before) = ws.read_with(cx, |w, _| {
        (
            w.entries
                .iter()
                .find(|e| Some(&e.id) != w.current.as_ref())
                .map(|e| e.id.clone())
                .expect("another note"),
            w.current.clone(),
        )
    });
    let sel: &'static str = Box::leak(format!("tr-doc-{id}").into_boxed_str());
    // open it: the first frame of the move, then a frozen moment a fifth of the way in
    ws.update_in(cx, |w, window, cx| w.toggle_sidebar_key(window, cx));
    draw(cx, &ws, (1100., 800.));
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(60)));
    draw(cx, &ws, (1100., 800.));
    let slide = crate::delu_mobile::metrics::slide();
    assert!(slide > 1., "the sidebar is on its way in: {slide}");
    assert!(
        ws.read_with(cx, |w, _| w.sidebar_progress.moving()),
        "the move is in flight"
    );
    let mid = cx
        .debug_bounds(sel)
        .expect("the row is drawn through the slide");
    assert!(
        mid.origin.x < px(0.),
        "the row is still partly off the left edge: {mid:?}"
    );
    // what is drawn is what answers: the row's visible part hits it
    let on_it = point(px(16.), mid.center().y);
    assert!(mid.contains(&on_it), "{mid:?} holds {on_it:?}");
    let hits = cx.update(|window, _| window.debug_hit(on_it));
    assert!(
        hits.iter().any(|h| h == sel),
        "{sel} answers where it paints mid-slide: {mid:?} hits {hits:?}"
    );
    // a point the row will cover once landed (its right part) is not the row yet
    let later = point(px(230.), mid.center().y);
    assert!(!mid.contains(&later), "{mid:?} does not hold {later:?} yet");
    let hits = cx.update(|window, _| window.debug_hit(later));
    assert!(
        !hits.iter().any(|h| h == sel),
        "{sel} answers at a place it does not paint mid-slide: hits {hits:?}"
    );
    // and the tap acts on the row under it, not on whatever used to be there
    cx.simulate_click(on_it, gpui::Modifiers::none());
    cx.run_until_parked();
    draw(cx, &ws, (1100., 800.));
    assert_eq!(
        ws.read_with(cx, |w, _| w.current.clone()),
        Some(id.clone()),
        "the tap opened {sel}, not the page under its old place"
    );
    assert_ne!(
        ws.read_with(cx, |w, _| w.current.clone()),
        before,
        "a different note than before the tap"
    );
    // the landing: the row at rest answers at its rest place, including the point above
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(400)));
    draw(cx, &ws, (1100., 800.));
    draw(cx, &ws, (1100., 800.));
    assert_eq!(crate::delu_mobile::metrics::slide(), 0., "the move landed");
    assert!(!ws.read_with(cx, |w, _| w.sidebar_progress.moving()));
    let landed = cx.debug_bounds(sel).expect("the row at rest");
    assert!(
        landed.origin.x >= px(0.) && landed.origin.x > mid.origin.x + px(40.),
        "the row came in with the slide: {mid:?} -> {landed:?}"
    );
    for at in [landed.center(), later] {
        let hits = cx.update(|window, _| window.debug_hit(at));
        assert!(
            hits.iter().any(|h| h == sel),
            "{sel} answers at its rest place: {landed:?} hits {hits:?}"
        );
    }
    crate::design::motion::freeze(None);
}

/// Closing Settings mirrors the open (owner, 6 Dec 2026): the page and its section column stay
/// drawn at the place they had, over the place underneath (drawn on the same frame), and fade out
/// over `--dur-exit`; the column is part of the surface, so the page never shifts when the
/// library's sidebar comes back. At desktop width and on a phone.
#[gpui::test]
fn settings_close_fades_out_from_where_it_was(cx: &mut TestAppContext) {
    use std::time::Duration;
    let (ws, cx) = open_with_note(cx);
    for (w, h) in [(1440., 900.), (390., 844.)] {
        let at = format!("{w} wide");
        // settled open: the open arrival is older than its 240 ms
        crate::design::motion::freeze(Some(Duration::from_millis(500)));
        ws.update(cx, |v, cx| {
            v.sidebar_open = true;
            v.sidebar_auto_hidden = false;
            v.open_settings(Page::General, cx);
        });
        draw(cx, &ws, (w, h));
        assert_eq!(ws.read_with(cx, |v, _| v.view), View::Settings, "{at}");
        assert_eq!(ws.read_with(cx, |v, _| v.settings_fade.p()), 1., "{at}");
        let open_col = cx
            .debug_bounds("settings-column")
            .unwrap_or_else(|| panic!("the settings page at {at}"));
        let open_nav = cx.debug_bounds("settings-nav-General");
        if w >= 1000. {
            assert!(open_nav.is_some(), "{at}: the section column is drawn");
        }
        assert_eq!(
            ws.read_with(cx, |v, _| v.settings_exit_to.clone()),
            Some("Parking".to_owned()),
            "{at}: the exit row names the note"
        );
        // close, held on the first frame of the exit: the whole surface is still there, at its place
        crate::design::motion::freeze(Some(Duration::ZERO));
        ws.update_in(cx, |v, window, cx| v.close_surface(window, cx));
        draw(cx, &ws, (w, h));
        assert_eq!(
            ws.read_with(cx, |v, _| v.view),
            View::Doc,
            "{at}: the note is back"
        );
        assert!(
            cx.debug_bounds("page-text").is_some(),
            "{at}: the note is drawn underneath"
        );
        assert_eq!(
            ws.read_with(cx, |v, _| v.settings_exit_to.clone()),
            Some("Parking".to_owned()),
            "{at}: the exit row keeps the note's name while the page fades"
        );
        assert_eq!(
            ws.read_with(cx, |v, _| v.settings_fade.p()),
            1.,
            "{at}: the close starts fully there, not from a jump"
        );
        assert_near(
            cx.debug_bounds("settings-column")
                .unwrap_or_else(|| panic!("the page on the close frame at {at}")),
            open_col,
            "the page is where it was, not shifted by the library's room",
        );
        if let Some(nav) = open_nav {
            assert_near(
                cx.debug_bounds("settings-nav-General")
                    .unwrap_or_else(|| panic!("the column on the close frame at {at}")),
                nav,
                "the column goes with the page",
            );
        }
        // 60 ms into the 120 ms exit: still drawn, at the opacity and paint offset of that frame
        crate::design::motion::freeze(Some(Duration::from_millis(60)));
        draw(cx, &ws, (w, h));
        let p = ws.read_with(cx, |v, _| v.settings_fade.p());
        assert!(p > 0.8 && p < 1., "{at}: mid-close, p {p}");
        let mid = cx
            .debug_bounds("settings-column")
            .unwrap_or_else(|| panic!("the page is still drawn mid-close at {at}"));
        assert_eq!(
            mid, open_col,
            "{at}: the exit fades the page where it was, with no sideways jump and no travel"
        );
        // the exit is over: nothing of Settings is drawn, and nothing is kept
        crate::design::motion::freeze(Some(Duration::from_millis(120)));
        draw(cx, &ws, (w, h));
        assert!(!ws.read_with(cx, |v, _| v.settings_fade.moving()));
        assert_eq!(
            cx.debug_bounds("settings-column"),
            None,
            "{at}: gone on the frame the exit ends"
        );
        assert_eq!(cx.debug_bounds("settings-nav-General"), None, "{at}");
        crate::design::motion::freeze(None);
        draw(cx, &ws, (w, h));
    }
}

/// A close mid-open, and an open mid-close, turn the fade around from the value on screen: no
/// frame of either direction starts from an end (motion.md §3 rule 3). At desktop width and on
/// a phone.
#[gpui::test]
fn settings_fade_turns_around_mid_flight(cx: &mut TestAppContext) {
    use std::time::Duration;
    let (ws, cx) = open_with_note(cx);
    for (w, h) in [(1440., 900.), (390., 844.)] {
        let at = format!("{w} wide");
        ws.update(cx, |v, cx| {
            v.sidebar_open = true;
            v.sidebar_auto_hidden = false;
            v.show_view(View::Doc, cx);
        });
        // a settled close from a previous pass, then a clean start at 0
        crate::design::motion::freeze(Some(Duration::from_millis(500)));
        draw(cx, &ws, (w, h));
        assert_eq!(ws.read_with(cx, |v, _| v.settings_fade.p()), 0., "{at}");
        // opening, stopped at 120 ms of the 240 ms arrival
        crate::design::motion::freeze(Some(Duration::ZERO));
        ws.update(cx, |v, cx| v.open_settings(Page::General, cx));
        draw(cx, &ws, (w, h));
        crate::design::motion::freeze(Some(Duration::from_millis(120)));
        draw(cx, &ws, (w, h));
        let opening = ws.read_with(cx, |v, _| v.settings_fade.p());
        assert!(opening > 0.9 && opening < 1., "{at}: {opening}");
        let open_col = cx
            .debug_bounds("settings-column")
            .unwrap_or_else(|| panic!("the page at {at}"));
        // closed mid-open: it starts the exit where it is, not from a full page
        crate::design::motion::freeze(Some(Duration::ZERO));
        ws.update_in(cx, |v, window, cx| v.close_surface(window, cx));
        draw(cx, &ws, (w, h));
        assert_eq!(ws.read_with(cx, |v, _| v.view), View::Doc, "{at}");
        let (closing, rise) = ws.read_with(cx, |v, _| v.settings_fade.frame());
        assert_eq!(closing, opening, "{at}: the turn keeps where it was");
        let ghost = cx
            .debug_bounds("settings-column")
            .unwrap_or_else(|| panic!("the ghost mid-close at {at}"));
        assert_eq!(ghost.origin.x, open_col.origin.x, "{at}: no sideways jump");
        assert!(
            (ghost.origin.y - (open_col.origin.y + px(rise))).abs() < px(1.),
            "{at}: the ghost continues from the page's place: {open_col:?} -> {ghost:?}, rise {rise}"
        );
        // 60 ms into the exit, reopened: the page is drawn from the same value and place, so
        // the frame the ghost became the page again does not jump
        crate::design::motion::freeze(Some(Duration::from_millis(60)));
        draw(cx, &ws, (w, h));
        let before_turn = ws.read_with(cx, |v, _| v.settings_fade.frame());
        let before = cx
            .debug_bounds("settings-column")
            .unwrap_or_else(|| panic!("the ghost at 60 ms at {at}"));
        crate::design::motion::freeze(Some(Duration::ZERO));
        ws.update(cx, |v, cx| v.open_settings(Page::General, cx));
        draw(cx, &ws, (w, h));
        assert_eq!(ws.read_with(cx, |v, _| v.view), View::Settings, "{at}");
        assert_eq!(
            ws.read_with(cx, |v, _| v.settings_fade.frame()),
            before_turn,
            "{at}: the open keeps where it was"
        );
        assert_near(
            cx.debug_bounds("settings-column")
                .unwrap_or_else(|| panic!("the page after the turn at {at}")),
            before,
            "the page takes over the ghost's frame without a jump",
        );
        // and it settles fully open, with no frame left asked for
        crate::design::motion::freeze(Some(Duration::from_millis(500)));
        draw(cx, &ws, (w, h));
        assert_eq!(ws.read_with(cx, |v, _| v.settings_fade.p()), 1., "{at}");
        assert!(!ws.read_with(cx, |v, _| v.settings_fade.moving()));
        // leave the next pass a closed page, not a ghost mid-exit
        ws.update(cx, |v, cx| v.show_view(View::Doc, cx));
        draw(cx, &ws, (w, h));
        assert_eq!(ws.read_with(cx, |v, _| v.settings_fade.p()), 0., "{at}");
        crate::design::motion::freeze(None);
        draw(cx, &ws, (w, h));
    }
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
            "gone".to_owned(),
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

/// 通用's dropdown pickers share the menu exit.
#[gpui::test]
fn preference_menu_exits_fade_from_where_they_were(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    ws.update(cx, |w, cx| w.open_settings(Page::General, cx));
    draw(cx, &ws, (1440., 900.));
    let at = ws
        .read_with(cx, |w, _| {
            *w.pref_anchors
                .borrow()
                .get("browser")
                .expect("the Open links picker is drawn")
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

/// QA 62: the first frame of the phone's Settings open is not the bare page. The note it was
/// opened from stays drawn under the transparent sheet and is gone once the sheet has arrived.
#[gpui::test]
fn the_phone_settings_open_keeps_the_page_under_the_sheet(cx: &mut TestAppContext) {
    use std::time::Duration;
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (390., 844.));
    assert!(
        cx.debug_bounds("page-text").is_some(),
        "the note is drawn before Settings"
    );
    // the open, held on its first frame
    crate::design::motion::freeze(Some(Duration::ZERO));
    ws.update(cx, |w, cx| w.open_settings(Page::General, cx));
    draw(cx, &ws, (390., 844.));
    assert_eq!(ws.read_with(cx, |w, _| w.view), View::Settings);
    assert_eq!(
        ws.read_with(cx, |w, _| w.settings_fade.p()),
        0.,
        "the first frame of the open"
    );
    assert!(
        cx.debug_bounds("settings-column").is_some(),
        "the sheet is drawn"
    );
    assert!(
        cx.debug_bounds("page-text").is_some(),
        "the note is under the transparent sheet, not a blank page"
    );
    // the sheet has arrived: the underlay is gone, and nothing of it is kept
    crate::design::motion::freeze(Some(Duration::from_millis(400)));
    draw(cx, &ws, (390., 844.));
    assert_eq!(ws.read_with(cx, |w, _| w.settings_fade.p()), 1.);
    assert_eq!(
        cx.debug_bounds("page-text"),
        None,
        "the note is not kept under a settled Settings"
    );
    crate::design::motion::freeze(None);
}

// ===== Animated re-wrap (reflow_anim) =====
//
// When the text column's width or place changes, the new wrap is laid out at once and every word
// is painted where it was, then glides to its new place; the rows after a paragraph whose height
// changed move by that change, and the margin cards read the same offsets. These walk the frames
// on the animation's own paint table and the page's reflow state: the painted table is the text
// drag's, and what these check is that a real width change (the sidebar landing, a window step, a
// drag of the window's edge) registers the words, steps the legs with the move, lands exactly and
// asks for no frame at rest.

const REFLOW_NOTE: &str = "# Talent is a rumour\n\nWhen an adult says another adult is really good at something, we might think that's just talk. But that person is really reacting to something they saw in the other person's face: a rumour they heard about themselves, or a version of themselves they'd like to believe in.\n\nNobody is born seeing better than anybody else.\n";

/// One frame of the page: the editor and the shell re-render, nothing else changes (the motion
/// clock is whatever the test set).
fn frame(ws: &Entity<Workspace>, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| {
            if let Some(editor) = w.editor.clone() {
                editor.update(cx, |_, cx| cx.notify());
            }
            cx.notify();
        });
        window.draw(cx).clear(cx);
    });
}

/// (active, rows gliding, the width change this frame, the column's x offset).
fn reflow_state(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> (bool, usize, Option<(f32, f32)>, f32) {
    ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .map(|e| {
                let (active, blocks, change, column, _) = e.read(cx).reflow_debug();
                (active, blocks, change, f32::from(column))
            })
            .unwrap_or((false, 0, None, 0.))
    })
}

/// (units gliding, the largest painted offset, the largest row shift).
fn reflow_paint(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> (usize, f32, f32) {
    ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .map(|e| e.read(cx).reflow_paint_debug())
            .unwrap_or((0, 0., 0.))
    })
}

/// A note with the owner's re-wrapping paragraph, the sidebar open at 480 (460 at 1000), the
/// margin reserved as the reader cards reserve it: the text column is 552 wide beside the
/// sidebar and 620 alone at 1440, so the landing and a resize both re-wrap it.
fn open_reflow_note(
    cx: &mut TestAppContext,
    width: f32,
) -> (Entity<Workspace>, &mut VisualTestContext) {
    let (ws, cx) = open_with_text(cx, REFLOW_NOTE);
    // `open_with_text` resets the thread's switches; turn the re-wrap on for this walk.
    crate::design::motion::set_reflow_for_test(true);
    ws.update(cx, |w, _cx| {
        // 800 at 1440 (the widest the room allows) leaves a 640 pane, so the text column is 508
        // beside the sidebar and 620 alone: the owner's wrap changes. At 1000 the width clamps
        // to 460 and the pane to 540. No margin reserve: the reader glue owns that cell.
        w.sidebar_width = 800.;
        w.sidebar_open = true;
        w.sidebar_auto_hidden = false;
        w.sidebar_user = true;
    });
    draw(cx, &ws, (width, 900.));
    draw(cx, &ws, (width, 900.));
    settle_open(&ws, cx);
    (ws, cx)
}

/// The note opens with a short entrance; the frame walk steps the motion clock itself, so let it
/// land and leave the clock just past it (the same age steps the sidebar and the re-wrap).
fn settle_open(ws: &Entity<Workspace>, cx: &mut VisualTestContext) {
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(400)));
    for _ in 0..4 {
        frame(ws, cx);
    }
}

/// The owner's sidebar landing: the slide runs as before, and when the room lands the text's new
/// wrap is registered and every word glides from its old place to the new one over several
/// frames, never in one; the state is gone the frame it lands.
#[gpui::test]
fn the_sidebar_landing_reflows_the_words(cx: &mut TestAppContext) {
    for width in [1440., 1000.] {
        sidebar_landing_at(cx, width);
    }
}

fn sidebar_landing_at(cx: &mut TestAppContext, width: f32) {
    let (ws, cx) = open_reflow_note(cx, width);
    eprintln!(
        "landing start {width}: switch {}",
        crate::design::motion::reflow_animates()
    );
    crate::design::motion::freeze(Some(std::time::Duration::ZERO));
    ws.update_in(cx, |w, window, cx| w.toggle_sidebar_key(window, cx));
    let mut landed = false;
    for ms in (0..=336).step_by(8) {
        crate::design::motion::freeze(Some(std::time::Duration::from_millis(ms)));
        frame(&ws, cx);
        if !crate::delu_mobile::metrics::sidebar_moving() {
            landed = true;
            break;
        }
    }
    assert!(landed, "{width}: the sidebar did not land");
    let (_, blocks, change, _) = reflow_state(&ws, cx);
    let (units, by, _) = reflow_paint(&ws, cx);
    assert!(
        change.is_some() && blocks > 0 && units > 0 && by > 1.,
        "{width}: the landing registered no word glide: change {change:?}, rows {blocks}, units {units}, offset {by:.1} px"
    );
    // The frame the width changed paints its start; the frames after it step the legs.
    crate::design::motion::freeze(Some(std::time::Duration::ZERO));
    let mut last = by;
    let mut moved_frames = 0;
    for ms in (0..=256).step_by(8) {
        crate::design::motion::freeze(Some(std::time::Duration::from_millis(ms)));
        frame(&ws, cx);
        let (active, _, _, _) = reflow_state(&ws, cx);
        let (_, now, _) = reflow_paint(&ws, cx);
        if now > 0.5 {
            moved_frames += 1;
        }
        assert!(
            now <= last + 0.5,
            "{width}: the glide went back at {ms} ms: {last:.1} px -> {now:.1} px"
        );
        last = now;
        if !active {
            break;
        }
    }
    let (active, blocks, _, _) = reflow_state(&ws, cx);
    assert!(
        !active && blocks == 0,
        "{width}: the glide never landed: {blocks} rows kept"
    );
    assert!(
        moved_frames >= 3,
        "{width}: the glide took {moved_frames} frames"
    );
    crate::design::motion::freeze(None);
}

/// A window width step: the column's place and width change at once; the words keep their painted
/// place on that frame and glide to the new layout, ending exactly at it (at 1440 and 1000).
#[gpui::test]
fn a_window_width_step_glides_the_rewrap(cx: &mut TestAppContext) {
    for (from, to) in [(1440., 1000.), (1000., 1440.)] {
        window_width_step(cx, from, to);
    }
}

fn window_width_step(cx: &mut TestAppContext, from: f32, to: f32) {
    let (ws, cx) = open_reflow_note(cx, from);
    crate::design::motion::freeze(Some(std::time::Duration::ZERO));
    draw(cx, &ws, (to, 900.));
    let (_, blocks, change, _) = reflow_state(&ws, cx);
    let (units, by, _) = reflow_paint(&ws, cx);
    assert!(
        change.is_some() && blocks > 0 && units > 0 && by > 1.,
        "{from}->{to}: the step registered no word glide: change {change:?}, rows {blocks}, units {units}, offset {by:.1} px"
    );
    let mut last = by;
    let mut moved_frames = 0;
    for ms in (0..=256).step_by(8) {
        crate::design::motion::freeze(Some(std::time::Duration::from_millis(ms)));
        frame(&ws, cx);
        let (_, now, _) = reflow_paint(&ws, cx);
        if now > 0.5 {
            moved_frames += 1;
        }
        assert!(
            now <= last + 0.5,
            "{from}->{to}: the glide went back at {ms} ms: {last:.1} px -> {now:.1} px"
        );
        last = now;
    }
    let (active, blocks, _, _) = reflow_state(&ws, cx);
    assert!(
        !active && blocks == 0,
        "{from}->{to}: the glide never landed"
    );
    assert!(
        moved_frames >= 3,
        "{from}->{to}: the glide took {moved_frames} frames"
    );
    crate::design::motion::freeze(None);
}

/// A drag of the window's edge in steps: each new width retargets the glide to keep the painted
/// place, and once the drag stops the words settle within the spring's time and ask for nothing.
#[gpui::test]
fn a_continuous_resize_chases_the_new_wrap(cx: &mut TestAppContext) {
    let (ws, cx) = open_reflow_note(cx, 1440.);
    crate::design::motion::freeze(Some(std::time::Duration::ZERO));
    for (step, width) in [1380., 1300., 1200., 1100., 1000.].into_iter().enumerate() {
        draw(cx, &ws, (width, 900.));
        let (units, by, _) = reflow_paint(&ws, cx);
        // The first step re-wraps the text (508 -> 448); the later ones only move the column's
        // place (the pane is 540 from 1300 on, the text 408), which the column leg carries.
        assert!(
            by > 1. && (step > 0 || units > 0),
            "the step to {width} lost the painted place: {units} units, {by:.1} px"
        );
    }
    let mut last = reflow_paint(&ws, cx).1;
    let mut moved_frames = 0;
    for ms in (0..=256).step_by(8) {
        crate::design::motion::freeze(Some(std::time::Duration::from_millis(ms)));
        frame(&ws, cx);
        let (_, now, _) = reflow_paint(&ws, cx);
        if now > 0.5 {
            moved_frames += 1;
        }
        assert!(
            now <= last + 0.5,
            "the glide went back at {ms} ms: {last:.1} px -> {now:.1} px"
        );
        last = now;
    }
    let (active, blocks, _, _) = reflow_state(&ws, cx);
    assert!(!active && blocks == 0, "the drag's glide never landed");
    assert!(moved_frames >= 3, "the glide took {moved_frames} frames");
    crate::design::motion::freeze(None);
}

/// Motion off (and reduced motion): the new wrap is laid out and painted at once, with no glide
/// and no frame asked for.
#[gpui::test]
fn a_reflow_snaps_with_motion_off(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_reflow_note(cx, 1440.);
    draw(cx, &ws, (1000., 900.));
    let (active, blocks, change, _) = reflow_state(&ws, cx);
    let (units, by, _) = reflow_paint(&ws, cx);
    assert!(
        !active && blocks == 0 && change.is_none() && units == 0 && by == 0.,
        "Off animated the re-wrap: {change:?}, {units} units, {by:.1} px"
    );
    crate::design::motion::set_test_level(None);
    crate::design::motion::freeze(None);
}

fn open_reflow_note_with_text<'a>(
    cx: &'a mut TestAppContext,
    text: &str,
    width: f32,
) -> (Entity<Workspace>, &'a mut VisualTestContext) {
    let (ws, cx) = open_with_text(cx, text);
    crate::design::motion::set_reflow_for_test(true);
    ws.update(cx, |w, _cx| {
        w.sidebar_width = 800.;
        w.sidebar_open = true;
        w.sidebar_user = true;
    });
    draw(cx, &ws, (width, 900.));
    draw(cx, &ws, (width, 900.));
    settle_open(&ws, cx);
    (ws, cx)
}

/// The re-wrap's own frame cost, measured (not asserted here: this is a debug build; the budget
/// is the release frame). Run with
/// `cargo test -p delu-pad --bin delu-pad frame_cost_of_a_reflow -- --ignored --nocapture`.
#[gpui::test]
#[ignore = "wall-clock bench: run with --ignored --nocapture"]
fn frame_cost_of_a_reflow(cx: &mut TestAppContext) {
    let long = REFLOW_NOTE.repeat(12);
    for (name, text) in [("this note", REFLOW_NOTE), ("a long note", long.as_str())] {
        for width in [1440., 1000.] {
            reflow_frame_cost(cx, name, text, width);
        }
    }
}

fn reflow_frame_cost(cx: &mut TestAppContext, name: &str, text: &str, width: f32) {
    let (ws, cx) = open_reflow_note_with_text(cx, text, width);
    crate::design::motion::freeze(Some(std::time::Duration::ZERO));
    let mut draws = Vec::new();
    // The layout frame that re-wraps, then the glides after it.
    let t = std::time::Instant::now();
    draw(cx, &ws, (if width == 1440. { 1000. } else { 1440. }, 900.));
    let layout_ms = t.elapsed().as_secs_f64() * 1000.;
    for step in 0..32u64 {
        crate::design::motion::freeze(Some(std::time::Duration::from_millis(step * 8)));
        let t = std::time::Instant::now();
        frame(&ws, cx);
        draws.push(t.elapsed().as_secs_f64() * 1000.);
    }
    draws.sort_by(|a, b| a.total_cmp(b));
    let p95 = draws[(draws.len() * 95 / 100).min(draws.len() - 1)];
    println!(
        "{name} at {width}: re-wrap layout frame(s) {layout_ms:.2} ms; glide frames median {:.2} ms, p95 {p95:.2} ms, max {:.2} ms",
        draws[draws.len() / 2],
        draws[draws.len() - 1]
    );
    crate::design::motion::freeze(None);
}

// ===== QA 70: the re-wrap's cached margin, Esc, Off and its frame cost =====

/// The margin cards are a cached view of their own (`AnyView::cached`): the re-wrap must notify it
/// on every frame it moves the card column, or the cards freeze at the glide's first paint, over
/// the text after a load and past the window's right edge at 1280 (web QA 70 F1 and F4).
#[gpui::test]
fn a_width_change_moves_the_margin_cards_and_lands_them(cx: &mut TestAppContext) {
    let text = include_str!(
        "../../../../platforms/web/delu-library/Essays/Stop making cities build parking.md"
    );
    let (ws, cx) = open_with_text(cx, text);
    let mut prefs = crate::settings::prefs();
    prefs.reader.provider = crate::delu_settings::Provider::Mock;
    crate::settings::set_prefs_for_test(prefs);
    draw(cx, &ws, (1440., 900.));
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    for _ in 0..60 {
        cx.run_until_parked();
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(2));
    }
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    let cards: Vec<String> = ws.read_with(cx, |w, _| {
        w.reader
            .cards
            .iter()
            .map(|c| format!("mn-card-{}", c.id))
            .collect()
    });
    assert!(
        cards.len() >= 2,
        "a margin note to follow the text: {cards:?}"
    );
    // older than the arrival drift (D3): this walk is the re-wrap, not an entrance
    ws.update(cx, |w, _| {
        for c in &mut w.reader.cards {
            c.at -= 10_000;
        }
    });
    crate::design::motion::set_reflow_for_test(true);
    // One frame at the window's current size, drawing both the editor and the page that holds the
    // margin; the painted bounds are the frame's.
    let one = |cx: &mut VisualTestContext| -> (gpui::Bounds<gpui::Pixels>, Vec<gpui::Bounds<gpui::Pixels>>) {
        cx.update(|window, cx| {
            ws.update(cx, |w, cx| {
                if let Some(ed) = w.editor.clone() {
                    ed.update(cx, |_, cx| cx.notify());
                }
                cx.notify();
            });
            window.draw(cx).clear(cx);
        });
        cx.update(|window, _| {
            let text = window
                .debug_bounds("page-text")
                .expect("the text column is drawn");
            let cards = cards
                .iter()
                .map(|id| window.debug_bounds(id).unwrap_or_else(|| panic!("{id} is drawn")))
                .collect();
            (text, cards)
        })
    };
    let (rest_text, rest_cards) = one(cx);
    assert!(
        ws.read_with(cx, |w, cx| w
            .editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .reflow_cards_x())
            .abs()
            < px(0.5),
        "the cards are at rest before a change"
    );
    for (i, card) in rest_cards.iter().enumerate() {
        assert!(
            (card.left() - (rest_text.right() + px(52.))).abs() < px(1.),
            "card {i} sits in the margin at rest: {card:?} against the text {rest_text:?}"
        );
    }
    // The step: 1440 -> 1280 with the sidebar open. On the change frame the cards are clamped
    // to the window; the frames after it walk the column to the text's new right edge.
    crate::design::motion::freeze(Some(std::time::Duration::ZERO));
    cx.simulate_resize(size(px(1280.), px(900.)));
    let (change_text, change_cards) = one(cx);
    assert!(
        (change_text.right() - rest_text.right()).abs() > px(10.),
        "the step changed the column: {rest_text:?} -> {change_text:?}"
    );
    // The window shrank under the old card column: on the glide's first frame it is clamped to
    // the pane's right edge rather than running past the window (web QA 72 N4).
    for (i, card) in change_cards.iter().enumerate() {
        assert!(
            card.right() <= px(1280.) + px(0.5),
            "card {i} runs past the window on the glide's first frame: {card:?}"
        );
    }
    let mut last: Vec<f32> = change_cards.iter().map(|b| f32::from(b.left())).collect();
    let state = |cx: &mut VisualTestContext| {
        ws.read_with(cx, |w, cx| {
            let ed = w.editor.as_ref().expect("the note").read(cx);
            (ed.follow_key(), f32::from(ed.reflow_cards_x()))
        })
    };
    let (mut last_key, mut last_cards_x) = state(cx);
    let mut moving_frames = 0;
    for ms in (16..=320).step_by(16) {
        crate::design::motion::freeze(Some(std::time::Duration::from_millis(ms)));
        let (text, cards) = one(cx);
        let (key, cards_x) = state(cx);
        let mut moved = false;
        for (i, card) in cards.iter().enumerate() {
            let now = f32::from(card.left());
            assert!(
                now <= last[i] + 0.5,
                "card {i} went back at {ms} ms: {:.1} -> {now:.1}",
                last[i]
            );
            assert!(
                now >= f32::from(text.right()) - 0.5,
                "card {i} is over the text at {ms} ms: {card:?} against {text:?}"
            );
            assert!(
                card.right() <= px(1280.) + px(0.5),
                "card {i} runs past the window at {ms} ms: {card:?}"
            );
            moved |= last[i] - now > 0.5;
            last[i] = now;
        }
        if moved {
            moving_frames += 1;
            assert_ne!(
                key, last_key,
                "the cards moved at {ms} ms but the cached margin's key did not change"
            );
        }
        assert!(
            cards_x == last_cards_x || key != last_key,
            "the card column moved at {ms} ms without a notify"
        );
        last_key = key;
        last_cards_x = cards_x;
    }
    assert!(
        moving_frames >= 3,
        "the cards jumped instead of following the text: {moving_frames} moving frames"
    );
    let (end_text, end_cards) = one(cx);
    for (i, card) in end_cards.iter().enumerate() {
        assert!(
            (card.left() - (end_text.right() + px(52.))).abs() < px(1.),
            "card {i} did not land on the text's new right edge: {card:?} against {end_text:?}"
        );
        assert!(
            card.right() <= px(1280.) + px(0.5),
            "card {i} runs past the window at 1280: {card:?}"
        );
    }
    let (active, blocks, change, _) = reflow_state(&ws, cx);
    assert!(
        !active && blocks == 0 && change.is_none(),
        "the re-wrap never landed: {blocks} rows, {change:?}"
    );
    assert!(
        ws.read_with(cx, |w, cx| w
            .editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .reflow_cards_x())
            .abs()
            < px(0.5),
        "the cards' offset is still nonzero after the landing"
    );
    crate::design::motion::freeze(None);
    crate::design::motion::set_reflow_for_test(false);
}

/// QA 70 F2: Esc still cancels a carried run while the re-wrap is in play. The width change a
/// drag can meet mid-carry makes the re-wrap stand down; Esc must still reach the drag and no
/// edit may land.
#[gpui::test]
fn text_drag_escape_cancels_with_the_rewrap_after_a_width_change(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Playful));
    let (ws, cx) = open_with_text(
        cx,
        "# N\n\none two three four five\n\nsix seven eight nine ten\n",
    );
    crate::design::motion::set_reflow_for_test(true);
    draw(cx, &ws, (1200., 800.));
    let (block, len) = text_block(&ws, cx);
    select_text(&ws, cx, block, 4, 13);
    draw(cx, &ws, (1200., 800.));
    let press = caret_point(&ws, cx, block, 6) + point(px(2.), px(6.));
    let target = caret_point(&ws, cx, block, len.saturating_sub(3)) + point(px(2.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        target,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1200., 800.));
    assert!(text_drag_active(&ws, cx), "the run is carried");
    // A width change while the pointer is down: the re-wrap stands down and the layout re-wraps.
    draw(cx, &ws, (1000., 800.));
    assert!(text_drag_active(&ws, cx), "the run stays carried");
    cx.simulate_keystrokes("escape");
    let before = body_text(&ws, cx, block);
    let mut ended = false;
    for _ in 0..120 {
        draw(cx, &ws, (1000., 800.));
        if !text_drag_active(&ws, cx) {
            ended = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(4));
    }
    assert!(ended, "Escape did not cancel the carried run");
    assert_eq!(
        body_text(&ws, cx, block),
        before,
        "Escape left the paragraph as it was"
    );
    assert_eq!(
        body_text(&ws, cx, block),
        "one two three four five",
        "Escape made no edit"
    );
    crate::design::motion::set_reflow_for_test(false);
}

/// Motion Off must snap a re-wrap that is already in flight: the level can change while a glide
/// is pending (the page reads `?motion=off` after its first frames, or Settings is switched), and
/// Off may never leave a painted offset or a pile-up (QA 70 F3).
#[gpui::test]
fn motion_off_drops_a_rewrap_already_in_flight(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Playful));
    let (ws, cx) = open_reflow_note(cx, 1440.);
    crate::design::motion::freeze(Some(std::time::Duration::ZERO));
    draw(cx, &ws, (1000., 900.));
    let (active, blocks, change, _) = reflow_state(&ws, cx);
    assert!(
        active && blocks > 0 && change.is_some(),
        "the step registered no glide: {blocks} rows, {change:?}"
    );
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    frame(&ws, cx);
    let (active, blocks, change, _) = reflow_state(&ws, cx);
    let (units, by, shift) = reflow_paint(&ws, cx);
    assert!(
        !active && blocks == 0 && change.is_none() && units == 0 && by == 0. && shift == 0.,
        "Off kept a glide alive: {blocks} rows, {change:?}, {units} units, {by:.1} px, shift {shift:.1}"
    );
    // The next frame is the still layout, not a resumed glide.
    frame(&ws, cx);
    let (active, blocks, _, _) = reflow_state(&ws, cx);
    assert!(!active && blocks == 0, "the glide came back after Off");
    crate::design::motion::set_test_level(None);
    crate::design::motion::freeze(None);
    crate::design::motion::set_reflow_for_test(false);
}

/// The re-wrap's first frame paints every word at its old place, not at the paragraph's origin:
/// at frozen age zero the paint table is the old wrap (QA 70 F3's pile-ups). The new wrap is
/// painted in the following frames and lands exactly on the still layout.
#[gpui::test]
fn the_first_frame_of_a_rewrap_paints_the_old_wrap(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, REFLOW_NOTE);
    draw(cx, &ws, (1200., 900.));
    let (block, _) = text_block(&ws, cx);
    let old = painted_glyphs_at(&ws, cx, block, (1200., 900.));
    let old: std::collections::HashMap<usize, gpui::Bounds<gpui::Pixels>> =
        old.into_iter().collect();
    assert!(old.len() > 20, "the paragraph's glyphs are painted");
    crate::design::motion::set_reflow_for_test(true);
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Playful));
    crate::design::motion::freeze(Some(std::time::Duration::ZERO));
    cx.simulate_resize(size(px(1000.), px(900.)));
    gpui::start_glyph_probe();
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| {
            if let Some(ed) = w.editor.clone() {
                ed.update(cx, |_, cx| cx.notify());
            }
            cx.notify();
        });
        window.draw(cx).clear(cx);
    });
    let mut checked = 0;
    for (tag, index, origin, _) in gpui::take_glyph_probe() {
        if tag != block.0 || index == usize::MAX {
            continue;
        }
        let Some(was) = old.get(&index) else {
            continue;
        };
        assert!(
            (f32::from(origin.x) - f32::from(was.origin.x)).abs() < 1.5
                && (f32::from(origin.y) - f32::from(was.origin.y)).abs() < 1.5,
            "glyph {index} jumped on the first frame: {was:?} -> {origin:?}"
        );
        checked += 1;
    }
    assert!(
        checked > 20,
        "the first frame painted the paragraph: {checked}"
    );
    crate::design::motion::set_test_level(None);
    crate::design::motion::freeze(None);
    crate::design::motion::set_reflow_for_test(false);
}

/// With motion Off no re-wrap table exists at all: a width change paints the new wrap on its
/// first frame, at the same positions the still layout gives (QA 70 F3: Off must snap).
#[gpui::test]
fn motion_off_snaps_the_words_to_their_new_places(cx: &mut TestAppContext) {
    // The still layout at 1000: the reference the snap must match (the re-wrap is off here, the
    // default); then back to 1200 with Motion Off and the production switch on, and the step.
    let (ws, cx) = open_with_text(cx, REFLOW_NOTE);
    draw(cx, &ws, (1000., 900.));
    let (block, _) = text_block(&ws, cx);
    let settled = painted_glyphs_at(&ws, cx, block, (1000., 900.));
    let settled: std::collections::HashMap<usize, gpui::Bounds<gpui::Pixels>> =
        settled.into_iter().collect();
    draw(cx, &ws, (1200., 900.));
    crate::design::motion::set_reflow_for_test(true);
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    cx.simulate_resize(size(px(1000.), px(900.)));
    gpui::start_glyph_probe();
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| {
            if let Some(ed) = w.editor.clone() {
                ed.update(cx, |_, cx| cx.notify());
            }
            cx.notify();
        });
        window.draw(cx).clear(cx);
    });
    let mut checked = 0;
    for (tag, index, origin, _) in gpui::take_glyph_probe() {
        if tag != block.0 || index == usize::MAX {
            continue;
        }
        let Some(want) = settled.get(&index) else {
            continue;
        };
        assert!(
            (f32::from(origin.x) - f32::from(want.origin.x)).abs() < 1.5
                && (f32::from(origin.y) - f32::from(want.origin.y)).abs() < 1.5,
            "Off painted glyph {index} away from its new place: {want:?} -> {origin:?}"
        );
        checked += 1;
    }
    assert!(checked > 20, "Off painted the paragraph at once: {checked}");
    let (active, blocks, change, _) = reflow_state(&ws, cx);
    assert!(
        !active && blocks == 0 && change.is_none(),
        "Off registered a glide: {blocks} rows, {change:?}"
    );
    crate::design::motion::set_test_level(None);
    crate::design::motion::set_reflow_for_test(false);
}

// ===== QA 72: the first frame of a viewport change, Off's follow-up frame, and a held drag =====

/// The first frame of a viewport change paints the page where the last frame had it: the new
/// layout is in place, but every word keeps its painted place and the glide starts from there.
/// The note's opening fade must not restart with the resize: its start lives with the window,
/// not the cached editor's element state (web QA 72 N1's dimmed, shifted first frame).
#[gpui::test]
fn a_viewport_change_paints_its_first_frame_where_the_last_one_was(cx: &mut TestAppContext) {
    let text = include_str!(
        "../../../../platforms/web/delu-demo/Essays/A street is a room without a ceiling.md"
    );
    let (ws, cx) = open_with_text(cx, text);
    crate::design::motion::set_reflow_for_test(true);
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Playful));
    draw(cx, &ws, (1440., 900.));
    draw(cx, &ws, (1440., 900.));
    // The opening fade runs on the real clock; let it finish before freezing.
    std::thread::sleep(std::time::Duration::from_millis(250));
    draw(cx, &ws, (1440., 900.));
    let (block, _) = text_block(&ws, cx);
    let old = painted_glyphs_at(&ws, cx, block, (1440., 900.));
    let old: std::collections::HashMap<usize, gpui::Bounds<gpui::Pixels>> =
        old.into_iter().collect();
    assert!(old.len() > 20, "the paragraph's glyphs are painted");
    let old_box = cx.update(|window, _| window.debug_bounds("page-text").expect("page text"));
    let arrive_start = ws
        .read_with(cx, |w, _| w.note_arrive.as_ref().map(|(_, at)| *at))
        .expect("the note's opening fade has a start");
    crate::design::motion::freeze(Some(std::time::Duration::ZERO));
    cx.simulate_resize(size(px(1000.), px(900.)));
    // Every word still paints where the last frame painted it, over the new layout.
    gpui::start_glyph_probe();
    frame(&ws, cx);
    let new_box = cx.update(|window, _| window.debug_bounds("page-text").expect("page text"));
    assert!(
        (new_box.origin.x - (old_box.origin.x - px(32.))).abs() < px(0.5),
        "the change frame did not take the new column: {old_box:?} -> {new_box:?}"
    );
    let mut checked = 0;
    for (tag, index, origin, _) in gpui::take_glyph_probe() {
        if tag != block.0 || index == usize::MAX {
            continue;
        }
        let Some(was) = old.get(&index) else { continue };
        assert!(
            (f32::from(origin.x) - f32::from(was.origin.x)).abs() < 1.5
                && (f32::from(origin.y) - f32::from(was.origin.y)).abs() < 1.5,
            "glyph {index} jumped on the change frame: {was:?} -> {origin:?}"
        );
        checked += 1;
    }
    assert!(
        checked > 20,
        "the change frame painted the paragraph: {checked}"
    );
    // The opening fade kept the start it had: it is settled, not a 0.35 first frame.
    let start_now = ws
        .read_with(cx, |w, _| w.note_arrive.as_ref().map(|(_, at)| *at))
        .expect("the note's opening fade has a start");
    assert_eq!(
        start_now, arrive_start,
        "the resize restarted the opening fade"
    );
    let opacity = crate::design::motion::note_arrive_frame(start_now).opacity;
    assert!(
        (opacity - 1.).abs() < 0.01,
        "the first frame after the resize dimmed the note: {opacity}"
    );
    crate::design::motion::set_test_level(None);
    crate::design::motion::freeze(None);
    crate::design::motion::set_reflow_for_test(false);
}

/// On the frame a viewport change invalidates the editor's cached view it renders before the
/// measured wrapper reports, so the page's own viewport (the window, not the window less the
/// sidebar) must not be the fallback: the workspace records the pane width for that frame, and
/// the column lays out for it instead of 100 px to the right (web QA 72 N1).
#[gpui::test]
fn a_frame_without_a_measured_width_lays_out_for_the_pane(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, REFLOW_NOTE);
    draw(cx, &ws, (1440., 900.));
    crate::delu_mobile::metrics::set_pane_w(640.);
    let width = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .debug_pane_width()
    });
    assert_eq!(width, 640., "the page viewport stood in for the pane");
}

/// A viewport change at a level with no glide still asks for the frame after it, so a frame
/// that laid out from the pre-resize width cannot keep the old narrow page (web QA 72 N5's
/// stale Off load).
#[gpui::test]
fn a_viewport_change_lays_out_even_with_no_motion(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_text(cx, REFLOW_NOTE);
    draw(cx, &ws, (1000., 900.));
    draw(cx, &ws, (1000., 900.));
    let narrow = cx.update(|window, _| window.debug_bounds("page-text").expect("page text"));
    cx.simulate_resize(size(px(1440.), px(900.)));
    frame(&ws, cx);
    // The resize frame asks for the one after it, at every level; the browser's loop delivers
    // it, and this test does the same. Off must not stay on the narrow layout (web QA 72 N5).
    let ran = cx.update(|window, cx| window.simulate_next_frame(cx));
    assert!(ran >= 1, "the resize frame asked for no follow-up");
    cx.update(|window, cx| {
        ws.update(cx, |_, cx| cx.notify());
        window.draw(cx).clear(cx);
    });
    let wide = cx.update(|window, _| window.debug_bounds("page-text").expect("page text"));
    assert!(
        (wide.origin.x - (narrow.origin.x + px(32.))).abs() < px(0.5),
        "the follow-up frame did not lay out at 1440: {narrow:?} -> {wide:?}"
    );
    let (active, blocks, change, _) = reflow_state(&ws, cx);
    assert!(
        !active && blocks == 0 && change.is_none(),
        "Off animated the resize: {blocks} rows, {change:?}"
    );
    crate::design::motion::set_test_level(None);
    crate::design::motion::set_reflow_for_test(false);
}

/// A held text drag owns the paint: a width change while the pointer is down re-wraps the words
/// but asks for no glide frame and applies no word offset, before and after the resize
/// (web QA 72 N3, QA 70 F2's stand-down).
#[gpui::test]
fn a_held_text_drag_never_starts_a_rewrap_glide(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Playful));
    let (ws, cx) = open_with_text(
        cx,
        "# N\n\none two three four five\n\nsix seven eight nine ten\n",
    );
    crate::design::motion::set_reflow_for_test(true);
    draw(cx, &ws, (1200., 800.));
    let (block, len) = text_block(&ws, cx);
    select_text(&ws, cx, block, 4, 13);
    draw(cx, &ws, (1200., 800.));
    let press = caret_point(&ws, cx, block, 6) + point(px(2.), px(6.));
    let target = caret_point(&ws, cx, block, len.saturating_sub(3)) + point(px(2.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        target,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1200., 800.));
    assert!(text_drag_active(&ws, cx), "the run is carried");
    ws.update(cx, |w, cx| {
        if let Some(ed) = &w.editor {
            ed.update(cx, |e, _| e.reflow_requests_take());
        }
    });
    crate::design::motion::freeze(Some(std::time::Duration::ZERO));
    cx.simulate_resize(size(px(1000.), px(800.)));
    for ms in [0u64, 8, 16, 32, 64, 120] {
        crate::design::motion::freeze(Some(std::time::Duration::from_millis(ms)));
        frame(&ws, cx);
        assert!(text_drag_active(&ws, cx), "the run stopped at {ms} ms");
        let (active, blocks, change, column) = reflow_state(&ws, cx);
        let (units, by, shift) = reflow_paint(&ws, cx);
        assert!(
            !active
                && blocks == 0
                && change.is_none()
                && units == 0
                && by == 0.
                && shift == 0.
                && column == 0.,
            "the re-wrap moved under the drag at {ms} ms: active {active}, {blocks} rows, {change:?}, {units} units, {by:.1} px, shift {shift:.1}, column {column:?}"
        );
    }
    let requests = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .map(|e| e.read(cx).reflow_requests_take())
            .unwrap_or(0)
    });
    assert_eq!(
        requests, 0,
        "the re-wrap asked for {requests} glide frames while held"
    );
    crate::design::motion::set_test_level(None);
    crate::design::motion::freeze(None);
    crate::design::motion::set_reflow_for_test(false);
}

// ===== QA 74: the first change after a load, Off's forced frame, the cold frame, a held drag =====
//
// The web's ResizeObserver asks for one frame with cached views re-rendered
// (`force_render`, vendor/zed/crates/gpui_web/src/window.rs), and a tab the compositor is not
// driving sends no other: QA 74 measured 0 frames in 6 s without a driver. These walk that one
// forced frame, without delivering the next-frame callbacks a test's loop would.

/// The window's new size, then the one forced frame the browser draws for it: cached views
/// re-rendered and nothing else. No next-frame callback runs.
fn forced_frame(cx: &mut VisualTestContext, ws: &Entity<Workspace>, (w, h): (f32, f32)) -> f64 {
    cx.simulate_resize(size(px(w), px(h)));
    cx.update(|window, cx| {
        window.refresh();
        ws.update(cx, |_, cx| cx.notify());
        let t = std::time::Instant::now();
        window.draw(cx).clear(cx);
        t.elapsed().as_secs_f64() * 1000.
    })
}

/// The page's text column this frame, and the note's opening fade as it stands.
fn column_and_fade(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> (gpui::Bounds<gpui::Pixels>, f32) {
    let text = cx
        .update(|window, _| window.debug_bounds("page-text"))
        .expect("the text column is drawn");
    let opacity = ws
        .read_with(cx, |w, _| w.note_arrive.as_ref().map(|(_, at)| *at))
        .map(|at| crate::design::motion::note_arrive_frame(at).opacity)
        .unwrap_or(0.);
    (text, opacity)
}

/// The first change after a load lands on the new layout and the note keeps its fade: the page
/// lays out for the pane on the frame the resize draws, and the words reach their new places on
/// the frames a frame loop delivers (web QA 74 N1). Nothing restarts the opening fade.
#[gpui::test]
fn a_first_change_after_a_load_lands_the_new_column_and_keeps_the_note_opaque(
    cx: &mut TestAppContext,
) {
    let (ws, cx) = open_with_text(cx, REFLOW_NOTE);
    crate::design::motion::set_reflow_for_test(true);
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Playful));
    // The note opened before the clock was pinned: its fade is done by the change.
    std::thread::sleep(std::time::Duration::from_millis(200));
    crate::design::motion::freeze(Some(std::time::Duration::ZERO));
    forced_frame(cx, &ws, (1440., 900.));
    let (wide, _) = column_and_fade(&ws, cx);
    forced_frame(cx, &ws, (1000., 900.));
    let (landed, opacity) = column_and_fade(&ws, cx);
    assert_ne!(
        wide.origin.x, landed.origin.x,
        "the walk needs a column that moves"
    );
    assert_eq!(
        landed.origin.x,
        px(314.),
        "the change frame kept the wide pane: {landed:?}"
    );
    assert!(
        landed.origin.x + landed.size.width <= px(1000.),
        "the change frame lays the column out inside the window: {landed:?}"
    );
    assert!(
        (opacity - 1.).abs() < 0.01,
        "the first frame after the load restarted the note's fade: {opacity}"
    );
    // The frames a browser's loop delivers walk the words to the new places and land them.
    let mut landed_frames = 0;
    for ms in (0..=200).step_by(16) {
        crate::design::motion::freeze(Some(std::time::Duration::from_millis(ms)));
        draw(cx, &ws, (1000., 900.));
        let (active, blocks, change, column) = reflow_state(&ws, cx);
        let _ = active;
        let _ = blocks;
        if change.is_none() && column == 0. {
            landed_frames += 1;
            break;
        }
    }
    assert!(
        landed_frames > 0,
        "the re-wrap never landed after the change"
    );
    let (_, landed_opacity) = column_and_fade(&ws, cx);
    assert!(
        (landed_opacity - 1.).abs() < 0.01,
        "the note dimmed under the landed change: {landed_opacity}"
    );
    crate::design::motion::set_test_level(None);
    crate::design::motion::freeze(None);
    crate::design::motion::set_reflow_for_test(false);
}

/// A settled re-wrap asks for nothing: a change that only moves the text column (1440 to 1280
/// both hold the 620 column, no sidebar) runs on the real clock, lands, and ten idle frames after
/// it ask for no frame and leave no table behind. A glide leg with nothing to carry (the width
/// leg, untouched by a column-only move) must not keep `frame` saying moving: the editor would ask
/// for a frame every frame at rest (web QA 74's follow-up: 10 draws a second on an idle page
/// after a resize).
#[gpui::test]
fn a_settled_rewrap_asks_for_no_frames(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Playful));
    let (ws, cx) = open_with_text(cx, REFLOW_NOTE);
    crate::design::motion::set_reflow_for_test(true);
    // No sidebar: 1440 and 1280 then share the 620 column and only its place moves.
    ws.update(cx, |w, _| {
        w.sidebar_open = false;
        w.sidebar_user = false;
    });
    draw(cx, &ws, (1440., 900.));
    draw(cx, &ws, (1440., 900.));
    cx.simulate_resize(size(px(1280.), px(900.)));
    frame(&ws, cx);
    let (_, _, change, _) = reflow_state(&ws, cx);
    assert!(
        change.is_none(),
        "the walk needs a column move without a width change: {change:?}"
    );
    // The glide's frames, on the real clock (the legs age in real time in the app too).
    std::thread::sleep(std::time::Duration::from_millis(250));
    frame(&ws, cx);
    let (active, blocks, change, column) = reflow_state(&ws, cx);
    let legs = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .map(|e| e.read(cx).reflow_legs_debug())
            .unwrap_or((0, 0, 0, 0))
    });
    assert!(
        !active && blocks == 0 && change.is_none() && column == 0.,
        "the settled change never cleared: active {active}, {blocks} rows, change {change:?}, column {column:?}, legs (units, waiting, calls, moving) {legs:?}"
    );
    // Ten idle frames, nothing else changing. The glide's own requests are taken first: the walk
    // above is what they were for.
    ws.read_with(cx, |w, cx| {
        if let Some(editor) = &w.editor {
            editor.read(cx).reflow_requests_take();
        }
    });
    let mut requests = 0;
    for tick in 0..10 {
        std::thread::sleep(std::time::Duration::from_millis(20));
        let ran = cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.update(|window, cx| {
            ws.update(cx, |_, cx| cx.notify());
            window.draw(cx).clear(cx);
        });
        requests += ws.read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .map(|e| e.read(cx).reflow_requests_take())
                .unwrap_or(0)
        });
        let (active, blocks, _, column) = reflow_state(&ws, cx);
        assert!(
            !active && blocks == 0 && column == 0.,
            "idle tick {tick} (callbacks {ran}): the settled re-wrap is still moving: active {active}, {blocks} rows, column {column:?}"
        );
    }
    assert_eq!(requests, 0, "a settled re-wrap asked for {requests} frames");
    crate::design::motion::set_test_level(None);
    crate::design::motion::set_reflow_for_test(false);
}

/// At Off a viewport change lands on its own forced frame: cached views are re-rendered, the page
/// takes the new pane, and no follow-up frame is asked for (web QA 74 N5). The widths share a
/// margin shape, so the margin has nothing to re-render and the frame asked for is the page's.
#[gpui::test]
fn a_viewport_change_at_off_lands_on_its_forced_frame_with_no_follow_up(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_text(cx, REFLOW_NOTE);
    // No sidebar: the walk is about the page's own frame. An open sidebar beside a narrow window
    // makes the app widen the window (a docked page's minimum), a frame request of its own.
    ws.update(cx, |w, _| {
        w.sidebar_open = false;
        w.sidebar_user = false;
    });
    draw(cx, &ws, (1440., 900.));
    draw(cx, &ws, (1440., 900.));
    let wide = cx
        .update(|window, _| window.debug_bounds("page-text"))
        .expect("the text column is drawn");

    forced_frame(cx, &ws, (1280., 900.));
    let landed = cx
        .update(|window, _| window.debug_bounds("page-text"))
        .expect("the text column is drawn");
    assert_ne!(
        landed.origin.x, wide.origin.x,
        "the page kept the wide pane"
    );
    assert!(
        landed.origin.x + landed.size.width <= px(1280.),
        "the forced frame did not lay out for the new window: {landed:?}"
    );
    // The page asked for no frame after it. Other chrome (the loading cover's fade, a slide) runs
    // on the real clock and may ask for its own frames at any time, so the count is the re-wrap's:
    // the viewport-change request this removed went through the window, and the web probe's
    // `followup_requested` is what watches that one (web QA 74 N5).
    let (active, blocks, change, column) = reflow_state(&ws, cx);
    let requests = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .map(|e| e.read(cx).reflow_requests_take())
            .unwrap_or(0)
    });
    assert!(
        !active && blocks == 0 && change.is_none() && column == 0. && requests == 0,
        "the resize frame started a re-wrap: active {active}, {blocks} rows, change {change:?}, column {column:?}, {requests} frame requests"
    );
    // A second frame paints the same layout: the forced frame was the landed frame.
    draw(cx, &ws, (1280., 900.));
    let settled = cx
        .update(|window, _| window.debug_bounds("page-text"))
        .expect("the text column is drawn");
    assert_eq!(
        settled.origin.x, landed.origin.x,
        "the layout moved after the forced frame"
    );
    crate::design::motion::set_test_level(None);
}

/// The cold frame: a page opened, then its first resize at Off. It lays out and shapes only what
/// is on screen, inside one frame's budget (web QA 74 N6).
#[gpui::test]
fn a_cold_open_and_first_resize_at_off_stays_inside_one_frame(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_text(cx, REFLOW_NOTE.repeat(6).as_str());
    let _load = forced_frame(cx, &ws, (1440., 900.));
    let cold = forced_frame(cx, &ws, (1000., 900.));
    println!("cold forced frame at Off: {cold:.2} ms");
    // A debug build on a machine running the rest of the suite in parallel: the line is the
    // release web budget (8.3 ms) plus room for that load, and it still catches the 68 to 167 ms
    // these frames cost before (web QA 74 N6).
    assert!(
        cold < 40.0,
        "the cold forced frame took {cold:.2} ms, far over a 120 Hz frame"
    );
    crate::design::motion::set_test_level(None);
}

/// A block taller than the page paints the rows under the viewport mask only, and the layout
/// keeps the whole map: the caret, IME, find, Vim and `apply_reveal` still answer an offset
/// outside the window, which is the invariant the window may not take away. Phase 2 of
/// `docs/plans/note-page-element.md`.
#[gpui::test]
fn a_tall_paragraph_paints_the_viewports_rows_and_keeps_the_whole_map(cx: &mut TestAppContext) {
    let line = "the page lays its rows out twice a frame when nothing measures them. ";
    let (ws, cx) = open_with_text(cx, &format!("# Tall\n\n{}\n", line.repeat(400)));
    draw(cx, &ws, (1200., 800.));
    let (block, len) = text_block(&ws, cx);
    // Into the middle of the block: its top is above the viewport, its end below it.
    ws.update(cx, |w, cx| {
        if let Some(ed) = w.editor.clone() {
            ed.update(cx, |e, cx| {
                e.page.scroll_by(px(1200.));
                cx.notify();
            });
        }
    });
    draw(cx, &ws, (1200., 800.));
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note is open").read(cx);
        let cache = e.cache.borrow();
        let l = cache.get(&block).expect("the paragraph was laid out");
        let view = e.page.viewport_bounds();
        let rows = &l.rows;
        assert!(
            l.total_rows > 80,
            "the paragraph is tall: {} rows",
            l.total_rows
        );
        let win = l.window.expect("the page windows a tall block");
        assert!(
            win.count > 0 && win.count < l.total_rows,
            "{win:?} of {}",
            l.total_rows
        );
        // Phase 2b: the built map is the window's rows plus the page's overdraw; the painted
        // range is the mask's rows inside them.
        assert!(l.rows.len() >= win.count, "the built rows cover the window");
        assert!(
            l.rows.len() < l.total_rows,
            "the map is a slice, not the block"
        );
        assert_eq!(l.window_range(), win.first..win.first + win.count);
        assert!(win.first > 0, "the top of the block is above the window");
        // The painted range is the mask's rows; the built range may start above it (the
        // page's overdraw) and end below it.
        let paint_start = win.first - l.first_row;
        let paint_end = paint_start + win.count;
        assert!(
            l.bounds.top() + rows[paint_start].y + rows[paint_start].h > view.top(),
            "the first painted row shows"
        );
        assert!(
            l.bounds.top() + rows[paint_end - 1].y < view.bottom(),
            "the last painted row shows"
        );
        // Off the window the row is virtual; a plain paragraph's rows are exact: offset 0 is
        // the block's first row, above the viewport, not clamped into the window
        // (`apply_reveal` scrolls from this y).
        let at = l.position_for(0);
        assert!(
            (at.y - l.bounds.top()).abs() < px(0.05),
            "off-window position moved: {at:?} vs {:?}",
            l.bounds.top()
        );
        assert!(at.y < view.top(), "offset 0 was clamped into the window");
        // The row lookup and the built rows agree: every window row's start maps to it.
        for r in rows.iter() {
            for offset in [r.range.start, r.range.end.saturating_sub(1)] {
                let at = l.position_for(offset);
                assert!(
                    (at.y - (l.bounds.top() + r.y + r.base_dy)).abs() < px(0.05),
                    "offset {offset} drew at {at:?}, row {} at {:?}",
                    r.hard,
                    l.bounds.top() + r.y
                );
            }
        }
        // A selection over the whole block paints the visible rows only.
        let rects = l.rects_for(0..len);
        assert!(!rects.is_empty());
        assert!(
            rects
                .iter()
                .all(|r| r.bottom() > view.top() - px(1.) && r.top() < view.bottom() + px(1.)),
            "a selection rect outside the window was painted"
        );
    });
}

/// 代码编辑器快捷键 (docs/plans/code-editor-keys.md): ⌥↑/↓ moves the line in
/// the code mode and the whole block in the standard mode, as one undoable step.
#[gpui::test]
fn code_editor_keys_move_the_line_while_standard_moves_the_block(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, "# N\n\none\n\nsecond\n");
    draw(cx, &ws, (1200., 800.));
    let blocks = text_blocks(&ws, cx);
    assert_eq!(blocks.len(), 2, "two body paragraphs: {blocks:?}");
    let (a, b) = (blocks[0].0, blocks[1].0);
    // A soft break inside the first paragraph: "one" and "two" are lines of
    // one block, as the line commands need.
    ws.update_in(cx, |w, window, cx| {
        let ed = w.editor.clone().expect("the note is open");
        ed.update(cx, |e, cx| {
            e.core.sel =
                crate::editor::core::Selection::caret(delu_doc::editor::core::Pos::new(a, 3));
            e.core.insert_text("\ntwo");
            e.core.break_coalescing();
            e.changed(window, cx);
        });
    });
    draw(cx, &ws, (1200., 800.));
    assert_eq!(body_text(&ws, cx, a), "one\ntwo");
    assert_eq!(text_blocks(&ws, cx).len(), 2);
    // Code mode on: the last line of the first block moves into the next block.
    ws.update(cx, |_, cx| {
        let mut p = crate::settings::prefs();
        p.code_keys = true;
        crate::settings::set_prefs_for_test(p);
        cx.notify();
    });
    draw(cx, &ws, (1200., 800.));
    select_text(&ws, cx, a, 5, 5);
    draw(cx, &ws, (1200., 800.));
    cx.simulate_keystrokes("alt-down");
    draw(cx, &ws, (1200., 800.));
    assert_eq!(body_text(&ws, cx, a), "one");
    assert_eq!(body_text(&ws, cx, b), "two\nsecond");
    // One undo brings the line back.
    cx.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-z"
    } else {
        "ctrl-z"
    });
    draw(cx, &ws, (1200., 800.));
    assert_eq!(body_text(&ws, cx, a), "one\ntwo");
    assert_eq!(body_text(&ws, cx, b), "second");
    // Standard mode: the same key moves the whole block below the next one.
    ws.update(cx, |_, cx| {
        let mut p = crate::settings::prefs();
        p.code_keys = false;
        crate::settings::set_prefs_for_test(p);
        cx.notify();
    });
    draw(cx, &ws, (1200., 800.));
    select_text(&ws, cx, a, 5, 5);
    draw(cx, &ws, (1200., 800.));
    cx.simulate_keystrokes("alt-down");
    draw(cx, &ws, (1200., 800.));
    let order: Vec<delu_doc::model::BlockId> =
        text_blocks(&ws, cx).into_iter().map(|(id, _)| id).collect();
    assert_eq!(order, vec![b, a], "the block moved, not a line");
    assert_eq!(body_text(&ws, cx, a), "one\ntwo");
}

/// The code editor's keys live in their own context, after the standard table:
/// same depth, later binding, so they win the strokes they share
/// (docs/plans/code-editor-keys.md §3.1).
#[gpui::test]
fn code_mode_binds_zed_line_keys(cx: &mut TestAppContext) {
    cx.update(|cx| {
        crate::editor::keymap::bind_keys(cx);
        // SkipOccurrence's chord lives here, after ⌘K 搜索文档.
        crate::app::bind_keys(cx);
        let bindings = cx.key_bindings();
        let keymap = bindings.borrow();
        let has = |name: &str| {
            keymap.bindings().any(|b| {
                b.action().name() == name
                    && b.predicate()
                        .is_some_and(|p| p.to_string().contains("EditorCode"))
            })
        };
        for name in [
            "editor::MoveLinesUp",
            "editor::MoveLinesDown",
            "editor::DuplicateLinesUp",
            "editor::DuplicateLinesDown",
            "editor::DeleteLine",
            "editor::InsertLineBelow",
            "editor::InsertLineAbove",
            "editor::SelectLine",
            "editor::JoinLines",
            "editor::IndentLines",
            "editor::OutdentLines",
            "editor::ToggleCase",
            "editor::SelectNextOccurrence",
            "editor::SelectAllOccurrences",
            "editor::SkipOccurrence",
            "editor::UndoSelection",
            "editor::AddCaretAbove",
            "editor::AddCaretBelow",
            "editor::ExpandSelection",
            "editor::ShrinkSelection",
        ] {
            assert!(has(name), "{name} has a code-mode binding");
        }
        // The plain arrow moves are the strokes the whole mode hinges on.
        let alt_arrow = |name: &str, key: &str| {
            keymap.bindings().any(|b| {
                b.action().name() == name
                    && b.keystrokes().first().is_some_and(|k| {
                        k.key() == key
                            && k.modifiers().alt
                            && !k.modifiers().shift
                            && !k.modifiers().control
                            && !k.modifiers().platform
                    })
            })
        };
        assert!(alt_arrow("editor::MoveLinesDown", "down"));
        assert!(alt_arrow("editor::MoveLinesUp", "up"));
    });
}

/// A phone note at rest asks for no frames of its own. The emulator measured 57 fps with a note
/// open and nothing changing (CONSTITUTION Article 2: no work at rest), so the walk this pins is
/// the phone's own: open a note at 390 x 844 under a finger, raise the keyboard over it as a tap
/// into the text does, focus the note and put the caret in its body, then leave it — the keyboard
/// goes and the caret's blink stops with the focus, as it does when the finger leaves the note.
/// The open's fades and any glide then land on the real clock (the app's legs age in real time
/// too), and ten more ticks of the frame clock with nothing else changing must run no next-frame
/// callback the page asked for and no re-wrap request.
///
/// The caret's blink is deliberately not in the walk: it is a 10 s animation of its own, and the
/// emulator's app drew twice a second while it ran and then nothing (measured 8 Dec 2026).
#[gpui::test]
fn a_settled_phone_note_asks_for_no_frames(cx: &mut TestAppContext) {
    use delu_doc::editor::core::{Pos, Selection};
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    crate::delu_mobile::set_keyboard(0.);
    let (ws, cx) = open_with_text(cx, REFLOW_NOTE);
    draw(cx, &ws, (390., 844.));
    // The keyboard comes up over the open note, as it does when the note is tapped into on a
    // phone: the page lays out again at the shorter height.
    crate::delu_mobile::set_keyboard(320.);
    draw(cx, &ws, (390., 844.));
    // The note is focused with the caret in its body and the keyboard up: the state the emulator
    // showed drawing at rest.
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
    // Left alone: the keyboard goes, the window loses the focus (so the blink's next half breaks
    // off), and the open's fade and any glide land.
    crate::delu_mobile::set_keyboard(0.);
    cx.update(|window, cx| {
        window.blur(cx);
        window.refresh();
    });
    draw(cx, &ws, (390., 844.));
    std::thread::sleep(std::time::Duration::from_millis(600));
    draw(cx, &ws, (390., 844.));
    // Frames still owed by the settle itself, bounded: the walk below starts from rest.
    for _ in 0..8 {
        std::thread::sleep(std::time::Duration::from_millis(20));
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.update(|window, cx| window.draw(cx).clear(cx));
    }
    ws.read_with(cx, |w, cx| {
        if let Some(editor) = &w.editor {
            editor.read(cx).reflow_requests_take();
        }
    });
    let mut reflow = 0;
    for tick in 0..10 {
        std::thread::sleep(std::time::Duration::from_millis(20));
        let ran = cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let state = ws.read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .map(|e| e.read(cx).reflow_debug())
                .unwrap_or((false, 0, None, gpui::px(0.), std::time::Duration::ZERO))
        });
        reflow += ws.read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .map(|e| e.read(cx).reflow_requests_take())
                .unwrap_or(0)
        });
        assert_eq!(
            ran, 0,
            "idle tick {tick}: the page asked for a frame (re-wrap {state:?})"
        );
    }
    assert_eq!(reflow, 0, "the settled re-wrap asked for {reflow} frames");
    crate::delu_mobile::set_keyboard(0.);
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// The code editor's ⌘D family (docs/plans/code-editor-keys.md §4): the word,
/// then the next occurrence, then typing at both carets as one edit.
#[gpui::test]
fn code_editor_keys_select_occurrences_and_type_at_each(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, "# N\n\nalpha beta alpha\n");
    draw(cx, &ws, (1200., 800.));
    let (block, _) = text_block(&ws, cx);
    ws.update(cx, |_, cx| {
        let mut p = crate::settings::prefs();
        p.code_keys = true;
        crate::settings::set_prefs_for_test(p);
        cx.notify();
    });
    draw(cx, &ws, (1200., 800.));
    select_text(&ws, cx, block, 2, 2);
    draw(cx, &ws, (1200., 800.));
    cx.simulate_keystrokes("cmd-d");
    draw(cx, &ws, (1200., 800.));
    cx.simulate_keystrokes("cmd-d");
    draw(cx, &ws, (1200., 800.));
    cx.simulate_input("X");
    draw(cx, &ws, (1200., 800.));
    assert_eq!(body_text(&ws, cx, block), "X beta X");
    // One undo takes both replacements back, with the two carets in place.
    cx.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-z"
    } else {
        "ctrl-z"
    });
    draw(cx, &ws, (1200., 800.));
    assert_eq!(body_text(&ws, cx, block), "alpha beta alpha");
}

/// Alt+click adds a caret where it lands in code mode; typing replaces at both.
#[gpui::test]
fn code_mode_alt_click_adds_a_caret(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, "# N\n\none two\n");
    draw(cx, &ws, (1200., 800.));
    let (block, _) = text_block(&ws, cx);
    ws.update(cx, |_, cx| {
        let mut p = crate::settings::prefs();
        p.code_keys = true;
        crate::settings::set_prefs_for_test(p);
        cx.notify();
    });
    draw(cx, &ws, (1200., 800.));
    select_text(&ws, cx, block, 0, 0);
    draw(cx, &ws, (1200., 800.));
    let at = caret_point(&ws, cx, block, 4) + point(px(1.), px(6.));
    let alt = gpui::Modifiers {
        alt: true,
        ..Default::default()
    };
    cx.simulate_mouse_down(at, gpui::MouseButton::Left, alt);
    cx.simulate_mouse_up(at, gpui::MouseButton::Left, alt);
    draw(cx, &ws, (1200., 800.));
    cx.simulate_input("X");
    draw(cx, &ws, (1200., 800.));
    assert_eq!(body_text(&ws, cx, block), "Xone Xtwo");
}

// ===== QA 77 round 5: N2 (the Callout row under P3) and NF1 (stale source table) =====
//
// QA called the Thesis card an inline margin card. It is a document Callout: one `Item::Block`
// row, not a `MarginView`. These walk the same paint path: a held gap pushes P3's last row below
// its laid-out box, and a drag table built at 1000 must not be applied to the 1280 wrap.

/// The demo note's opening, P3, the Thesis Callout and the next heading. The Callout parses as
/// a real `BlockKind::Callout`, not a reader card.
const N2_NOTE: &str = "# N\n\nI have started to think that a street is a room without a ceiling. It has walls, which are the fronts of the buildings.\n\n## What makes a room\n\nA room is somewhere you are allowed to do nothing in particular. A corridor is not a room: you pass through it.\n\nPeople sit where there are places to sit, and they stay where other people are already staying. That is nearly the whole of Whyte, and I did not believe it until I tried the bench test on my own walk to the ferry.\n\n> [!NOTE] Thesis, one line\n> A street is good in proportion to the number of reasons it gives you to stand still.\n\n## Who is watching\n\nA street is watched by the people who use it, or it is not watched at all.\n";

fn block_starting_with(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    prefix: &str,
) -> delu_doc::model::BlockId {
    fn walk(blocks: &[delu_doc::model::Block], prefix: &str) -> Option<delu_doc::model::BlockId> {
        blocks.iter().find_map(|b| {
            let here = b.text.text.starts_with(prefix).then_some(b.id);
            here.or_else(|| walk(&b.children, prefix))
        })
    }
    ws.read_with(cx, |w, cx| {
        walk(
            &w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .core
                .doc
                .blocks,
            prefix,
        )
        .unwrap_or_else(|| panic!("no block starts with {prefix:?}"))
    })
}

fn callout_block(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> delu_doc::model::BlockId {
    fn walk(blocks: &[delu_doc::model::Block]) -> Option<delu_doc::model::BlockId> {
        blocks.iter().find_map(|b| {
            matches!(b.kind, delu_doc::model::BlockKind::Callout { .. })
                .then_some(b.id)
                .or_else(|| walk(&b.children))
        })
    }
    ws.read_with(cx, |w, cx| {
        walk(
            &w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .core
                .doc
                .blocks,
        )
        .expect("the note has a Callout")
    })
}

/// The Thesis card's first child line, whose painted glyphs follow the row if the card moves.
fn callout_child(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> delu_doc::model::BlockId {
    let id = callout_block(ws, cx);
    fn find(
        blocks: &[delu_doc::model::Block],
        id: delu_doc::model::BlockId,
    ) -> Option<&delu_doc::model::Block> {
        blocks
            .iter()
            .find_map(|b| (b.id == id).then_some(b).or_else(|| find(&b.children, id)))
    }
    ws.read_with(cx, |w, cx| {
        find(
            &w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .core
                .doc
                .blocks,
            id,
        )
        .and_then(|b| b.children.first())
        .expect("the Callout has a line")
        .id
    })
}

/// Lift "I have" from P1 and hold the gap in P3's `nearly` slot, with no pointer moves after it.
fn hold_run_into_p3(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    at: (f32, f32),
    source: delu_doc::model::BlockId,
    p3: delu_doc::model::BlockId,
) -> gpui::Point<gpui::Pixels> {
    let text = body_text(ws, cx, source);
    let run = text.find("I have ").expect("the carried words");
    select_text(ws, cx, source, run, run + 6);
    draw(cx, ws, at);
    let press = caret_point(ws, cx, source, run + 2) + point(px(2.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    let lift = caret_point(ws, cx, source, run + 6) + point(px(2.), px(6.));
    cx.simulate_mouse_move(lift, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
    draw(cx, ws, at);
    let slot = body_text(ws, cx, p3).find("nearly").expect("P3's slot");
    let pointer = caret_point(ws, cx, p3, slot) + point(px(2.), px(6.));
    cx.simulate_mouse_move(
        pointer,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, ws, at);
    assert!(text_drag_active(ws, cx), "the run is held");
    let target = ws
        .read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_drag_target_debug()
        })
        .expect("a drop slot");
    assert_eq!(target.block, p3, "the held gap is in P3");
    let (_, _, shift, _) = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .text_drag_spec_debug()
    });
    assert!(shift > 0., "the gap opens a row in P3: shift {shift}");
    pointer
}

/// No P3 row may paint into the Thesis card. The card is laid out (`block_bounds`) and drawn
/// with a paint-only `Shift`, so add that shift to its laid-out top and check the child line
/// actually moved with it, not just the arithmetic.
fn assert_clear_of_callout(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    p3: delu_doc::model::BlockId,
    callout: delu_doc::model::BlockId,
    child: delu_doc::model::BlockId,
    at: (f32, f32),
    what: &str,
) {
    assert_clear_of_callout_with(ws, cx, p3, callout, child, at, what, || {}, 314.);
}

/// `between` runs after the card's laid-out top is read and before the rows are
/// painted: the two reads a neighbouring test can come between.
#[allow(
    clippy::too_many_arguments,
    reason = "a test names each block it reads"
)]
fn assert_clear_of_callout_with(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    p3: delu_doc::model::BlockId,
    callout: delu_doc::model::BlockId,
    child: delu_doc::model::BlockId,
    at: (f32, f32),
    what: &str,
    between: impl FnOnce(),
    column_x: f32,
) {
    let column = cx
        .debug_bounds("page-text")
        .expect("the text column was painted");
    assert!(
        (f32::from(column.origin.x) - column_x).abs() <= 1.,
        "{what}: the column moved to {:?}",
        column.origin.x
    );
    let shift = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .text_reflow_shift_debug(callout)
    });
    let laid = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .block_bounds
            .borrow()
            .get(&callout)
            .copied()
            .expect("the Callout row was laid out")
    });
    let card_top = laid.top() + gpui::px(shift);
    between();
    let child_top = painted_glyphs_at(ws, cx, child, at)
        .into_iter()
        .map(|(_, r)| r.top())
        .min()
        .expect("the Callout line painted");
    assert!(
        child_top >= card_top + gpui::px(4.),
        "{what}: the card's line stayed at {child_top:?} with the card at {card_top:?}"
    );
    let bottom = painted_glyphs_at(ws, cx, p3, at)
        .into_iter()
        .map(|(_, r)| r.bottom())
        .max()
        .expect("P3 painted glyphs");
    assert!(
        bottom <= card_top + gpui::px(4.),
        "{what}: P3's last row paints at {bottom:?}, inside the card at {card_top:?}"
    );
}

#[gpui::test]
fn qa77_n2_held_gap_does_not_paint_p3_under_the_thesis_card(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_text(cx, N2_NOTE);
    draw(cx, &ws, (1000., 900.));
    let p1 = block_starting_with(&ws, cx, "I have started");
    let p3 = block_starting_with(&ws, cx, "People sit");
    let callout = callout_block(&ws, cx);
    let child = callout_child(&ws, cx);
    hold_run_into_p3(&ws, cx, (1000., 900.), p1, p3);
    frame(&ws, cx);
    assert_clear_of_callout(&ws, cx, p3, callout, child, (1000., 900.), "held at 1000");
    crate::design::motion::set_test_level(None);
}

/// The reviewer's probe D, kept: a test beside this one writes the look (the
/// palette's Zoom in wrote the real gate failure) between the card's laid-out
/// top and the painted rows. Its write must not reach this thread's look.
#[gpui::test]
fn qa77_n2_a_neighbouring_threads_size_cannot_move_the_held_gap(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_text(cx, N2_NOTE);
    draw(cx, &ws, (1000., 900.));
    let p1 = block_starting_with(&ws, cx, "I have started");
    let p3 = block_starting_with(&ws, cx, "People sit");
    let callout = callout_block(&ws, cx);
    let child = callout_child(&ws, cx);
    hold_run_into_p3(&ws, cx, (1000., 900.), p1, p3);
    frame(&ws, cx);
    assert_clear_of_callout_with(
        &ws,
        cx,
        p3,
        callout,
        child,
        (1000., 900.),
        "held at 1000 beside a neighbour",
        || {
            std::thread::spawn(|| crate::themes::set_doc_size("large"))
                .join()
                .expect("the neighbouring thread changes the size");
        },
        314.,
    );
    crate::design::motion::set_test_level(None);
}

#[gpui::test]
fn qa77_n2_held_gap_stays_clear_after_a_resize_round_trip(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_text(cx, N2_NOTE);
    draw(cx, &ws, (1000., 900.));
    let p1 = block_starting_with(&ws, cx, "I have started");
    let p3 = block_starting_with(&ws, cx, "People sit");
    let callout = callout_block(&ws, cx);
    let child = callout_child(&ws, cx);
    hold_run_into_p3(&ws, cx, (1000., 900.), p1, p3);
    forced_frame(cx, &ws, (1280., 900.));
    forced_frame(cx, &ws, (1000., 900.));
    assert_clear_of_callout(
        &ws,
        cx,
        p3,
        callout,
        child,
        (1000., 900.),
        "after the resize round trip",
    );
    crate::design::motion::set_test_level(None);
}

/// A card after an un-dragged P3 sits below its laid-out bottom; the fix must not move it globally.
#[gpui::test]
fn qa77_n2_without_a_drag_the_callout_is_clear(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_text(cx, N2_NOTE);
    draw(cx, &ws, (1000., 900.));
    let p3 = block_starting_with(&ws, cx, "People sit");
    let callout = callout_block(&ws, cx);
    let child = callout_child(&ws, cx);
    frame(&ws, cx);
    assert_clear_of_callout(&ws, cx, p3, callout, child, (1000., 900.), "no drag");
    crate::design::motion::set_test_level(None);
}

/// A wheel scroll with no drag: the rows after the Thesis card keep their
/// post-callout shift, so P3 does not paint under the card.
#[gpui::test]
fn qa77_n2_a_scroll_without_a_drag_keeps_p3_clear(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_text(cx, N2_NOTE);
    draw(cx, &ws, (1000., 900.));
    let p3 = block_starting_with(&ws, cx, "People sit");
    let callout = callout_block(&ws, cx);
    let child = callout_child(&ws, cx);
    cx.simulate_event(gpui::ScrollEvent {
        position: point(px(600.), px(500.)),
        delta: gpui::ScrollDelta::Pixels(point(px(0.), px(-140.))),
        modifiers: gpui::Modifiers::none(),
        touch_phase: gpui::TouchPhase::Moved,
        source: gpui::ScrollSource::Pointer,
    });
    draw(cx, &ws, (1000., 900.));
    assert_clear_of_callout(&ws, cx, p3, callout, child, (1000., 900.), "after a scroll");
    crate::design::motion::set_test_level(None);
}

/// The same scroll with the page's touch source.
#[gpui::test]
fn qa77_n2_a_touch_scroll_without_a_drag_keeps_p3_clear(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_text(cx, N2_NOTE);
    draw(cx, &ws, (1000., 900.));
    let p3 = block_starting_with(&ws, cx, "People sit");
    let callout = callout_block(&ws, cx);
    let child = callout_child(&ws, cx);
    cx.simulate_event(gpui::ScrollEvent {
        position: point(px(600.), px(500.)),
        delta: gpui::ScrollDelta::Pixels(point(px(0.), px(-140.))),
        modifiers: gpui::Modifiers::none(),
        touch_phase: gpui::TouchPhase::Moved,
        source: gpui::ScrollSource::Touch,
    });
    draw(cx, &ws, (1000., 900.));
    let column_x = cx
        .debug_bounds("page-text")
        .expect("the text column was painted")
        .origin
        .x;
    assert_clear_of_callout_with(
        &ws,
        cx,
        p3,
        callout,
        child,
        (1000., 900.),
        "after a touch scroll",
        || {},
        f32::from(column_x),
    );
    crate::design::motion::set_test_level(None);
}

/// NF1: a speculative table built at 1000 must not paint the 1280 wrap. The width change drops
/// it; the carried run and the drop slot survive, and the next pointer move rebuilds from the
/// editor's fresh layout.
#[gpui::test]
fn qa77_nf1_a_resize_drops_the_stale_source_table(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_text(cx, N2_NOTE);
    draw(cx, &ws, (1000., 900.));
    let p1 = block_starting_with(&ws, cx, "I have started");
    let p3 = block_starting_with(&ws, cx, "People sit");
    let pointer = hold_run_into_p3(&ws, cx, (1000., 900.), p1, p3);
    let (source_width, gap_width, _, slot) = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .text_drag_spec_debug()
    });
    let line = cx.debug_bounds("page-text").expect("the column");
    assert!(
        (source_width - f32::from(line.size.width)).abs() <= 1.
            && (gap_width - f32::from(line.size.width)).abs() <= 1.,
        "the tables were built at 1000: source {source_width}, gap {gap_width}, column {:?}",
        line.size.width
    );
    cx.simulate_resize(size(px(1280.), px(900.)));
    frame(&ws, cx);
    let (active, _, change, _) = reflow_state(&ws, cx);
    assert!(
        !active && change.is_none(),
        "the re-wrap must not own the held paint: {active}, {change:?}"
    );
    let line = cx.debug_bounds("page-text").expect("the column");
    assert!(
        (f32::from(line.origin.x) - 314.).abs() <= 1.,
        "the 1280 column is at 314: {:?}",
        line.origin.x
    );
    let (source_width, gap_width, _, after_slot) = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .text_drag_spec_debug()
    });
    assert!(
        source_width == 0. && gap_width == 0.,
        "the stale tables survived the resize: source {source_width}, gap {gap_width}"
    );
    assert_eq!(after_slot, slot, "the held slot survived the resize");
    let run_end = body_text(&ws, cx, p1)
        .find("I have ")
        .expect("the carried words")
        + 6;
    let left = painted_glyphs_at(&ws, cx, p1, (1280., 900.))
        .into_iter()
        .filter(|(i, _)| *i < run_end.saturating_sub(6) || *i >= run_end)
        .map(|(_, r)| r.origin.x)
        .min()
        .expect("P1 painted glyphs");
    assert!(
        left >= line.origin.x - px(1.),
        "P1 paints at {left:?}, left of the column {:?}",
        line.origin.x
    );
    cx.simulate_mouse_up(pointer, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1280., 900.));
    assert!(!text_drag_active(&ws, cx), "the drag ended");
    crate::design::motion::set_test_level(None);
}

/// A held drag at a stable width is the control: the per-unit deltas match that wrap.
#[gpui::test]
fn qa77_nf1_without_a_resize_p1_stays_in_the_column(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_text(cx, N2_NOTE);
    draw(cx, &ws, (1000., 900.));
    let p1 = block_starting_with(&ws, cx, "I have started");
    let p3 = block_starting_with(&ws, cx, "People sit");
    hold_run_into_p3(&ws, cx, (1000., 900.), p1, p3);
    let line = cx.debug_bounds("page-text").expect("the column");
    let run_end = body_text(&ws, cx, p1)
        .find("I have ")
        .expect("the carried words")
        + 6;
    let left = painted_glyphs_at(&ws, cx, p1, (1000., 900.))
        .into_iter()
        .filter(|(i, _)| *i < run_end.saturating_sub(6) || *i >= run_end)
        .map(|(_, r)| r.origin.x)
        .min()
        .expect("P1 painted glyphs");
    assert!(
        left >= line.origin.x - px(1.),
        "P1 paints at {left:?}, left of the column {:?}",
        line.origin.x
    );
    crate::design::motion::set_test_level(None);
}

/// Smart punctuation runs at every caret in code mode when the carets sit in
/// different blocks, and one undo takes both dashes back.
#[gpui::test]
fn code_mode_smart_punctuation_reaches_every_caret(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, "# N\n\nalpha\n\nbeta\n");
    draw(cx, &ws, (1200., 800.));
    let blocks = text_blocks(&ws, cx);
    assert_eq!(blocks.len(), 2, "two paragraphs: {blocks:?}");
    let (a, b) = (blocks[0].0, blocks[1].0);
    ws.update(cx, |_, cx| {
        let mut p = crate::settings::prefs();
        p.code_keys = true;
        crate::settings::set_prefs_for_test(p);
        cx.notify();
    });
    draw(cx, &ws, (1200., 800.));
    select_text(&ws, cx, a, 5, 5);
    draw(cx, &ws, (1200., 800.));
    let at = caret_point(&ws, cx, b, 4) + point(px(1.), px(6.));
    let alt = gpui::Modifiers {
        alt: true,
        ..Default::default()
    };
    cx.simulate_mouse_down(at, gpui::MouseButton::Left, alt);
    cx.simulate_mouse_up(at, gpui::MouseButton::Left, alt);
    draw(cx, &ws, (1200., 800.));
    cx.simulate_input("--");
    draw(cx, &ws, (1200., 800.));
    assert_eq!(body_text(&ws, cx, a), "alpha—");
    assert_eq!(body_text(&ws, cx, b), "beta—");
    // As with one caret (W5), the first undo gives the typed dashes back and
    // the second undoes the typing itself.
    let undo = if cfg!(target_os = "macos") {
        "cmd-z"
    } else {
        "ctrl-z"
    };
    cx.simulate_keystrokes(undo);
    draw(cx, &ws, (1200., 800.));
    assert_eq!(body_text(&ws, cx, a), "alpha--");
    assert_eq!(body_text(&ws, cx, b), "beta--");
    cx.simulate_keystrokes(undo);
    draw(cx, &ws, (1200., 800.));
    assert_eq!(body_text(&ws, cx, a), "alpha");
    assert_eq!(body_text(&ws, cx, b), "beta");
}

// ===== Backgrounds follow their glyphs (text drag and re-wrap) =====

/// What one frame painted as backgrounds, marks and strikes, and the last place each glyph was
/// painted: a frame's fills and its glyphs, never a mix of two frames.
#[allow(clippy::type_complexity)]
fn painted_frame(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> (
    Vec<(
        u64,
        &'static str,
        std::ops::Range<usize>,
        gpui::Bounds<gpui::Pixels>,
        f32,
    )>,
    Vec<(u64, usize, gpui::Bounds<gpui::Pixels>)>,
) {
    // One frame, after the page has settled: every fill and glyph in the probes comes from the
    // same paint, so two blocks' places can be compared. A frame replayed from the cached view
    // would walk no rows at all, hence the editor's own notify.
    ws.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    gpui::start_glyph_probe();
    crate::editor::text::deco_probe::start();
    cx.update(|window, cx| {
        window.simulate_next_frame(cx);
    });
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
    let mut fills: std::collections::HashMap<
        (u64, &'static str, std::ops::Range<usize>),
        gpui::Bounds<gpui::Pixels>,
    > = std::collections::HashMap::new();
    let mut inks: std::collections::HashMap<(u64, &'static str, std::ops::Range<usize>), f32> =
        std::collections::HashMap::new();
    for (block, kind, range, at, ink) in crate::editor::text::deco_probe::take() {
        fills.insert((block, kind, range.clone()), at);
        inks.insert((block, kind, range), ink);
    }
    let painted = fills
        .into_iter()
        .filter_map(|(key, at)| inks.get(&key).map(|ink| (key.0, key.1, key.2, at, *ink)))
        .collect();
    let mut last: std::collections::HashMap<
        (u64, usize),
        (u64, usize, gpui::Bounds<gpui::Pixels>),
    > = std::collections::HashMap::new();
    for (tag, index, origin, size) in gpui::take_glyph_probe() {
        if index == usize::MAX {
            continue;
        }
        last.insert((tag, index), (tag, index, gpui::Bounds::new(origin, size)));
    }
    (painted, last.into_values().collect())
}

/// A fill, mark or strike sits on a glyph: the glyph's origin (its ink's left, top) lies within
/// the rect horizontally, and its row is the rect's row (a fill left a line behind is 31 px off,
/// the glyph's own box is about 18 px below it).
fn glyph_sits_in(at: &gpui::Bounds<gpui::Pixels>, g: &gpui::Bounds<gpui::Pixels>) -> bool {
    let x = f32::from(g.left());
    let y = f32::from(g.top()) + 10.;
    let mid = f32::from(at.top()) + f32::from(at.size.height) / 2.;
    f32::from(at.left()) - 0.51 <= x && x <= f32::from(at.right()) + 0.51 && (y - mid).abs() <= 24.
}

/// Every painted background, mark and strike sits on the glyphs of its own byte range: it covers
/// at least one of them, every glyph centre lies inside it, and its middle is on their row (a
/// fill left behind by a moving row is a whole line away, ~31 px). Returns how many were checked.
fn assert_backgrounds_on_glyphs(
    painted: &[(
        u64,
        &'static str,
        std::ops::Range<usize>,
        gpui::Bounds<gpui::Pixels>,
        f32,
    )],
    glyphs: &[(u64, usize, gpui::Bounds<gpui::Pixels>)],
    what: &str,
) -> usize {
    let mut checked = 0;
    for (block, kind, range, at, ink) in painted {
        if *ink <= 0.02 {
            continue;
        }
        let here: Vec<(usize, &gpui::Bounds<gpui::Pixels>)> = glyphs
            .iter()
            .filter(|(b, i, _)| b == block && *i >= range.start && *i < range.end)
            .map(|(_, i, g)| (*i, g))
            .collect();
        assert!(
            !here.is_empty(),
            "{what}: a {kind} fill at {at:?} covers no glyph of {block:?} {range:?}"
        );
        for (i, g) in &here {
            assert!(
                glyph_sits_in(at, g),
                "{what}: {kind} {range:?} at {at:?} does not sit behind its glyph {i} at {:?}",
                g.origin
            );
        }
        checked += 1;
    }
    checked
}

/// Every glyph a wiki link carries has one of the block's wiki fills behind it: a chip that is
/// missing (the old `reflow.is_none()` gate) leaves its words bare.
fn assert_chips_cover_their_glyphs(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    painted: &[(
        u64,
        &'static str,
        std::ops::Range<usize>,
        gpui::Bounds<gpui::Pixels>,
        f32,
    )],
    glyphs: &[(u64, usize, gpui::Bounds<gpui::Pixels>)],
    what: &str,
) {
    let spans: Vec<(u64, std::ops::Range<usize>)> = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note is open").read(cx);
        e.core
            .units()
            .into_iter()
            .filter_map(|u| e.core.text_of(u.id).map(|t| (u.id, t)))
            .flat_map(|(id, t)| {
                t.spans()
                    .filter(|(_, m)| {
                        m.link
                            .as_deref()
                            .is_some_and(|l| l.starts_with("delu-wiki:"))
                    })
                    .map(|(r, _)| (id.0, r))
                    .collect::<Vec<_>>()
            })
            .collect()
    });
    assert!(!spans.is_empty(), "{what}: the note has wiki links");
    for (block, span) in spans {
        for (b, i, g) in glyphs {
            if *b != block || *i < span.start || *i >= span.end {
                continue;
            }
            assert!(
                painted.iter().any(|(pb, kind, range, at, _)| {
                    *kind == "wiki"
                        && *pb == block
                        && *i >= range.start
                        && *i < range.end
                        && glyph_sits_in(at, g)
                }),
                "{what}: the wiki glyph at {i} of {block:?} has no chip behind it at {:?}",
                g.center()
            );
        }
    }
}

/// A note with a paragraph above the gap, the gap's paragraph, one below it, and the run's source,
/// each carrying a note-link chip where asked.
const BACKGROUND_NOTE: &str = "# N\n\nAbove paragraph with [[An above chip]] and enough words to fill the line out fully.\n\nNobody is born seeing better than anybody else. See [[Learning to draw at thirty-four]] and then some more words here to fill the line.\n\nMiddle paragraph carrying [[A middle chip]] and enough words to wrap the line twice.\n\nI could not draw a bicycle at all this year, not once.\n";

#[gpui::test]
fn a_held_drag_keeps_every_background_behind_its_glyphs(cx: &mut TestAppContext) {
    use crate::design::motion;
    motion::set_test_level(Some(motion::Level::Playful));
    motion::freeze(Some(std::time::Duration::ZERO));
    let (ws, cx) = open_with_text(cx, BACKGROUND_NOTE);
    draw(cx, &ws, (1200., 900.));
    let blocks = text_blocks(&ws, cx);
    let (b, b_len) = blocks[1];
    let (d, _) = blocks[3];
    // At rest: every chip behind its words.
    let (painted, glyphs) = painted_frame(&ws, cx);
    let n = assert_backgrounds_on_glyphs(&painted, &glyphs, "at rest");
    assert!(n >= 3, "the note's three chips are painted at rest: {n}");
    assert_chips_cover_their_glyphs(&ws, cx, &painted, &glyphs, "at rest");
    // Lift a run from the last paragraph into the second, and hold it.
    select_text(&ws, cx, d, 0, 6);
    draw(cx, &ws, (1200., 900.));
    let press = caret_point(&ws, cx, d, 2) + point(px(1.), px(1.));
    let target = caret_point(&ws, cx, b, (b_len / 2).min(40));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        target,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1200., 900.));
    // Mid-glide: every word is partway across, and the rows below the gap move.
    motion::freeze(Some(std::time::Duration::from_millis(40)));
    draw(cx, &ws, (1200., 900.));
    let (painted, glyphs) = painted_frame(&ws, cx);
    let n = assert_backgrounds_on_glyphs(&painted, &glyphs, "mid-glide");
    assert!(n >= 3, "every chip is still painted mid-glide: {n}");
    assert_chips_cover_their_glyphs(&ws, cx, &painted, &glyphs, "mid-glide");
    // Held and settled: nothing runs, everything rests on its words.
    motion::freeze(Some(std::time::Duration::from_secs(2)));
    draw(cx, &ws, (1200., 900.));
    let (painted, glyphs) = painted_frame(&ws, cx);
    assert_backgrounds_on_glyphs(&painted, &glyphs, "held and settled");
    assert_chips_cover_their_glyphs(&ws, cx, &painted, &glyphs, "held and settled");
    cx.simulate_mouse_up(target, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1200., 900.));
    motion::freeze(None);
    motion::set_test_level(None);
}

#[gpui::test]
fn a_held_drag_moves_nested_rows_with_their_page_row(cx: &mut TestAppContext) {
    use crate::design::motion;
    use crate::editor::{take_row_lookups, take_spec_shifts};
    motion::set_test_level(Some(motion::Level::Playful));
    motion::freeze(Some(std::time::Duration::ZERO));
    let note = "# N\n\n| Above | [[A table chip]] |\n| --- | --- |\n| one | two |\n\n> A quote above.\n\n- a list item above\n  - nested above\n\n> [!note] Callout above\n> callout words above\n\nNobody is born seeing better than anybody else, and this line has enough words in it to wrap onto a second row.\n\n| Below | [[A table chip below]] |\n| --- | --- |\n| three | four |\n\n> A quote below.\n\n- a list item below\n  - nested below\n\n> [!note] Callout below\n> callout words below\n\nI could not draw a bicycle at all this year, not once.\n";
    let (ws, cx) = open_with_text(cx, note);
    draw(cx, &ws, (1200., 1500.));
    let texts: Vec<(delu_doc::model::BlockId, String)> = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        e.core
            .units()
            .into_iter()
            .filter(|u| u.text)
            .filter_map(|u| e.core.text_of(u.id).map(|t| (u.id, t.text.clone())))
            .collect()
    });
    let find = |start: &str| {
        texts
            .iter()
            .find(|(_, t)| t.starts_with(start))
            .map(|(id, _)| *id)
            .unwrap_or_else(|| panic!("no block starts with {start:?}"))
    };
    let target_block = find("Nobody is born");
    let source = find("I could not draw");
    let target_len = texts
        .iter()
        .find(|(id, _)| *id == target_block)
        .map_or(0, |(_, t)| t.len());
    select_text(&ws, cx, source, 0, 6);
    draw(cx, &ws, (1200., 1500.));
    let press = caret_point(&ws, cx, source, 2) + point(px(1.), px(1.));
    let target = caret_point(&ws, cx, target_block, target_len / 2);
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        target,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1200., 1500.));
    assert!(text_drag_active(&ws, cx), "the run is held");
    motion::freeze(Some(std::time::Duration::from_secs(2)));
    // A cached row replays its last frame without walking its cells: notify so the frame that
    // records the shifts paints every row.
    for _ in 0..3 {
        draw(cx, &ws, (1200., 1500.));
        ws.update(cx, |w, cx| {
            if let Some(ed) = &w.editor {
                ed.update(cx, |_, cx| cx.notify());
            }
        });
    }
    draw(cx, &ws, (1200., 1500.));
    // The shift each block's text and backgrounds are painted with: its page row's, handed down
    // to table cells, quotes, list items and callouts. Above the gap it is 0; below it moves.
    let shifts = take_spec_shifts();
    let mut above = 0;
    let mut below = 0;
    for (id, text) in &texts {
        let Some(shift) = shifts.get(id) else {
            continue;
        };
        if text.contains("above") {
            assert_eq!(
                *shift, 0.,
                "a nested block above the gap stays still: {id:?} {text:?} shifts {shift}"
            );
            above += 1;
        } else if text.contains("below") {
            assert!(
                *shift > 1.,
                "a nested block below the gap moves with its row: {id:?} {text:?} shifts {shift}"
            );
            below += 1;
        }
    }
    assert!(
        above >= 4 && below >= 4,
        "a table, a quote, a list item and a callout each side: {above} above, {below} below"
    );
    // One row, one lookup: the paint resolves each page row's shift once, not once per cell.
    take_row_lookups();
    draw(cx, &ws, (1200., 1500.));
    let lookups = take_row_lookups();
    assert!(
        lookups <= 6,
        "a held drag over nested rows walks the page {lookups} times in one frame (one resolve          of the gap's rows is 3; nothing per block or table cell)"
    );
    cx.simulate_mouse_up(target, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1200., 1500.));
    motion::freeze(None);
    motion::set_test_level(None);
}

// ===== Whole words with a line-change fade (glyph cascade v2, candidate B) =====
//
// A word moves as one paint unit on the re-wrap's spring, and a word that changes line fades by
// position: full ink on its old or its new row, at most 0.05 once a quarter row from both. The
// re-wrap and the text drag call the same `motion::ink_fade`, and those are walked on the paint
// tables at fixed motion times (glyph cascade v2 §7).

/// The fade law itself: full on either row, gone between them, never rising away from a row.
#[test]
fn an_ink_fade_is_full_on_its_rows_and_gone_between_them() {
    use crate::design::motion::ink_fade;
    let row = 31.;
    assert_eq!(ink_fade(0., 0., 31., row), 1., "full on the old row");
    assert_eq!(ink_fade(31., 0., 31., row), 1., "full on the new row");
    assert_eq!(ink_fade(0., 0., 0., row), 1., "a word that keeps its row");
    let mid = ink_fade(15.5, 0., 31., row);
    assert!(mid <= 0.05, "halfway between two rows: {mid}");
    assert!(
        [8., 12., 15.5, 18., 23.]
            .into_iter()
            .map(|y| ink_fade(y, 0., 31., row))
            .collect::<Vec<_>>()
            .windows(2)
            .all(|w| w[0] >= w[1]),
        "the ink only falls as a word leaves a row"
    );
    let quarter = ink_fade(7.75, 0., 31., row);
    assert!((0.04..=0.06).contains(&quarter), "a quarter row: {quarter}");
}

/// Every word's fade on the re-wrap's paint table at a fixed motion time, checked against the
/// shared law, plus the two limits §7 puts on whole words: full ink on the rows it is between and
/// at most 0.05 anywhere else.
fn assert_rewrap_fades(ws: &Entity<Workspace>, cx: &mut VisualTestContext, at_ms: u64) {
    use crate::design::motion::ink_fade;
    let blocks: Vec<delu_doc::model::BlockId> =
        text_blocks(ws, cx).into_iter().map(|(id, _)| id).collect();
    let mut seen = 0;
    for id in blocks {
        let units = ws.read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .reflow_units_debug(id)
        });
        for (range, by, opacity, y_old, y_new, lh, laid) in units {
            seen += 1;
            let y = laid + f32::from(by.y);
            let want = ink_fade(y, y_old, y_new, lh);
            assert!(
                (opacity - want).abs() < 1e-4,
                "{at_ms} ms: {range:?} paints ink {opacity} but the shared fade says {want} \
                 (y {y}, rows {y_old} and {y_new}, laid {laid}, by {:?}, lh {lh})",
                by.y
            );
            let off = (y - y_old).abs().min((y - y_new).abs());
            if off > 0.35 * lh {
                assert!(
                    opacity <= 0.05,
                    "{at_ms} ms: {range:?} is {off} px off both rows at ink {opacity} \
                     (y {y}, rows {y_old} and {y_new}, laid {laid}, lh {lh})"
                );
            }
            if (y - y_old).abs() < 0.01 || (y - y_new).abs() < 0.01 {
                assert!(
                    opacity >= 0.99,
                    "{at_ms} ms: {range:?} is on a row at ink {opacity}"
                );
            }
        }
    }
    assert!(seen > 0, "{at_ms} ms: the glide painted no words");
}

#[gpui::test]
fn a_rewrap_fades_line_changing_words_by_position(cx: &mut TestAppContext) {
    use crate::design::motion;
    let (ws, cx) = open_reflow_note(cx, 1440.);
    motion::freeze(Some(std::time::Duration::ZERO));
    draw(cx, &ws, (1000., 900.));
    for ms in [0u64, 16, 32, 48, 80, 120, 152] {
        motion::freeze(Some(std::time::Duration::from_millis(ms)));
        frame(&ws, cx);
        assert_rewrap_fades(&ws, cx, ms);
    }
    // The glides land on time on the table: nothing left, no ink under one.
    motion::freeze(Some(std::time::Duration::from_millis(168)));
    frame(&ws, cx);
    let (active, blocks, _, _) = reflow_state(&ws, cx);
    assert!(!active && blocks == 0, "the fade table outlived its 160 ms");
    // Off draws the new wrap at once: no table, so no ink under 1.
    motion::set_test_level(Some(motion::Level::Off));
    draw(cx, &ws, (1440., 900.));
    let (active, blocks, _, _) = reflow_state(&ws, cx);
    assert!(!active && blocks == 0, "Off kept a fade table");
    motion::set_test_level(None);
    motion::freeze(None);
}

/// A held drag's words, faded by the same law: at every fixed time the table's ink is the shared
/// function of the painted place, and §7's row limits hold.
fn assert_drag_fades(ws: &Entity<Workspace>, cx: &mut VisualTestContext, at_ms: u64) -> usize {
    use crate::design::motion::ink_fade;
    let blocks: Vec<delu_doc::model::BlockId> =
        text_blocks(ws, cx).into_iter().map(|(id, _)| id).collect();
    let mut seen = 0;
    for id in blocks {
        let units = ws.read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_drag_units_debug(id)
        });
        for (range, by, opacity, base, to, lh) in units {
            if opacity <= 0.001 {
                // The lifted run is hidden at its source; it carries no ink to fade.
                continue;
            }
            seen += 1;
            let y = base + f32::from(by.y);
            let want = ink_fade(y, base, to, lh);
            assert!(
                (opacity - want).abs() < 1e-4,
                "{at_ms} ms: {range:?} paints ink {opacity}, the shared fade says {want} \
                 (y {y}, rows {base} and {to})"
            );
            let off = (y - base).abs().min((y - to).abs());
            if off > 0.35 * lh {
                assert!(
                    opacity <= 0.05,
                    "{at_ms} ms: {range:?} is {off} px off both rows at ink {opacity} \
                     (y {y}, rows {base} and {to}, lh {lh})"
                );
            }
            if (y - base).abs() < 0.01 || (y - to).abs() < 0.01 {
                assert!(
                    opacity >= 0.99,
                    "{at_ms} ms: {range:?} is on a row at ink {opacity}"
                );
            }
        }
    }
    seen
}

#[gpui::test]
fn a_drag_fades_line_changing_words_by_position(cx: &mut TestAppContext) {
    use crate::design::motion;
    motion::set_test_level(Some(motion::Level::Playful));
    motion::freeze(Some(std::time::Duration::ZERO));
    let (ws, cx) = open_with_text(cx, BACKGROUND_NOTE);
    draw(cx, &ws, (1200., 900.));
    let blocks = text_blocks(&ws, cx);
    let (b, b_len) = blocks[1];
    let (d, _) = blocks[3];
    select_text(&ws, cx, d, 0, 6);
    draw(cx, &ws, (1200., 900.));
    let press = caret_point(&ws, cx, d, 2) + point(px(1.), px(1.));
    let target = caret_point(&ws, cx, b, (b_len / 2).min(40));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        target,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1200., 900.));
    assert!(text_drag_active(&ws, cx), "the run is held");
    for ms in [0u64, 16, 32, 48, 80, 120, 152] {
        motion::freeze(Some(std::time::Duration::from_millis(ms)));
        draw(cx, &ws, (1200., 900.));
        assert!(
            assert_drag_fades(&ws, cx, ms) > 0,
            "{ms} ms: no words painted"
        );
    }
    // The 450 ms deadline still lands the drag, and its table goes with it.
    motion::freeze(Some(std::time::Duration::from_millis(450)));
    draw(cx, &ws, (1200., 900.));
    assert!(
        !ws.read_with(cx, |w, cx| w
            .editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .text_drag_moving_debug()),
        "the 450 ms deadline snapped the drag"
    );
    cx.simulate_mouse_up(target, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1200., 900.));
    // Off is the static end state: the drop lands at once, no table.
    motion::set_test_level(Some(motion::Level::Off));
    motion::set_test_level(None);
    motion::freeze(None);
}

/// A retarget mid-glide carries the ink on from the painted value: the words keep their place and
/// their fade across the seam instead of flashing back to full ink.
#[gpui::test]
fn a_drag_retarget_keeps_the_ink_continuous(cx: &mut TestAppContext) {
    use crate::design::motion;
    motion::set_test_level(Some(motion::Level::Playful));
    motion::freeze(Some(std::time::Duration::ZERO));
    let (ws, cx) = open_with_text(cx, BACKGROUND_NOTE);
    draw(cx, &ws, (1200., 900.));
    let blocks = text_blocks(&ws, cx);
    let (b, b_len) = blocks[1];
    let (d, _) = blocks[3];
    select_text(&ws, cx, d, 0, 6);
    draw(cx, &ws, (1200., 900.));
    let press = caret_point(&ws, cx, d, 2) + point(px(1.), px(1.));
    let target = caret_point(&ws, cx, b, (b_len / 2).min(40));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        target,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    // Walk the clock frame by frame, as the fade test does: the springs step by the frozen
    // delta, so a jump of 40 ms in one frame would only spend the distance delays.
    for ms in [0u64, 8, 16, 24, 32, 40] {
        motion::freeze(Some(std::time::Duration::from_millis(ms)));
        draw(cx, &ws, (1200., 900.));
    }
    let ink = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| {
        let mut out: Vec<(u64, std::ops::Range<usize>, f32, f32)> = vec![];
        let ids: Vec<delu_doc::model::BlockId> =
            text_blocks(ws, cx).into_iter().map(|(id, _)| id).collect();
        for id in ids {
            for (range, by, opacity, base, _to, _lh) in ws.read_with(cx, |w, cx| {
                w.editor
                    .as_ref()
                    .expect("the note")
                    .read(cx)
                    .text_drag_units_debug(id)
            }) {
                if opacity <= 0.001 {
                    continue;
                }
                out.push((id.0, range, base + f32::from(by.y), opacity));
            }
        }
        out
    };
    let before = ink(&ws, cx);
    assert!(!before.is_empty(), "the held drag paints words");
    assert!(
        before.iter().any(|(_, _, _, ink)| *ink < 0.9),
        "the seam is crossed by a fading word: {:?}",
        before.iter().map(|(_, _, _, ink)| *ink).collect::<Vec<_>>()
    );
    // One word further: a new slot, the same clock. The next frame's ink is the shared law of
    // the painted place again, and a word that did not move keeps its ink (no flash to full).
    cx.simulate_mouse_move(
        target + point(px(70.), px(0.)),
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    motion::freeze(Some(std::time::Duration::from_millis(48)));
    draw(cx, &ws, (1200., 900.));
    assert_drag_fades(&ws, cx, 48);
    let after = ink(&ws, cx);
    let mut kept = 0;
    let mut steady = 0;
    for (block, range, y, opacity) in &before {
        let Some((_, _, ny, nink)) = after.iter().find(|(b, r, _, _)| b == block && r == range)
        else {
            continue;
        };
        kept += 1;
        if (ny - y).abs() <= 0.25 {
            steady += 1;
            assert!(
                (nink - opacity).abs() <= 0.05,
                "{block:?} {range:?} flashed ink {opacity} -> {nink} without moving"
            );
        }
    }
    assert!(kept >= 4, "the retarget kept {kept} words");
    assert!(steady >= 4, "the retarget held {steady} words still");
    cx.simulate_mouse_up(target, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1200., 900.));
    motion::freeze(None);
    motion::set_test_level(None);
}

/// F7: Back while holding cancels the drag and consumes the step; it does
/// not leave the editor (QA case 14).
#[gpui::test]
fn text_drag_back_while_holding_cancels_and_keeps_the_note(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, "# N\n\none two three four five\n");
    draw(cx, &ws, (1200., 800.));
    let (block, len) = text_block(&ws, cx);
    select_text(&ws, cx, block, 4, 13);
    draw(cx, &ws, (1200., 800.));
    let press = caret_point(&ws, cx, block, 6) + point(px(2.), px(6.));
    let target = caret_point(&ws, cx, block, len.saturating_sub(3)) + point(px(2.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        target,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1200., 800.));
    assert!(text_drag_active(&ws, cx), "the run is held");
    ws.update_in(cx, |w, window, cx| {
        w.go(crate::nav_history::Dir::Back, window, cx)
    });
    draw(cx, &ws, (1200., 800.));
    assert!(!text_drag_active(&ws, cx), "Back cancels the held drag");
    let (view, current) = ws.read_with(cx, |w, _| (w.view, w.current.clone()));
    assert_eq!(view, crate::app::View::Doc, "Back does not leave the note");
    assert!(current.is_some(), "the note is still open");
    cx.simulate_mouse_up(target, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    assert_eq!(
        body_text(&ws, cx, block),
        "one two three four five",
        "the release after Back makes no edit"
    );
}

/// Hold a run on the phone, then run the Android Back. The drag must be the
/// top layer on every one of Back's routes.
fn hold_a_phone_run(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> (delu_doc::model::BlockId, gpui::Point<gpui::Pixels>) {
    draw(cx, ws, (390., 844.));
    let (block, _) = text_block(ws, cx);
    select_text(ws, cx, block, 4, 13);
    draw(cx, ws, (390., 844.));
    let press = caret_point(ws, cx, block, 6) + point(px(2.), px(6.));
    cx.simulate_event(gpui::LongPressEvent {
        phase: gpui::TouchPhase::Started,
        start_position: press,
        position: press,
    });
    assert!(text_drag_active(ws, cx), "the long press holds the run");
    draw(cx, ws, (390., 844.));
    (block, press)
}

fn end_phone_run(cx: &mut VisualTestContext, press: gpui::Point<gpui::Pixels>) {
    cx.simulate_event(gpui::TouchEvent {
        id: gpui::TouchId(9),
        phase: gpui::TouchPhase::Ended,
        position: press,
        predicted_position: None,
        force: None,
    });
}

#[gpui::test]
fn android_back_while_holding_with_empty_history_stays_in_the_note(cx: &mut TestAppContext) {
    use crate::nav_history::{BackStep, Dir};
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_text(cx, "# N\n\none two three four five\n");
    let (block, press) = hold_a_phone_run(&ws, cx);
    ws.update_in(cx, |w, window, cx| {
        w.nav = Default::default();
        w.nav_here(cx);
        assert_eq!(w.android_back_step(window, cx), BackStep::Library);
        w.android_back(window, cx);
        assert_eq!(w.view, View::Doc, "Back leaves the note a held drag is in");
        assert!(
            w.nav.peek(Dir::Back, |_| true).is_none(),
            "the consumed Back added a history entry"
        );
    });
    assert!(!text_drag_active(&ws, cx), "Back cancels the run");
    end_phone_run(cx, press);
    draw(cx, &ws, (390., 844.));
    assert_eq!(
        body_text(&ws, cx, block),
        "one two three four five",
        "the release after Back made an edit"
    );
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

#[gpui::test]
fn android_back_while_holding_with_history_stays_in_the_note(cx: &mut TestAppContext) {
    use crate::nav_history::BackStep;
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_two_notes(cx);
    // A second note puts the first one behind it in the history.
    let second = ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .find(|e| Some(&e.id) != w.current.as_ref())
            .map(|e| e.id.clone())
            .expect("another note")
    });
    ws.update_in(cx, |w, window, cx| w.open(&second, window, cx));
    draw(cx, &ws, (390., 844.));
    let (block, press) = hold_a_phone_run(&ws, cx);
    let before = body_text(&ws, cx, block);
    let behind = ws.read_with(cx, |w, _| {
        w.nav.peek(crate::nav_history::Dir::Back, |_| true).cloned()
    });
    assert!(behind.is_some(), "opening the note left a place behind it");
    ws.update_in(cx, |w, window, cx| {
        assert_eq!(w.android_back_step(window, cx), BackStep::History);
        w.android_back(window, cx);
        assert_eq!(w.view, View::Doc, "Back stepped out of a held note");
        assert_eq!(
            w.nav.peek(crate::nav_history::Dir::Back, |_| true).cloned(),
            behind,
            "the consumed Back spent the history entry"
        );
    });
    assert!(!text_drag_active(&ws, cx), "Back cancels the run");
    end_phone_run(cx, press);
    draw(cx, &ws, (390., 844.));
    assert_eq!(
        body_text(&ws, cx, block),
        before,
        "the release made an edit"
    );
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

#[gpui::test]
fn android_back_while_holding_closes_no_layer(cx: &mut TestAppContext) {
    use crate::nav_history::BackStep;
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_text(cx, "# N\n\none two three four five\n");
    let (block, press) = hold_a_phone_run(&ws, cx);
    ws.update_in(cx, |w, window, cx| {
        w.doc_menu = true;
        assert_eq!(w.android_back_step(window, cx), BackStep::CloseLayer);
        w.android_back(window, cx);
        assert!(w.doc_menu, "Back closed the layer instead of the drag");
        assert_eq!(w.view, View::Doc, "Back left the note");
    });
    assert!(!text_drag_active(&ws, cx), "Back cancels the run");
    end_phone_run(cx, press);
    draw(cx, &ws, (390., 844.));
    assert_eq!(
        body_text(&ws, cx, block),
        "one two three four five",
        "the release under the layer made an edit"
    );
    ws.update_in(cx, |w, window, cx| {
        w.android_back(window, cx);
        assert!(!w.doc_menu, "the next Back closes the layer");
    });
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// X4/F8: a held run is its own selection indication; the touch handles and
/// bar hide while it moves.
#[gpui::test]
fn phone_held_text_drag_hides_the_selection_handles(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_text(cx, "# N\n\none two three four five\n");
    draw(cx, &ws, (390., 844.));
    let (block, _) = text_block(&ws, cx);
    select_text(&ws, cx, block, 4, 13);
    draw(cx, &ws, (390., 844.));
    assert!(cx.debug_bounds("hs").is_some(), "the start handle is drawn");
    assert!(cx.debug_bounds("he").is_some(), "the end handle is drawn");
    let press = caret_point(&ws, cx, block, 6) + point(px(2.), px(6.));
    cx.simulate_event(gpui::LongPressEvent {
        phase: gpui::TouchPhase::Started,
        start_position: press,
        position: press,
    });
    assert!(text_drag_active(&ws, cx), "the long press lifts the run");
    draw(cx, &ws, (390., 844.));
    assert!(
        cx.debug_bounds("hs").is_none(),
        "the start handle hides while the run moves"
    );
    assert!(
        cx.debug_bounds("he").is_none(),
        "the end handle hides while the run moves"
    );
    cx.simulate_event(gpui::TouchEvent {
        id: gpui::TouchId(4),
        phase: gpui::TouchPhase::Ended,
        position: press,
        predicted_position: None,
        force: None,
    });
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// QA F3: Esc, Cmd+Z, then the same drag again on a fresh note. The second
/// drag must land where the first would have (before "matters").
#[gpui::test]
fn text_drag_f3_escape_undo_then_the_same_drag_on_a_fresh_note(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Playful));
    const P1: &str = "When an adult says \"I can't draw\", they are reporting a rumour they heard about themselves at the age of nine. Somebody in the class could do horses. Everybody else concluded that drawing was a thing you either had or did not have, and went off to be good at something else.";
    const P2: &str = "Nobody is born seeing better than anybody else. Seeing, in the sense that matters for drawing, is a set of habits: measuring one thing against another, looking at the gap instead of the object, believing your eye over your idea. Habits are learned. [[Edwards — Drawing on the Right Side of the Brain|Edwards]] built a whole course on this and the before-and-after portraits in her book are the best argument I know.";
    let (ws, cx) = open_with_text(cx, &format!("# Talent is a rumour\n\n{P1}\n\n{P2}\n"));
    draw(cx, &ws, (1200., 800.));
    let blocks = text_blocks(&ws, cx);
    let (p2, _) = blocks[1];
    let text = body_text(&ws, cx, p2);
    let run_at = text.find("Habits are").expect("the run");
    let matters = text.find("matters").expect("the target word");
    let run = "Habits are".len();
    // The clean move's result, from the document itself.
    let want = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        let mut probe = delu_doc::editor::core::Core::new(e.core.doc.clone());
        probe
            .move_range(
                (
                    delu_doc::editor::core::Pos::new(p2, run_at),
                    delu_doc::editor::core::Pos::new(p2, run_at + run),
                ),
                delu_doc::editor::core::Pos::new(p2, matters),
            )
            .expect("the clean move");
        probe.text_of(p2).expect("the paragraph").text.clone()
    });
    let press = caret_point(&ws, cx, p2, run_at + 2) + point(px(1.), px(6.));
    let target = caret_point(&ws, cx, p2, matters) + point(px(-1.), px(6.));
    select_text(&ws, cx, p2, run_at, run_at + run);
    draw(cx, &ws, (1200., 800.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        target,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1200., 800.));
    assert!(text_drag_active(&ws, cx), "the first drag is held");
    // Esc, release, undo, exactly as the QA ran them (no frame in between).
    cx.simulate_keystrokes("escape");
    cx.simulate_mouse_up(target, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_keystrokes("cmd-z");
    // A click in the paragraph, then the same drag again.
    let click = caret_point(&ws, cx, p2, text.find("course").expect("a click spot"));
    cx.simulate_mouse_down(click, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_up(click, gpui::MouseButton::Left, gpui::Modifiers::none());
    select_text(&ws, cx, p2, run_at, run_at + run);
    draw(cx, &ws, (1200., 800.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        target,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1200., 800.));
    cx.simulate_mouse_up(target, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    assert_eq!(
        body_text(&ws, cx, p2),
        want,
        "the second drag lands where the first would"
    );
    crate::design::motion::set_test_level(None);
}
fn text_drag_visits_blocks(cx: &mut TestAppContext, level: crate::design::motion::Level) {
    crate::design::motion::set_test_level(Some(level));
    let (ws, cx) = open_with_text(
        cx,
        "# N\n\none two three four five\n\nsix seven eight nine ten\n\neleven twelve thirteen fourteen\n",
    );
    draw(cx, &ws, (1200., 800.));
    let blocks = text_blocks(&ws, cx);
    let (a, a_len) = blocks[0];
    let (b, b_len) = blocks[1];
    let (c, c_len) = blocks[2];
    select_text(&ws, cx, a, 4, 13);
    draw(cx, &ws, (1200., 800.));
    let press = caret_point(&ws, cx, a, 6) + point(px(2.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    for (block, len) in [(b, b_len), (c, c_len), (a, a_len), (c, c_len)] {
        let target = caret_point(&ws, cx, block, len.saturating_sub(3)) + point(px(2.), px(6.));
        cx.simulate_mouse_move(
            target,
            Some(gpui::MouseButton::Left),
            gpui::Modifiers::none(),
        );
        draw(cx, &ws, (1200., 800.));
        let gap = ws.read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_drag_gap_debug()
        });
        if block == a {
            // Back on the source paragraph the same-block preview owns the
            // frame again; the old cross-block carry closes its gap.
            let preview = ws.read_with(cx, |w, cx| {
                w.editor
                    .as_ref()
                    .expect("the note")
                    .read(cx)
                    .text_drag_preview_debug()
            });
            assert!(
                preview.is_some(),
                "returning to the source restarts the preview"
            );
            assert!(gap.is_none(), "the cross-block gap closes on the source");
        } else {
            assert_eq!(
                gap.as_ref().map(|(id, _)| *id),
                Some(block),
                "the one gap is in the block under the pointer"
            );
        }
        for _ in 0..8 {
            draw(cx, &ws, (1200., 800.));
        }
    }
    let target = caret_point(&ws, cx, c, c_len.saturating_sub(3)) + point(px(2.), px(6.));
    cx.simulate_mouse_move(
        target,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1200., 800.));
    for _ in 0..60 {
        draw(cx, &ws, (1200., 800.));
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    draw(cx, &ws, (1200., 800.));
    assert!(
        !ws.read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .text_drag_moving_debug()
        }),
        "the reflow settles on the final block"
    );
    cx.simulate_mouse_up(target, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    let c_text = body_text(&ws, cx, c);
    assert!(
        c_text.contains("two three"),
        "the drop follows the gap: {c_text:?}"
    );
    crate::design::motion::set_test_level(None);
}

#[gpui::test]
fn text_drag_visits_blocks_on_playful(cx: &mut TestAppContext) {
    text_drag_visits_blocks(cx, crate::design::motion::Level::Playful);
}

#[gpui::test]
fn text_drag_visits_blocks_on_gentle(cx: &mut TestAppContext) {
    text_drag_visits_blocks(cx, crate::design::motion::Level::Gentle);
}

#[gpui::test]
fn text_drag_visits_blocks_off(cx: &mut TestAppContext) {
    text_drag_visits_blocks(cx, crate::design::motion::Level::Off);
}

/// Item 3 of the phone QA: the two handles are the selection's ends, so dragging one moves that
/// knob with the finger and both sit on the selection after the release.
#[gpui::test]
fn phone_handles_follow_a_handle_drag_and_stay_after_it(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_text(
        cx,
        "# N\n\none two three four five six seven eight nine ten\n",
    );
    draw(cx, &ws, (390., 844.));
    let (block, _) = text_block(&ws, cx);
    let text = "one two three four five six seven eight nine ten";
    let four = text.find("four").expect("four") + 2;
    let ten = text.len();
    // A real long press on "four" selects it (the handles appear).
    let press = caret_point(&ws, cx, block, four) + point(px(2.), px(6.));
    cx.simulate_event(gpui::TouchEvent {
        id: gpui::TouchId(21),
        phase: gpui::TouchPhase::Started,
        position: press,
        predicted_position: None,
        force: None,
    });
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(600));
    cx.run_until_parked();
    cx.simulate_event(gpui::TouchEvent {
        id: gpui::TouchId(21),
        phase: gpui::TouchPhase::Ended,
        position: press,
        predicted_position: None,
        force: None,
    });
    draw(cx, &ws, (390., 844.));
    let knob = |cx: &mut VisualTestContext, id: &'static str| {
        let b = cx
            .debug_bounds(id)
            .unwrap_or_else(|| panic!("{id} is drawn"));
        point(b.left() + b.size.width / 2., b.top() + b.size.height / 2.)
    };
    let hs_before = knob(cx, "hs");
    let he_before = knob(cx, "he");
    // The end knob is dragged to "ten": its aim is the knob's height above the finger.
    let target_line = caret_point(&ws, cx, block, ten);
    let target = point(target_line.x, target_line.y + px(24.));
    cx.simulate_event(gpui::TouchEvent {
        id: gpui::TouchId(22),
        phase: gpui::TouchPhase::Started,
        position: he_before,
        predicted_position: None,
        force: None,
    });
    draw(cx, &ws, (390., 844.));
    cx.simulate_event(gpui::TouchEvent {
        id: gpui::TouchId(22),
        phase: gpui::TouchPhase::Moved,
        position: target,
        predicted_position: None,
        force: None,
    });
    draw(cx, &ws, (390., 844.));
    let selected = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .core
            .selected_text()
    });
    assert!(
        selected.ends_with("ten"),
        "the handle drag reached ten: {selected:?}"
    );
    let head = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .core
            .ordered()
            .1
    });
    let line_height = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        e.cache
            .borrow()
            .get(&head.block)
            .expect("the line")
            .line_height
    });
    let expected_end =
        caret_point(&ws, cx, block, head.offset) + point(px(0.), px(f32::from(line_height) + 8.));
    let he_held = knob(cx, "he");
    assert!(
        (f32::from(he_held.x) - f32::from(expected_end.x)).abs() <= 2.
            && (f32::from(he_held.y) - f32::from(expected_end.y)).abs() <= 2.,
        "the end knob follows the selection while held: knob={he_held:?} end={expected_end:?} selected={selected:?}"
    );
    assert_eq!(knob(cx, "hs"), hs_before, "the start knob stays at four");
    cx.simulate_event(gpui::TouchEvent {
        id: gpui::TouchId(22),
        phase: gpui::TouchPhase::Ended,
        position: target,
        predicted_position: None,
        force: None,
    });
    draw(cx, &ws, (390., 844.));
    let he_after = knob(cx, "he");
    assert!(
        (f32::from(he_after.x) - f32::from(expected_end.x)).abs() <= 2.
            && (f32::from(he_after.y) - f32::from(expected_end.y)).abs() <= 2.,
        "the end knob stays on the selection after the release: knob={he_after:?} end={expected_end:?}"
    );
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// Item 3 of the phone QA (020/021): a word selection is extended with the finger still down.
/// The knobs are the selection's ends, so they move with it — while held and after the release.
#[gpui::test]
fn phone_knobs_follow_a_long_press_extend_and_stay_after_it(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let body = "alpha bravo charlie delta echo foxtrot golf hotel india juliet kilo lima mike november tango uniform victor whiskey";
    let (ws, cx) = open_with_text(cx, &format!("# N\n\n{body}\n"));
    draw(cx, &ws, (390., 844.));
    let (block, _) = text_block(&ws, cx);
    let golf = body.find("golf").expect("golf") + 2;
    let tango = body.find("tango").expect("tango") + 3;
    let press = caret_point(&ws, cx, block, golf) + point(px(1.), px(6.));
    cx.simulate_event(gpui::TouchEvent {
        id: gpui::TouchId(41),
        phase: gpui::TouchPhase::Started,
        position: press,
        predicted_position: None,
        force: None,
    });
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(600));
    cx.run_until_parked();
    draw(cx, &ws, (390., 844.));
    let knob = |cx: &mut VisualTestContext, id: &'static str| {
        let b = cx
            .debug_bounds(id)
            .unwrap_or_else(|| panic!("{id} is drawn"));
        point(b.left() + b.size.width / 2., b.top() + b.size.height / 2.)
    };
    let hs_before = knob(cx, "hs");
    let he_before = knob(cx, "he");
    let target_line = caret_point(&ws, cx, block, tango);
    let target = point(target_line.x, target_line.y + px(6.));
    cx.simulate_event(gpui::TouchEvent {
        id: gpui::TouchId(41),
        phase: gpui::TouchPhase::Moved,
        position: target,
        predicted_position: None,
        force: None,
    });
    // A plain frame: the app's own loop draws only what was told it changed. A resize would
    // refresh the window and hide a layer that was never told its selection moved.
    plain_frame(cx);
    let (selected, head) = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        (e.core.selected_text(), e.core.ordered().1.offset)
    });
    assert!(
        selected.contains("tango"),
        "the held finger extended the selection: {selected:?}"
    );
    let lh = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        e.cache.borrow().get(&block).expect("the line").line_height
    });
    let expected_end = caret_point(&ws, cx, block, head) + point(px(0.), px(f32::from(lh) + 8.));
    let he_held = knob(cx, "he");
    assert!(
        (f32::from(he_held.x) - f32::from(expected_end.x)).abs() <= 2.
            && (f32::from(he_held.y) - f32::from(expected_end.y)).abs() <= 2.,
        "the end knob follows the extended selection while held: knob={he_held:?} end={expected_end:?} selected={selected:?}"
    );
    assert_eq!(knob(cx, "hs"), hs_before, "the start knob stays at golf");
    assert_ne!(he_before, he_held, "the end knob left golf");
    cx.simulate_event(gpui::TouchEvent {
        id: gpui::TouchId(41),
        phase: gpui::TouchPhase::Ended,
        position: target,
        predicted_position: None,
        force: None,
    });
    plain_frame(cx);
    let he_after = knob(cx, "he");
    assert!(
        (f32::from(he_after.x) - f32::from(expected_end.x)).abs() <= 2.
            && (f32::from(he_after.y) - f32::from(expected_end.y)).abs() <= 2.,
        "the end knob stays on the selection after the release: knob={he_after:?} end={expected_end:?}"
    );
    // The finger crosses the anchor: the knobs swap ends with the selection's order.
    ws.update(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").clone();
        e.update(cx, |e, cx| e.touch_collapse(cx));
    });
    cx.run_until_parked();
    let charlie = body.find("charlie").expect("charlie") + 2;
    let press = caret_point(&ws, cx, block, golf) + point(px(1.), px(6.));
    cx.simulate_event(gpui::TouchEvent {
        id: gpui::TouchId(42),
        phase: gpui::TouchPhase::Started,
        position: press,
        predicted_position: None,
        force: None,
    });
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(600));
    cx.run_until_parked();
    let target_line = caret_point(&ws, cx, block, charlie);
    let target = point(target_line.x, target_line.y + px(6.));
    cx.simulate_event(gpui::TouchEvent {
        id: gpui::TouchId(42),
        phase: gpui::TouchPhase::Moved,
        position: target,
        predicted_position: None,
        force: None,
    });
    plain_frame(cx);
    let (a, b) = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        let (a, b) = e.core.ordered();
        (a.offset, b.offset)
    });
    assert!(a < golf, "the selection crossed the anchor: {a}..{b}");
    let expected_start = caret_point(&ws, cx, block, a) + point(px(0.), px(8.) * -1.);
    let expected_end = caret_point(&ws, cx, block, b) + point(px(0.), px(f32::from(lh) + 8.0));
    let hs_cross = knob(cx, "hs");
    let he_cross = knob(cx, "he");
    assert!(
        (f32::from(hs_cross.x) - f32::from(expected_start.x)).abs() <= 2.
            && (f32::from(hs_cross.y) - f32::from(expected_start.y)).abs() <= 2.,
        "the start knob follows the crossed selection: knob={hs_cross:?} start={expected_start:?}"
    );
    assert!(
        (f32::from(he_cross.x) - f32::from(expected_end.x)).abs() <= 2.
            && (f32::from(he_cross.y) - f32::from(expected_end.y)).abs() <= 2.,
        "the end knob follows the crossed selection: knob={he_cross:?} end={expected_end:?}"
    );
    cx.simulate_event(gpui::TouchEvent {
        id: gpui::TouchId(42),
        phase: gpui::TouchPhase::Ended,
        position: target,
        predicted_position: None,
        force: None,
    });
    plain_frame(cx);
    let hs_after = knob(cx, "hs");
    assert!(
        (f32::from(hs_after.x) - f32::from(expected_start.x)).abs() <= 2.
            && (f32::from(hs_after.y) - f32::from(expected_start.y)).abs() <= 2.,
        "the crossed knobs stay after the release: knob={hs_after:?} start={expected_start:?}"
    );
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// Item 2 of the phone QA: a finger that goes down on the selected text and stays still lifts the
/// run at the long press, even inside a handle's 44 px square; one that moves first drags the
/// handle. The knob itself, or the square off the glyphs, is always the handle. Golf and a
/// two-letter word at the start, middle and end of a line, at 1x and 2.75x, by real touches.
#[gpui::test]
fn phone_a_still_finger_on_selected_text_lifts_it_inside_a_handle_square(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let lines = [
        ("golf", "golf alpha bravo charlie delta"),
        ("golf", "alpha bravo golf charlie delta"),
        ("golf", "alpha bravo charlie delta golf"),
        ("to", "to alpha bravo charlie delta"),
        ("to", "alpha bravo to charlie delta"),
        ("to", "alpha bravo charlie delta to"),
    ];
    for scale in [1.0f32, 2.75] {
        let note = format!(
            "# N\n\n{}\n",
            lines
                .iter()
                .map(|(_, line)| *line)
                .collect::<Vec<_>>()
                .join("\n\n")
        );
        let (ws, cx) = open_files(cx, &[(format!("word-{scale}"), note)]);
        cx.simulate_scale_factor_change(scale);
        draw(cx, &ws, (390., 844.));
        let selected_text = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| {
            ws.read_with(cx, |w, cx| {
                w.editor
                    .as_ref()
                    .expect("the note")
                    .read(cx)
                    .core
                    .selected_text()
            })
        };
        let touch = |cx: &mut VisualTestContext,
                     id: u64,
                     phase: gpui::TouchPhase,
                     position: gpui::Point<gpui::Pixels>| {
            cx.simulate_event(gpui::TouchEvent {
                id: gpui::TouchId(id),
                phase,
                position,
                predicted_position: None,
                force: None,
            });
        };
        let knob = |cx: &mut VisualTestContext, id: &'static str| {
            let b = cx
                .debug_bounds(id)
                .unwrap_or_else(|| panic!("{id} is drawn"));
            point(b.left() + b.size.width / 2., b.top() + b.size.height / 2.)
        };
        let mut id = 0u64;
        // A fresh selection for each gesture (setup only: the gestures themselves are touches).
        let collapse = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| {
            ws.update(cx, |w, cx| {
                let e = w.editor.as_ref().expect("the note").clone();
                e.update(cx, |e, cx| e.touch_collapse(cx));
            });
            cx.run_until_parked();
        };
        for (word, line) in lines {
            let block = block_with_text(&ws, cx, line);
            let at = line.find(word).expect("the word");
            let press = caret_point(&ws, cx, block, at + word.len() / 2) + point(px(1.), px(6.));
            let select = |cx: &mut VisualTestContext, id: u64| {
                touch(cx, id, gpui::TouchPhase::Started, press);
                cx.executor()
                    .advance_clock(std::time::Duration::from_millis(600));
                cx.run_until_parked();
                cx.simulate_event(gpui::TouchEvent {
                    id: gpui::TouchId(id),
                    phase: gpui::TouchPhase::Ended,
                    position: press,
                    predicted_position: None,
                    force: None,
                });
                draw(cx, &ws, (390., 844.));
            };
            // The word is selected: its handles are around it, their squares on the glyphs.
            collapse(&ws, cx);
            id += 1;
            select(cx, id);
            assert_eq!(selected_text(&ws, cx), word, "{scale} {line:?}: selected");
            // A still finger on the text inside the square is the lift's, after the delay.
            id += 1;
            touch(cx, id, gpui::TouchPhase::Started, press);
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(600));
            cx.run_until_parked();
            draw(cx, &ws, (390., 844.));
            assert!(
                text_drag_active(&ws, cx),
                "{scale} {line:?}: a still finger lifts inside the square"
            );
            assert!(
                cx.debug_bounds("hs").is_none() && cx.debug_bounds("he").is_none(),
                "{scale} {line:?}: a lifted run hides the handles"
            );
            touch(cx, id, gpui::TouchPhase::Ended, press);
            draw(cx, &ws, (390., 844.));
            assert!(
                !text_drag_active(&ws, cx),
                "{scale} {line:?}: the drop ends it"
            );
            assert_eq!(
                body_text(&ws, cx, block),
                line,
                "{scale} {line:?}: a still press and release changes nothing"
            );
            // Moving before the delay is the handle's: the selection changes, nothing lifts.
            collapse(&ws, cx);
            id += 1;
            select(cx, id);
            let later = caret_point(&ws, cx, block, at + word.len() + 3) + point(px(1.), px(6.));
            id += 1;
            touch(cx, id, gpui::TouchPhase::Started, press);
            touch(cx, id, gpui::TouchPhase::Moved, later);
            draw(cx, &ws, (390., 844.));
            assert!(
                !text_drag_active(&ws, cx),
                "{scale} {line:?}: a finger that moves first never lifts"
            );
            assert_ne!(
                selected_text(&ws, cx),
                word,
                "{scale} {line:?}: the move dragged a handle"
            );
            touch(cx, id, gpui::TouchPhase::Ended, later);
            draw(cx, &ws, (390., 844.));
            // The knob itself is the handle, however long it is held.
            collapse(&ws, cx);
            id += 1;
            select(cx, id);
            let knob_centre = knob(cx, "he");
            id += 1;
            touch(cx, id, gpui::TouchPhase::Started, knob_centre);
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(700));
            cx.run_until_parked();
            draw(cx, &ws, (390., 844.));
            assert!(
                !text_drag_active(&ws, cx),
                "{scale} {line:?}: a finger on the knob never lifts"
            );
            touch(cx, id, gpui::TouchPhase::Ended, knob_centre);
            draw(cx, &ws, (390., 844.));
            // Inside the square but off the glyphs is the handle too.
            collapse(&ws, cx);
            id += 1;
            select(cx, id);
            let off = knob(cx, "hs") + point(px(-18.), px(0.));
            id += 1;
            touch(cx, id, gpui::TouchPhase::Started, off);
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(700));
            cx.run_until_parked();
            draw(cx, &ws, (390., 844.));
            assert!(
                !text_drag_active(&ws, cx),
                "{scale} {line:?}: a finger in the square off the text never lifts"
            );
            touch(cx, id, gpui::TouchPhase::Ended, off);
            draw(cx, &ws, (390., 844.));
        }
        // Both handles of the two-letter word still drag: the selection's start and end move.
        let line = "alpha bravo to charlie delta";
        let block = block_with_text(&ws, cx, line);
        let at = line.find("to").expect("to");
        let press = caret_point(&ws, cx, block, at + 1) + point(px(1.), px(6.));
        for (id_base, edge) in [(90u64, "hs"), (96, "he")] {
            collapse(&ws, cx);
            let press2 = press;
            touch(cx, id_base, gpui::TouchPhase::Started, press2);
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(600));
            cx.run_until_parked();
            cx.simulate_event(gpui::TouchEvent {
                id: gpui::TouchId(id_base),
                phase: gpui::TouchPhase::Ended,
                position: press2,
                predicted_position: None,
                force: None,
            });
            draw(cx, &ws, (390., 844.));
            assert_eq!(selected_text(&ws, cx), "to", "{scale}: to is selected");
            let start = knob(cx, edge);
            let line_top = caret_point(&ws, cx, block, at);
            let (x, by) = if edge == "hs" {
                (caret_point(&ws, cx, block, at - 3).x, px(-24.))
            } else {
                (caret_point(&ws, cx, block, at + 4).x, px(24.))
            };
            let target = point(x, line_top.y + by);
            touch(cx, id_base + 1, gpui::TouchPhase::Started, start);
            touch(cx, id_base + 1, gpui::TouchPhase::Moved, target);
            draw(cx, &ws, (390., 844.));
            let (a, b) = ws.read_with(cx, |w, cx| {
                let e = w.editor.as_ref().expect("the note").read(cx);
                let (a, b) = e.core.ordered();
                (a.offset, b.offset)
            });
            assert!(
                (a < at || b > at + 2),
                "{scale}: the {edge} handle drags on a short word: {a}..{b} at {at}"
            );
            touch(cx, id_base + 1, gpui::TouchPhase::Ended, target);
            draw(cx, &ws, (390., 844.));
        }
        // The deferred lift is a whole drag: the same still finger moves the run and drops it.
        collapse(&ws, cx);
        let line = "alpha bravo to charlie delta";
        let block = block_with_text(&ws, cx, line);
        let at = line.find("to").expect("to");
        let press = caret_point(&ws, cx, block, at + 1) + point(px(1.), px(6.));
        // A long press selects the word first (its handles are then around it).
        touch(cx, 121, gpui::TouchPhase::Started, press);
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(600));
        cx.run_until_parked();
        touch(cx, 121, gpui::TouchPhase::Ended, press);
        draw(cx, &ws, (390., 844.));
        assert_eq!(selected_text(&ws, cx), "to", "{scale}: to is selected");
        // A second still finger inside its handle square lifts it.
        touch(cx, 120, gpui::TouchPhase::Started, press);
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(600));
        cx.run_until_parked();
        assert!(
            text_drag_active(&ws, cx),
            "{scale}: the still finger on the square lifted the run"
        );
        let end = caret_point(&ws, cx, block, line.len()) + point(px(1.), px(6.));
        touch(cx, 120, gpui::TouchPhase::Moved, end);
        draw(cx, &ws, (390., 844.));
        touch(cx, 120, gpui::TouchPhase::Ended, end);
        draw(cx, &ws, (390., 844.));
        assert_eq!(
            body_text(&ws, cx, block),
            "alpha bravo charlie delta to",
            "{scale}: the deferred lift dropped the run where the finger went"
        );
    }
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// A real touch (the recognizer runs, as on the phone), unlike `finger`'s synthesized drag.
fn phone_touch(
    cx: &mut VisualTestContext,
    id: u64,
    phase: gpui::TouchPhase,
    at: gpui::Point<gpui::Pixels>,
) {
    cx.simulate_event(gpui::TouchEvent {
        id: gpui::TouchId(id),
        phase,
        position: at,
        predicted_position: None,
        force: None,
    });
}

/// A real finger dragging the drawer sideways: GPUI's recognizer turns these raw touches into
/// the phased scroll events the drawer receives on a phone. Its scroll events carry the touch's
/// start position, so the gesture stays over a drawer that follows the finger. `pause` makes the
/// release a slow drag (settle by distance); zero makes it a flick (settle by velocity).
fn drawer_swipe(
    cx: &mut VisualTestContext,
    id: u64,
    from: f32,
    to: f32,
    y: f32,
    pause: std::time::Duration,
) {
    phone_touch(cx, id, gpui::TouchPhase::Started, point(px(from), px(y)));
    const STEPS: usize = 6;
    for step in 1..=STEPS {
        if !pause.is_zero() {
            std::thread::sleep(pause);
        }
        let x = from + (to - from) * step as f32 / STEPS as f32;
        phone_touch(cx, id, gpui::TouchPhase::Moved, point(px(x), px(y)));
    }
    if !pause.is_zero() {
        std::thread::sleep(pause);
    }
    phone_touch(cx, id, gpui::TouchPhase::Ended, point(px(to), px(y)));
}

/// The note and the press the jitter tests share: "golf" selected in the middle of a long line.
fn phone_jitter_setup(
    cx: &mut TestAppContext,
    scale: f32,
) -> (
    Entity<Workspace>,
    &mut VisualTestContext,
    delu_doc::model::BlockId,
    String,
) {
    let line = "alpha bravo charlie delta golf hotel india juliet kilo lima mike november tango";
    let (ws, cx) = open_files(
        cx,
        &[(format!("jitter-{scale}"), format!("# N\n\n{line}\n"))],
    );
    cx.simulate_scale_factor_change(scale);
    draw(cx, &ws, (390., 844.));
    let (block, _) = text_block(&ws, cx);
    let at = line.find("golf").expect("golf") + 2;
    let press = caret_point(&ws, cx, block, at) + point(px(1.), px(6.));
    phone_touch(cx, 300, gpui::TouchPhase::Started, press);
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(600));
    cx.run_until_parked();
    phone_touch(cx, 300, gpui::TouchPhase::Ended, press);
    draw(cx, &ws, (390., 844.));
    assert_eq!(
        ws.read_with(cx, |w, cx| w
            .editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .core
            .selected_text()),
        "golf",
        "{scale}: the word is selected first"
    );
    (ws, cx, block, line.to_owned())
}

/// The selection's two ends, to prove jitter never moved it.
fn phone_selection(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> (crate::editor::core::Pos, crate::editor::core::Pos) {
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        (e.core.sel.anchor, e.core.sel.head)
    })
}

/// The owner's phone case: a finger is never still. 1–3 px of jitter in both axes during the
/// 500 ms must not take the handle; the lift comes, the selection never moved, and the run then
/// moves as it does after any long press.
#[gpui::test]
fn phone_jitter_inside_the_slop_still_lifts_and_leaves_the_selection_alone(
    cx: &mut TestAppContext,
) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    for scale in [1.0f32, 2.75] {
        let (ws, cx, block, line) = phone_jitter_setup(cx, scale);
        let press = caret_point(&ws, cx, block, line.find("golf").expect("golf") + 2)
            + point(px(1.), px(6.));
        let before = phone_selection(&ws, cx);
        phone_touch(cx, 301, gpui::TouchPhase::Started, press);
        let jitter = [
            (2., 0.),
            (1., 3.),
            (3., 1.),
            (-2., 2.),
            (2., -1.),
            (1., 1.),
            (-1., -2.),
            (2., 2.),
        ];
        for (dx, dy) in jitter {
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(50));
            phone_touch(
                cx,
                301,
                gpui::TouchPhase::Moved,
                press + point(px(dx), px(dy)),
            );
            assert!(
                !text_drag_active(&ws, cx),
                "{scale}: jitter does not lift before the delay"
            );
            assert_eq!(
                phone_selection(&ws, cx),
                before,
                "{scale}: jitter inside the slop never moved the selection"
            );
        }
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(250));
        cx.run_until_parked();
        draw(cx, &ws, (390., 844.));
        assert!(
            text_drag_active(&ws, cx),
            "{scale}: the lift comes through the jitter"
        );
        assert_eq!(
            phone_selection(&ws, cx),
            before,
            "{scale}: the lift never moved the selection"
        );
        // The lifted run follows the finger, as after any long press.
        let end = caret_point(&ws, cx, block, line.len()) + point(px(1.), px(6.));
        phone_touch(cx, 301, gpui::TouchPhase::Moved, end);
        draw(cx, &ws, (390., 844.));
        phone_touch(cx, 301, gpui::TouchPhase::Ended, end);
        draw(cx, &ws, (390., 844.));
        assert_ne!(
            body_text(&ws, cx, block),
            line,
            "{scale}: the deferred lift is a whole drag"
        );
    }
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// A slow drift that stays under the slop is still a still finger: the lift comes.
#[gpui::test]
fn phone_a_drift_under_the_slop_still_lifts(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    for scale in [1.0f32, 2.75] {
        let (ws, cx, block, line) = phone_jitter_setup(cx, scale);
        let press = caret_point(&ws, cx, block, line.find("golf").expect("golf") + 2)
            + point(px(1.), px(6.));
        let before = phone_selection(&ws, cx);
        phone_touch(cx, 310, gpui::TouchPhase::Started, press);
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(200));
        phone_touch(
            cx,
            310,
            gpui::TouchPhase::Moved,
            press + point(px(5.), px(4.)),
        );
        assert_eq!(
            phone_selection(&ws, cx),
            before,
            "{scale}: a sub-slop drift never moved the selection"
        );
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(400));
        cx.run_until_parked();
        draw(cx, &ws, (390., 844.));
        assert!(
            text_drag_active(&ws, cx),
            "{scale}: a drift under 8 px still lifts"
        );
        phone_touch(cx, 310, gpui::TouchPhase::Ended, press);
        draw(cx, &ws, (390., 844.));
    }
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// Past the slop the handle takes over from where the finger is, and the lift never happens.
#[gpui::test]
fn phone_a_move_past_the_slop_drags_the_handle_and_no_lift_follows(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    for scale in [1.0f32, 2.75] {
        let (ws, cx, block, line) = phone_jitter_setup(cx, scale);
        let at = line.find("golf").expect("golf");
        let press = caret_point(&ws, cx, block, at + 2) + point(px(1.), px(6.));
        let far = caret_point(&ws, cx, block, at + 6) + point(px(1.), px(6.));
        phone_touch(cx, 320, gpui::TouchPhase::Started, press);
        phone_touch(cx, 320, gpui::TouchPhase::Moved, far);
        draw(cx, &ws, (390., 844.));
        assert!(
            !text_drag_active(&ws, cx),
            "{scale}: past the slop the handle has the press"
        );
        assert_ne!(
            ws.read_with(cx, |w, cx| w
                .editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .core
                .selected_text()),
            "golf",
            "{scale}: the handle drag moved the selection"
        );
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(700));
        cx.run_until_parked();
        draw(cx, &ws, (390., 844.));
        assert!(
            !text_drag_active(&ws, cx),
            "{scale}: no lift comes after the handle took over"
        );
        phone_touch(cx, 320, gpui::TouchPhase::Ended, far);
        draw(cx, &ws, (390., 844.));
    }
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// Jitter and a release before the delay: the handle never moved and nothing was edited.
#[gpui::test]
fn phone_jitter_and_release_before_the_delay_changes_nothing(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    for scale in [1.0f32, 2.75] {
        let (ws, cx, block, line) = phone_jitter_setup(cx, scale);
        let press = caret_point(&ws, cx, block, line.find("golf").expect("golf") + 2)
            + point(px(1.), px(6.));
        let before = phone_selection(&ws, cx);
        phone_touch(cx, 330, gpui::TouchPhase::Started, press);
        for (dx, dy) in [(2., 1.), (-1., 2.), (3., -1.)] {
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(60));
            phone_touch(
                cx,
                330,
                gpui::TouchPhase::Moved,
                press + point(px(dx), px(dy)),
            );
        }
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(100));
        phone_touch(cx, 330, gpui::TouchPhase::Ended, press);
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(600));
        cx.run_until_parked();
        draw(cx, &ws, (390., 844.));
        assert!(!text_drag_active(&ws, cx), "{scale}: no late lift");
        assert_eq!(body_text(&ws, cx, block), line, "{scale}: no edit");
        assert_eq!(
            phone_selection(&ws, cx),
            before,
            "{scale}: the selection did not move"
        );
    }
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// Back during a jittered lift: no edit when the finger moves and lifts, and the next press still
/// selects a word.
#[gpui::test]
fn phone_back_during_a_jittered_lift_leaves_no_edit_and_the_next_press_works(
    cx: &mut TestAppContext,
) {
    use crate::app::View;
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    for scale in [1.0f32, 2.75] {
        let (ws, cx, block, line) = phone_jitter_setup(cx, scale);
        let press = caret_point(&ws, cx, block, line.find("golf").expect("golf") + 2)
            + point(px(1.), px(6.));
        phone_touch(cx, 340, gpui::TouchPhase::Started, press);
        for (dx, dy) in [(2., 1.), (-2., 2.), (1., -2.)] {
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(60));
            phone_touch(
                cx,
                340,
                gpui::TouchPhase::Moved,
                press + point(px(dx), px(dy)),
            );
        }
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(400));
        cx.run_until_parked();
        draw(cx, &ws, (390., 844.));
        assert!(text_drag_active(&ws, cx), "{scale}: the lift is up");
        ws.update_in(cx, |w, window, cx| {
            w.nav = Default::default();
            w.nav_here(cx);
            w.android_back(window, cx);
            assert_eq!(w.view, View::Doc, "Back cancels the run, not the note");
        });
        let end = caret_point(&ws, cx, block, line.len()) + point(px(1.), px(6.));
        phone_touch(cx, 340, gpui::TouchPhase::Moved, end);
        phone_touch(cx, 340, gpui::TouchPhase::Ended, end);
        draw(cx, &ws, (390., 844.));
        assert_eq!(
            body_text(&ws, cx, block),
            line,
            "{scale}: the release after Back made no edit"
        );
        // The next press still selects a word.
        ws.update(cx, |w, cx| {
            let e = w.editor.as_ref().expect("the note").clone();
            e.update(cx, |e, cx| e.touch_collapse(cx));
        });
        cx.run_until_parked();
        draw(cx, &ws, (390., 844.));
        let charlie = caret_point(&ws, cx, block, line.find("charlie").expect("charlie") + 2)
            + point(px(1.), px(6.));
        phone_touch(cx, 341, gpui::TouchPhase::Started, charlie);
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(600));
        cx.run_until_parked();
        phone_touch(cx, 341, gpui::TouchPhase::Ended, charlie);
        draw(cx, &ws, (390., 844.));
        assert_eq!(
            ws.read_with(cx, |w, cx| w
                .editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .core
                .selected_text()),
            "charlie",
            "{scale}: the next press selects its word"
        );
    }
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// A second finger or a cancelled touch while the lift is armed: the timer never lifts late.
#[gpui::test]
fn phone_a_second_finger_or_cancel_while_the_lift_is_armed_never_lifts(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    for scale in [1.0f32, 2.75] {
        for cancel in [false, true] {
            let (ws, cx, block, line) = phone_jitter_setup(cx, scale);
            let press = caret_point(&ws, cx, block, line.find("golf").expect("golf") + 2)
                + point(px(1.), px(6.));
            phone_touch(cx, 350, gpui::TouchPhase::Started, press);
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(80));
            phone_touch(
                cx,
                350,
                gpui::TouchPhase::Moved,
                press + point(px(2.), px(1.)),
            );
            if cancel {
                phone_touch(cx, 350, gpui::TouchPhase::Cancelled, press);
            } else {
                // A second finger: the recognizer cancels the first touch's drag for the pinch.
                phone_touch(
                    cx,
                    351,
                    gpui::TouchPhase::Started,
                    press + point(px(90.), px(60.)),
                );
            }
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(600));
            cx.run_until_parked();
            draw(cx, &ws, (390., 844.));
            assert!(
                !text_drag_active(&ws, cx),
                "{scale} cancel={cancel}: no late lift"
            );
            assert_eq!(body_text(&ws, cx, block), line, "no edit");
            phone_touch(cx, 350, gpui::TouchPhase::Ended, press);
            if !cancel {
                phone_touch(
                    cx,
                    351,
                    gpui::TouchPhase::Ended,
                    press + point(px(90.), px(60.)),
                );
            }
            draw(cx, &ws, (390., 844.));
        }
    }
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// A held frame's glyphs by index, so list order (a HashMap's) never decides a comparison.
fn glyph_map(
    glyphs: Vec<(usize, gpui::Bounds<gpui::Pixels>)>,
) -> std::collections::HashMap<usize, gpui::Bounds<gpui::Pixels>> {
    glyphs.into_iter().collect()
}

/// Home run cases: a word at the start, middle and end of a line (the end is the owner's golf at
/// a line end), the first and last word of a paragraph, a list item, and a run that wraps two
/// lines. Each is (the block's own text to find, the run inside it).
const HOME_CASES: [(&str, &str); 7] = [
    ("golf alpha bravo charlie delta", "golf"),
    ("alpha bravo golf charlie delta", "golf"),
    ("alpha bravo charlie delta golf", "golf"),
    (
        "matters for drawing, is a set of habits: measuring one thing against another, looking at the gap",
        "matters",
    ),
    (
        "matters for drawing, is a set of habits: measuring one thing against another, looking at the gap",
        "gap",
    ),
    (
        "matters for drawing, is a set of habits: measuring one thing against another, looking at the gap",
        "matters for drawing, is a set of habits: measuring one thing against another, looking at the gap",
    ),
    ("tango alpha bravo charlie", "tango"),
];

fn home_note() -> String {
    "# Home\n\ngolf alpha bravo charlie delta\n\nalpha bravo golf charlie delta\n\nalpha bravo charlie delta golf\n\nmatters for drawing, is a set of habits: measuring one thing against another, looking at the gap\n\n- [ ] tango alpha bravo charlie\n".to_owned()
}

/// Lift a selected run with a real touch long press, jitter it inside the slop and release at
/// home: the text, the selection and the undo history are exactly as before, and every held
/// frame is the original paragraph's glyphs. At 390 (1x and 2.75x); all motion levels for the
/// first case.
#[gpui::test]
fn phone_home_lift_with_jitter_changes_nothing(cx: &mut TestAppContext) {
    use crate::design::motion::{self, Level};
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let layouts = [(390.0f32, 1.0f32), (390., 2.75)];
    for (width, scale) in layouts {
        let (ws, cx) = open_files(cx, &[(format!("home-{scale}"), home_note())]);
        cx.simulate_scale_factor_change(scale);
        draw(cx, &ws, (width, 844.));
        let cases: [(&str, &str, Level); 9] = [
            (HOME_CASES[0].0, HOME_CASES[0].1, Level::Off),
            (HOME_CASES[0].0, HOME_CASES[0].1, Level::Gentle),
            (HOME_CASES[0].0, HOME_CASES[0].1, Level::Playful),
            (HOME_CASES[1].0, HOME_CASES[1].1, Level::Off),
            (HOME_CASES[2].0, HOME_CASES[2].1, Level::Off),
            (HOME_CASES[3].0, HOME_CASES[3].1, Level::Off),
            (HOME_CASES[4].0, HOME_CASES[4].1, Level::Off),
            (HOME_CASES[5].0, HOME_CASES[5].1, Level::Off),
            (HOME_CASES[6].0, HOME_CASES[6].1, Level::Off),
        ];
        for (i, (needle, run, level)) in cases.iter().enumerate() {
            motion::set_test_level(Some(*level));
            draw(cx, &ws, (width, 844.));
            let block = block_with_text(&ws, cx, needle);
            let line = body_text(&ws, cx, block);
            let at = line
                .find(run)
                .unwrap_or_else(|| panic!("case {i}: {run:?}"));
            select_text(&ws, cx, block, at, at + run.len());
            draw(cx, &ws, (width, 844.));
            let before = glyph_map(painted_glyphs_at(&ws, cx, block, (width, 844.)));
            let sel = ws.read_with(cx, |w, cx| {
                let e = w.editor.as_ref().expect("the note").read(cx);
                (e.core.sel.anchor, e.core.sel.head)
            });
            let press = caret_point(&ws, cx, block, at + 1) + point(px(1.), px(6.));
            phone_touch(cx, 700 + i as u64, gpui::TouchPhase::Started, press);
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(600));
            cx.run_until_parked();
            draw(cx, &ws, (width, 844.));
            assert!(
                text_drag_active(&ws, cx),
                "case {i} {run:?}: the long press lifts"
            );
            ws.read_with(cx, |w, cx| {
                let e = w.editor.as_ref().expect("the note").read(cx);
                assert_eq!(
                    e.text_drag_preview_home_debug(),
                    Some(true),
                    "case {i} {run:?}: the run's own place is home"
                );
                assert_eq!(
                    e.text_drag_target_debug(),
                    None,
                    "case {i}: home is not a move"
                );
            });
            // A real finger is never still: jitter inside the slop stays home.
            for (dx, dy) in [(2., 1.), (-1., 2.), (2., -2.), (1., 1.)] {
                cx.executor()
                    .advance_clock(std::time::Duration::from_millis(40));
                phone_touch(
                    cx,
                    700 + i as u64,
                    gpui::TouchPhase::Moved,
                    press + point(px(dx), px(dy)),
                );
            }
            draw(cx, &ws, (width, 844.));
            assert_eq!(
                glyph_map(painted_glyphs_at(&ws, cx, block, (width, 844.))),
                before,
                "case {i} {run:?}: every held frame is the original paragraph by glyph"
            );
            phone_touch(
                cx,
                700 + i as u64,
                gpui::TouchPhase::Ended,
                press + point(px(1.), px(1.)),
            );
            draw(cx, &ws, (width, 844.));
            assert!(
                !text_drag_active(&ws, cx),
                "case {i}: the drop ends the drag"
            );
            assert_eq!(
                body_text(&ws, cx, block),
                line,
                "case {i} {run:?}: a release at home edits nothing"
            );
            ws.read_with(cx, |w, cx| {
                let e = w.editor.as_ref().expect("the note").read(cx);
                assert_eq!(
                    (e.core.sel.anchor, e.core.sel.head),
                    sel,
                    "case {i} {run:?}: the selection is as before"
                );
            });
            let undone = ws.update(cx, |w, cx| {
                let Some(ed) = w.editor.clone() else {
                    return false;
                };
                ed.update(cx, |e, _| e.core.undo())
            });
            assert!(!undone, "case {i} {run:?}: home left no undo step");
            assert_eq!(
                glyph_map(painted_glyphs_at(&ws, cx, block, (width, 844.))),
                before,
                "case {i}: nothing moved"
            );
        }
        motion::set_test_level(None);
    }
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// A mouse lift with a sub-slop move is home too: the run is held at its own place and the
/// release edits nothing. At 1440 and 390 (1x and 2.75x).
#[gpui::test]
fn mouse_home_lift_with_a_sub_slop_move_changes_nothing(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    for (width, scale) in [(1440.0f32, 1.0f32), (390., 1.0), (390., 2.75)] {
        let (ws, cx) = open_files(cx, &[(format!("home-mouse-{scale}"), home_note())]);
        cx.simulate_scale_factor_change(scale);
        draw(cx, &ws, (width, 900.));
        let block = block_with_text(&ws, cx, HOME_CASES[1].0);
        let line = body_text(&ws, cx, block);
        let at = line.find("golf").expect("golf");
        select_text(&ws, cx, block, at, at + 4);
        draw(cx, &ws, (width, 900.));
        let before = glyph_map(painted_glyphs_at(&ws, cx, block, (width, 900.)));
        let press = caret_point(&ws, cx, block, at + 1) + point(px(1.), px(6.));
        cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
        // Past ARM_PX, inside the shared 8 px home slop: the lift is home.
        cx.simulate_mouse_move(
            press + point(px(5.), px(2.)),
            Some(gpui::MouseButton::Left),
            gpui::Modifiers::none(),
        );
        draw(cx, &ws, (width, 900.));
        assert!(text_drag_active(&ws, cx), "{scale}: the mouse lift is out");
        ws.read_with(cx, |w, cx| {
            let e = w.editor.as_ref().expect("the note").read(cx);
            assert_eq!(
                e.text_drag_preview_home_debug(),
                Some(true),
                "{scale}: a sub-slop move lifts at home"
            );
            assert_eq!(
                e.text_drag_target_debug(),
                None,
                "{scale}: home is not a move"
            );
            assert_eq!(
                e.text_drag_preview_texts_debug()
                    .map(|(_, _, t, _)| t.plain_text()),
                Some(line.clone()),
                "{scale}: the held paragraph is the document's own"
            );
        });
        assert_eq!(
            glyph_map(painted_glyphs_at(&ws, cx, block, (width, 900.))),
            before,
            "{scale}: the held frame is the original by glyph"
        );
        cx.simulate_mouse_up(
            press + point(px(5.), px(2.)),
            gpui::MouseButton::Left,
            gpui::Modifiers::none(),
        );
        draw(cx, &ws, (width, 900.));
        assert_eq!(
            body_text(&ws, cx, block),
            line,
            "{scale}: a release at home edits nothing"
        );
        let undone = ws.update(cx, |w, cx| {
            let Some(ed) = w.editor.clone() else {
                return false;
            };
            ed.update(cx, |e, _| e.core.undo())
        });
        assert!(!undone, "{scale}: home left no undo step");
    }
    crate::design::motion::set_test_level(None);
}

/// Out to a real slot and back home, release: no change and no undo step. Then the same drag to
/// that real slot moves the run, and one undo restores the paragraph.
#[gpui::test]
fn mouse_drag_out_and_back_home_edits_nothing_then_a_real_slot_undoes_once(
    cx: &mut TestAppContext,
) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_text(
        cx,
        "# N\n\none two three four five\n\nsix seven eight nine ten\n",
    );
    draw(cx, &ws, (1200., 800.));
    let (block, _) = text_block(&ws, cx);
    let line = body_text(&ws, cx, block);
    let two = line.find("two").expect("two");
    let five = line.find("five").expect("five");
    let select_run = |cx: &mut VisualTestContext| {
        select_text(&ws, cx, block, two, two + 3);
        draw(cx, &ws, (1200., 800.));
    };
    let press = caret_point(&ws, cx, block, two + 1) + point(px(1.), px(6.));
    let out = caret_point(&ws, cx, block, five) + point(px(1.), px(6.));
    // Out to a real slot and back to the press point: home, and the release edits nothing.
    select_run(cx);
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(out, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    assert_eq!(
        ws.read_with(cx, |w, cx| w
            .editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .text_drag_preview_home_debug()),
        Some(false),
        "the far slot is a real one"
    );
    cx.simulate_mouse_move(
        press,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1200., 800.));
    assert_eq!(
        ws.read_with(cx, |w, cx| w
            .editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .text_drag_preview_home_debug()),
        Some(true),
        "back at the press point is home"
    );
    cx.simulate_mouse_up(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    assert_eq!(
        body_text(&ws, cx, block),
        line,
        "out and back edits nothing"
    );
    let undone = ws.update(cx, |w, cx| {
        let Some(ed) = w.editor.clone() else {
            return false;
        };
        ed.update(cx, |e, _| e.core.undo())
    });
    assert!(!undone, "out and back left no undo step");
    // The same drag to the real slot moves the run, and one undo restores it.
    select_run(cx);
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(out, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    cx.simulate_mouse_up(out, gpui::MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    assert_ne!(
        body_text(&ws, cx, block),
        line,
        "the real slot moved the run"
    );
    let undone = ws.update(cx, |w, cx| {
        let Some(ed) = w.editor.clone() else {
            return false;
        };
        ed.update(cx, |e, _| e.core.undo())
    });
    assert!(undone, "one undo step restores the move");
    draw(cx, &ws, (1200., 800.));
    assert_eq!(
        body_text(&ws, cx, block),
        line,
        "undo restored the paragraph"
    );
    crate::design::motion::set_test_level(None);
}

/// A wrapped row's last word and three press points on the finger's row: the word's left half,
/// its right half, and the space the row ends with.
struct WrapProbe {
    word: String,
    word_range: std::ops::Range<usize>,
    left: gpui::Point<gpui::Pixels>,
    right: gpui::Point<gpui::Pixels>,
    space: gpui::Point<gpui::Pixels>,
    end: gpui::Point<gpui::Pixels>,
    row_point: gpui::Point<gpui::Pixels>,
    line_height: gpui::Pixels,
    row_end: usize,
}

fn wrap_probe(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    block: delu_doc::model::BlockId,
) -> WrapProbe {
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        let text = e.core.text_of(block).expect("text").text.clone();
        let cache = e.cache.borrow();
        let l = cache.get(&block).expect("layout");
        let ri = (0..256).find(|ri| l.row_wraps(*ri)).expect("a wrapped row");
        let range = l.row_range(ri).expect("row");
        let trimmed = text[range.clone()].trim_end();
        let last = trimmed.char_indices().last().expect("a word in the row").0;
        let rel = crate::editor::core::word_at(trimmed, last);
        let word = range.start + rel.start..range.start + rel.end;
        let a = l.position_for(word.start);
        let b = l.position_at_row_end(word.end);
        let row = l.position_at_row_end(range.end);
        let y = a.y + l.line_height / 2.;
        WrapProbe {
            word: text[word.clone()].to_string(),
            word_range: word,
            left: point(a.x + (b.x - a.x) * 0.25, y),
            right: point(a.x + (b.x - a.x) * 0.75, y),
            space: point(b.x + (row.x - b.x) * 0.75, y),
            end: point(row.x - px(1.), y),
            row_point: row,
            line_height: l.line_height,
            row_end: range.end,
        }
    })
}

fn clear_selection(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    block: delu_doc::model::BlockId,
) {
    ws.update(cx, |w, cx| {
        let Some(ed) = w.editor.clone() else {
            return;
        };
        ed.update(cx, |e, cx| {
            e.core.sel =
                crate::editor::core::Selection::caret(crate::editor::core::Pos::new(block, 0));
            cx.notify();
        });
    });
}

fn selected_text(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> String {
    ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .core
            .selected_text()
    })
}

const WRAP_LINE: &str = "alpha bravo charlie delta echo foxtrot golf hotel india juliet kilo lima mike november oscar papa quebec romeo sierra tango uniform victor whiskey xray yankee zulu";

/// A long press at a wrapped line's end: the word under the finger on the finger's own row.
/// Left half, right half and the space after it, at 390 in both scales. The right half and the
/// space used to select the next row's first word.
#[gpui::test]
fn phone_long_press_at_a_wrap_selects_the_line_end_word(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    for (n, scale) in [(1u64, 1.0f32), (2, 2.75)] {
        let (ws, cx) = open_files(
            cx,
            &[(
                format!("wrap-press-{scale}"),
                format!("# N\n\n{WRAP_LINE}\n"),
            )],
        );
        cx.simulate_scale_factor_change(scale);
        draw(cx, &ws, (390., 844.));
        let (block, _) = text_block(&ws, cx);
        let p = wrap_probe(&ws, cx, block);
        for (i, (which, at)) in [("left", p.left), ("right", p.right), ("space", p.space)]
            .into_iter()
            .enumerate()
        {
            clear_selection(&ws, cx, block);
            draw(cx, &ws, (390., 844.));
            phone_touch(cx, n * 10 + i as u64, gpui::TouchPhase::Started, at);
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(600));
            cx.run_until_parked();
            draw(cx, &ws, (390., 844.));
            assert_eq!(
                selected_text(&ws, cx),
                p.word,
                "scale {scale} {which} half: the line-end word is selected, not the next row's"
            );
            phone_touch(cx, n * 10 + i as u64, gpui::TouchPhase::Ended, at);
            draw(cx, &ws, (390., 844.));
        }
    }
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// The same rule for the desktop's double click, which shares the point-to-word code.
#[gpui::test]
fn mouse_double_click_at_a_wrap_selects_the_line_end_word(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, &format!("# N\n\n{WRAP_LINE}\n"));
    draw(cx, &ws, (1440., 900.));
    let (block, _) = text_block(&ws, cx);
    let p = wrap_probe(&ws, cx, block);
    for (i, (which, at)) in [("left", p.left), ("right", p.right), ("space", p.space)]
        .into_iter()
        .enumerate()
    {
        clear_selection(&ws, cx, block);
        draw(cx, &ws, (1440., 900.));
        cx.simulate_event(gpui::MouseDownEvent {
            button: gpui::MouseButton::Left,
            position: at,
            modifiers: gpui::Modifiers::none(),
            click_count: 2,
            first_mouse: i == 0,
        });
        draw(cx, &ws, (1440., 900.));
        assert_eq!(
            selected_text(&ws, cx),
            p.word,
            "{which} half: the double click selects the line-end word"
        );
    }
}

/// The tap caret at a wrap stays on the finger's row: the caret is stored at the row's end and
/// flagged so the editor draws it there, not at the next row's start.
#[gpui::test]
fn a_tap_at_a_wrap_puts_the_caret_at_the_row_end(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, &format!("# N\n\n{WRAP_LINE}\n"));
    draw(cx, &ws, (390., 844.));
    let (block, _) = text_block(&ws, cx);
    let p = wrap_probe(&ws, cx, block);
    // A tap on the word's right half lands at the word's end, on the finger's row.
    cx.simulate_event(gpui::MouseDownEvent {
        button: gpui::MouseButton::Left,
        position: p.right,
        modifiers: gpui::Modifiers::none(),
        click_count: 1,
        first_mouse: true,
    });
    draw(cx, &ws, (390., 844.));
    let head = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .core
            .sel
            .head
            .offset
    });
    assert!(
        head < p.row_end,
        "the right half's caret stays on the row: {head} < {}",
        p.row_end
    );
    // A tap at the row's end keeps the caret on the finger's row: stored at the row end and
    // drawn there (the flag), not at the next row's start.
    cx.simulate_event(gpui::MouseDownEvent {
        button: gpui::MouseButton::Left,
        position: p.end,
        modifiers: gpui::Modifiers::none(),
        click_count: 1,
        first_mouse: false,
    });
    draw(cx, &ws, (390., 844.));
    let (head, row_end) = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        (e.core.sel.head, e.caret_row_end_debug())
    });
    assert!(ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        e.core.sel.is_collapsed()
    }));
    assert_eq!(head.offset, p.row_end, "the caret is at the row's end");
    assert_eq!(
        row_end,
        Some((block, p.row_end)),
        "the caret is drawn at the row's end"
    );
}

/// The drawer is over the note: the selection's bar and handles hide while it is open, a touch
/// over the drawer never reaches them, and closing gives them back with the selection.
#[gpui::test]
fn the_drawer_hides_the_selection_bar_and_handles_and_keeps_their_touches_out(
    cx: &mut TestAppContext,
) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_text(cx, "# N\n\nalpha bravo charlie delta\n");
    draw(cx, &ws, (390., 844.));
    let (block, _) = text_block(&ws, cx);
    select_text(&ws, cx, block, 0, 5);
    draw(cx, &ws, (390., 844.));
    assert!(cx.debug_bounds("hs").is_some(), "the start handle is drawn");
    assert!(cx.debug_bounds("he").is_some(), "the end handle is drawn");
    let sel = ws.read_with(cx, |w, cx| {
        w.editor.as_ref().expect("the note").read(cx).core.sel
    });
    let he = cx.debug_bounds("he").expect("the end handle").center();
    let toggle = cx
        .debug_bounds("sidebar-toggle")
        .expect("the phone's sidebar control");
    cx.simulate_click(toggle.center(), gpui::Modifiers::none());
    draw(cx, &ws, (390., 844.));
    std::thread::sleep(std::time::Duration::from_millis(300));
    draw(cx, &ws, (390., 844.));
    assert!(
        ws.read_with(cx, |w, _| w.mobile.drawer),
        "the drawer is open"
    );
    assert!(
        cx.debug_bounds("hs").is_none(),
        "the start handle hides under the drawer"
    );
    assert!(
        cx.debug_bounds("he").is_none(),
        "the end handle hides under the drawer"
    );
    assert!(
        cx.debug_bounds("selection-bar").is_none(),
        "the selection bar hides under the drawer"
    );
    // A touch where the end handle was: the drawer's, never the selection's.
    phone_touch(cx, 71, gpui::TouchPhase::Started, he);
    phone_touch(cx, 71, gpui::TouchPhase::Moved, he + point(px(60.), px(0.)));
    draw(cx, &ws, (390., 844.));
    assert_eq!(
        ws.read_with(cx, |w, cx| {
            w.editor.as_ref().expect("the note").read(cx).core.sel
        }),
        sel,
        "the drawer's touch never reaches the handle"
    );
    assert!(
        !text_drag_active(&ws, cx),
        "no text drag starts under the drawer"
    );
    // Closing gives them back, with the selection.
    cx.simulate_click(point(px(350.), px(400.)), gpui::Modifiers::none());
    std::thread::sleep(std::time::Duration::from_millis(400));
    draw(cx, &ws, (390., 844.));
    assert!(
        !ws.read_with(cx, |w, _| w.mobile.drawer),
        "the scrim closes the drawer"
    );
    assert!(cx.debug_bounds("hs").is_some(), "the start handle is back");
    assert!(cx.debug_bounds("he").is_some(), "the end handle is back");
    assert!(
        cx.debug_bounds("selection-bar").is_some(),
        "the selection bar is back"
    );
    assert_eq!(
        ws.read_with(cx, |w, cx| {
            w.editor.as_ref().expect("the note").read(cx).core.sel
        }),
        sel,
        "the selection survived the drawer"
    );
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// A handle drag to the end of a wrapped row: the end knob sits at the selection's end (the
/// row's end the editor draws the caret at), not at the next row's start.
#[gpui::test]
fn a_handle_drag_to_a_wrap_leaves_the_end_knob_at_the_selections_end(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    for (n, scale) in [(1u64, 1.0f32), (2, 2.75)] {
        let (ws, cx) = open_files(
            cx,
            &[(
                format!("wrap-knob-{scale}"),
                format!("# N\n\n{WRAP_LINE}\n"),
            )],
        );
        cx.simulate_scale_factor_change(scale);
        draw(cx, &ws, (390., 844.));
        let (block, _) = text_block(&ws, cx);
        let p = wrap_probe(&ws, cx, block);
        select_text(&ws, cx, block, p.word_range.start, p.word_range.end);
        draw(cx, &ws, (390., 844.));
        let he = cx.debug_bounds("he").expect("the end handle").center();
        // The knob hangs below the caret; its aim is the caret line, so the finger goes 24 down.
        let target = p.row_point + point(px(0.), px(24.));
        phone_touch(cx, n * 10 + 1, gpui::TouchPhase::Started, he);
        draw(cx, &ws, (390., 844.));
        phone_touch(cx, n * 10 + 1, gpui::TouchPhase::Moved, target);
        draw(cx, &ws, (390., 844.));
        phone_touch(cx, n * 10 + 1, gpui::TouchPhase::Ended, target);
        draw(cx, &ws, (390., 844.));
        let head = ws.read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .core
                .ordered()
                .1
                .offset
        });
        assert_eq!(
            head, p.row_end,
            "scale {scale}: the drag reached the row's end"
        );
        let he2 = cx.debug_bounds("he").expect("the end handle").center();
        let expected = p.row_point + point(px(0.), p.line_height + px(8.));
        assert!(
            (f32::from(he2.x) - f32::from(expected.x)).abs() <= 2.
                && (f32::from(he2.y) - f32::from(expected.y)).abs() <= 2.,
            "scale {scale}: the end knob is at the selection's end: knob={he2:?} expected={expected:?}"
        );
    }
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// The sidebar's pencil, touched for real with the drawer open: the new note opens with the
/// drawer closed, the library gains exactly one note, and the empty note stays (the only
/// deliberate empty-note drop is a quick-note window's, `drop_blank_quick_note`).
#[gpui::test]
fn the_sidebar_pencil_opens_a_new_note_with_the_drawer_closed(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_text(cx, "# N\n\nalpha bravo charlie\n");
    draw(cx, &ws, (390., 844.));
    let (before, old) = ws.update(cx, |w, _| (w.store.list().len(), w.current.clone()));
    let toggle = cx
        .debug_bounds("sidebar-toggle")
        .expect("the phone's sidebar control");
    cx.simulate_click(toggle.center(), gpui::Modifiers::none());
    draw(cx, &ws, (390., 844.));
    std::thread::sleep(std::time::Duration::from_millis(400));
    draw(cx, &ws, (390., 844.));
    assert!(
        ws.read_with(cx, |w, _| w.mobile.drawer),
        "the drawer is open"
    );
    let pencil = cx.debug_bounds("sb-new").expect("the sidebar's pencil");
    phone_touch(cx, 81, gpui::TouchPhase::Started, pencil.center());
    phone_touch(cx, 81, gpui::TouchPhase::Ended, pencil.center());
    std::thread::sleep(std::time::Duration::from_millis(300));
    draw(cx, &ws, (390., 844.));
    let (after, opened, drawer) = ws.update(cx, |w, _| {
        (w.store.list().len(), w.current.clone(), w.mobile.drawer)
    });
    assert!(!drawer, "the pencil closes the drawer");
    assert_ne!(opened, old, "a new note is open");
    assert_eq!(after, before + 1, "exactly one note was added");
    let title = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .map(|ed| ed.read(cx).core.doc.title.text.clone())
    });
    assert_eq!(title.as_deref(), Some("Untitled"), "the new note's title");
    // The empty note is not dropped: a redraw and a close keep the count.
    draw(cx, &ws, (390., 844.));
    cx.simulate_click(point(px(350.), px(400.)), gpui::Modifiers::none());
    draw(cx, &ws, (390., 844.));
    assert_eq!(
        ws.update(cx, |w, _| w.store.list().len()),
        after,
        "the new note persists"
    );
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// With the drawer open the touch layer is not in the window at all, so an Android tap lands
/// on the drawer's button: a real touch on the pencil closes the drawer and opens the note.
#[gpui::test]
fn the_drawer_owns_every_touch_and_its_pencil_opens_the_note(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_text(cx, "# N\n\nalpha bravo charlie\n");
    draw(cx, &ws, (390., 844.));
    let (block, _) = text_block(&ws, cx);
    select_text(&ws, cx, block, 0, 5);
    draw(cx, &ws, (390., 844.));
    assert!(
        cx.debug_bounds("hs").is_some(),
        "the layer is in the window"
    );
    let (before, old) = ws.update(cx, |w, _| (w.store.list().len(), w.current.clone()));
    let toggle = cx
        .debug_bounds("sidebar-toggle")
        .expect("the phone's sidebar control");
    cx.simulate_click(toggle.center(), gpui::Modifiers::none());
    draw(cx, &ws, (390., 844.));
    std::thread::sleep(std::time::Duration::from_millis(400));
    draw(cx, &ws, (390., 844.));
    assert!(
        ws.read_with(cx, |w, _| w.mobile.drawer),
        "the drawer is open"
    );
    // The layer is out of the window: nothing of it is painted or can take a touch.
    assert!(
        cx.debug_bounds("hs").is_none() && cx.debug_bounds("he").is_none(),
        "the layer's handles are not in the window"
    );
    assert!(
        cx.debug_bounds("selection-bar").is_none(),
        "the layer's bar is not in the window"
    );
    let pencil = cx.debug_bounds("sb-new").expect("the sidebar's pencil");
    phone_touch(cx, 91, gpui::TouchPhase::Started, pencil.center());
    phone_touch(cx, 91, gpui::TouchPhase::Ended, pencil.center());
    std::thread::sleep(std::time::Duration::from_millis(300));
    draw(cx, &ws, (390., 844.));
    let (after, opened, drawer) = ws.update(cx, |w, _| {
        (w.store.list().len(), w.current.clone(), w.mobile.drawer)
    });
    assert!(!drawer, "the pencil's touch closes the drawer");
    assert_ne!(opened, old, "the pencil's touch opens the new note");
    assert_eq!(after, before + 1, "exactly one note was added");
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// Hold `run` in one note at `width` and `scale`, with the motion clock frozen
/// so a settled held frame is the preview's own layout, not a mid-glide one.
fn drag_polish_hold<'a>(
    cx: &'a mut TestAppContext,
    note: &str,
    name: &str,
    run: &str,
    width: f32,
    scale: f32,
    level: crate::design::motion::Level,
) -> (
    Entity<Workspace>,
    &'a mut VisualTestContext,
    delu_doc::model::BlockId,
    usize,
) {
    use crate::design::motion;
    use std::time::Duration;
    motion::set_test_level(Some(level));
    motion::freeze(Some(Duration::from_millis(400)));
    let (ws, cx) = open_files(cx, &[(name.to_owned(), note.to_owned())]);
    cx.simulate_scale_factor_change(scale);
    draw(cx, &ws, (width, 900.));
    let block = block_with_text(&ws, cx, run.trim());
    let at = body_text(&ws, cx, block)
        .find(run)
        .unwrap_or_else(|| panic!("the run {run:?}"));
    select_text(&ws, cx, block, at, at + run.len());
    draw(cx, &ws, (width, 900.));
    let press = caret_point(&ws, cx, block, at + 2) + point(px(1.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        press + point(px(24.), px(0.)),
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (width, 900.));
    assert!(text_drag_active(&ws, cx), "the run is held");
    (ws, cx, block, at)
}

fn drag_polish_selected(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> String {
    let (block, a, b) = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        let (a, b) = e.core.ordered();
        (a.block, a.offset, b.offset)
    });
    body_text(ws, cx, block)
        .get(a..b)
        .unwrap_or("??")
        .to_owned()
}

/// Bug 1 and 2: a run that carried the space after it must leave one space
/// behind in both the held and the dropped paragraph, and after the drop the
/// moved run — not the source tail — is selected. One undo restores both.
#[gpui::test]
fn drag_polish_seam_and_dropped_selection(cx: &mut TestAppContext) {
    use crate::design::motion::{self, Level};
    let note = "# N\n\nI have started to think that a street is a room without a ceiling. It has walls, which are the fronts of the buildings.\n";
    let run = "street is a ";
    for (width, scale) in [(1440., 1.), (390., 2.75)] {
        let (ws, cx, block, at) = drag_polish_hold(cx, note, "seam", run, width, scale, Level::Off);
        let aim = v4_glide_aim(&ws, cx, block, "which");
        cx.simulate_mouse_move(aim, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
        draw(cx, &ws, (width, 900.));
        let held = ws
            .read_with(cx, |w, cx| {
                w.editor
                    .as_ref()
                    .expect("the note")
                    .read(cx)
                    .text_drag_preview_texts_debug()
            })
            .map(|(_, _, text, _)| text.plain_text())
            .expect("the preview");
        assert!(
            !held.contains("  "),
            "{width}@{scale}: the held seam is double-spaced: {held:?}"
        );
        assert!(
            held.contains("think that a room without a ceiling"),
            "{width}@{scale}: the source seam lost a word: {held:?}"
        );
        cx.simulate_mouse_up(aim, gpui::MouseButton::Left, gpui::Modifiers::none());
        draw(cx, &ws, (width, 900.));
        let dropped = body_text(&ws, cx, block);
        assert_eq!(dropped, held, "{width}@{scale}: the drop is the held frame");
        assert!(
            !dropped.contains("  "),
            "{width}@{scale}: the dropped seam is double-spaced: {dropped:?}"
        );
        assert_eq!(
            drag_polish_selected(&ws, cx),
            run,
            "{width}@{scale}: the moved run is selected"
        );
        let undone = ws.update(cx, |w, cx| {
            w.editor
                .clone()
                .expect("the note")
                .update(cx, |e, _| e.core.undo())
        });
        assert!(undone, "{width}@{scale}: the drop is one undo step");
        draw(cx, &ws, (width, 900.));
        assert_eq!(
            body_text(&ws, cx, block),
            note.split("\n\n").nth(1).unwrap_or("").trim(),
            "{width}@{scale}: undo restores the text"
        );
        assert_eq!(
            drag_polish_selected(&ws, cx),
            run,
            "{width}@{scale}: undo restores the old selection"
        );
        motion::freeze(None);
        motion::set_test_level(None);
        let _ = at;
    }
}

/// Bug 3: at home the held frame is the document's own paragraph. At the
/// phone's width and pixel density every painted glyph must stay where the
/// document painted it — no blank after the run, no indented second row.
#[gpui::test]
fn drag_polish_phone_home_frame_is_the_document(cx: &mut TestAppContext) {
    use crate::design::motion::{self, Level};
    use std::time::Duration;
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    motion::set_test_level(Some(Level::Playful));
    motion::freeze(Some(Duration::from_millis(400)));
    let note = "# Long scroll test\n\nsmall forge software plain plain harbour rust software files format.\n";
    let (ws, cx) = open_files(cx, &[("phone-home".to_owned(), note.to_owned())]);
    cx.simulate_scale_factor_change(2.625);
    draw(cx, &ws, (390., 844.));
    let block = block_with_text(&ws, cx, "small forge");
    let source = painted_glyphs_at(&ws, cx, block, (390., 844.));
    let run = "small forge software plain";
    let at = body_text(&ws, cx, block).find(run).expect("the run");
    select_text(&ws, cx, block, at, at + run.len());
    draw(cx, &ws, (390., 844.));
    let press = caret_point(&ws, cx, block, at + 4) + point(px(1.), px(6.));
    cx.simulate_event(gpui::LongPressEvent {
        phase: gpui::TouchPhase::Started,
        start_position: press,
        position: press,
    });
    draw(cx, &ws, (390., 844.));
    assert!(text_drag_active(&ws, cx), "the long press holds at home");
    let held = painted_glyphs_at(&ws, cx, block, (390., 844.));
    assert_eq!(held.len(), source.len(), "every glyph is painted at home");
    let after: std::collections::HashMap<usize, gpui::Bounds<gpui::Pixels>> =
        source.into_iter().collect();
    for (index, b) in &held {
        let doc = after
            .get(index)
            .unwrap_or_else(|| panic!("glyph {index} at home"));
        assert!(
            (b.origin.x - doc.origin.x).abs() <= px(0.5)
                && (b.origin.y - doc.origin.y).abs() <= px(0.5),
            "glyph {index} moved at home: {b:?} vs {doc:?}"
        );
    }
    cx.simulate_event(gpui::LongPressEvent {
        phase: gpui::TouchPhase::Ended,
        start_position: press,
        position: press,
    });
    draw(cx, &ws, (390., 844.));
    motion::freeze(None);
    motion::set_test_level(None);
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// Bug 4: a word short enough that its middle lies in the end knob's hit
/// square still lifts on a still touch (8723d1b9); f9d0583c moved that knob
/// to the row's end, so the square now covers more of the word.
#[gpui::test]
fn drag_polish_still_press_on_a_short_word_lifts(cx: &mut TestAppContext) {
    use crate::design::motion;
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    motion::set_test_level(Some(motion::Level::Off));
    let words: Vec<&str> = "alpha bravo charlie delta echo foxtrot golf hotel india juliet kilo lima mike november oscar papa quebec romeo sierra tango uniform victor whiskey xray yankee zulu"
        .split(' ')
        .collect();
    let line = words.join(" ");
    let note = format!("# N\n\n{line}\n");
    let (ws, cx) = open_files(cx, &[("short-word".to_owned(), note)]);
    cx.simulate_scale_factor_change(2.625);
    draw(cx, &ws, (390., 844.));
    let block = block_with_text(&ws, cx, &line);
    let text = body_text(&ws, cx, block);
    let (row_start, row_end) = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        let cache = e.cache.borrow();
        let l = cache.get(&block).expect("the laid paragraph");
        let range = l.row_range(0).expect("the first row");
        (range.start, range.end)
    });
    eprintln!(
        "row 0 = {row_start}..{row_end} in {:?}",
        &text[..row_end.min(text.len())]
    );
    let word = words
        .iter()
        .scan(0, |at, w| {
            let start = *at;
            *at += w.len() + 1;
            Some((start, start + w.len()))
        })
        .find(|(s, e)| (*e == row_end || e + 1 == row_end) && row_start < *s)
        .expect("a short word at a wrapped row's end");
    let at = text[..word.1].rfind(' ').map_or(0, |i| i + 1);
    select_text(&ws, cx, block, at, word.1);
    draw(cx, &ws, (390., 844.));
    let press = caret_point(&ws, cx, block, word.1) + point(px(-3.), px(6.));
    let geo = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .touch_geometry()
            .expect("the selected word")
    });
    let f = |p: gpui::Point<gpui::Pixels>| (f32::from(p.x), f32::from(p.y));
    let (_start, end) = crate::delu_mobile::selection::knob_centres(
        (f(geo.start.0), f32::from(geo.start.1)),
        (f(geo.end.0), f32::from(geo.end.1)),
    );
    let q = (f32::from(press.x), f32::from(press.y));
    assert!(
        !crate::delu_mobile::selection::handle_hit(q, end)
            && !crate::delu_mobile::selection::knob_hit(q, end),
        "the press is outside the end handle's drawn square: {q:?} vs {end:?}"
    );
    assert!(
        ws.read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .touch_on_selection(press)
        }),
        "a press on the selected glyphs reads as the run, not the next word"
    );
    phone_touch(cx, 71, gpui::TouchPhase::Started, press);
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(600));
    cx.run_until_parked();
    draw(cx, &ws, (390., 844.));
    assert!(
        text_drag_active(&ws, cx),
        "a still finger on the short word lifts it"
    );
    phone_touch(cx, 71, gpui::TouchPhase::Ended, press);
    draw(cx, &ws, (390., 844.));
    motion::set_test_level(None);
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// The owner's matrix: a mid-line word, a line-end word, the first word, a
/// list item, a two-line run and a run held at home. At 1440 and at 390 px
/// with the phone's 2.75x density, the settled held frame's painted glyphs
/// are the dropped frame's within half a pixel.
#[gpui::test]
fn drag_polish_held_equals_dropped_matrix(cx: &mut TestAppContext) {
    use crate::design::motion;
    let long = "Morning light reaches the harbor while gulls wheel above the tide. The boats come back with the catch, and it is not noon in the village yet. The bell rings for the fishermen. Fishermen mend their nets while the tide turns in the afternoon.";
    let two_line = "gulls wheel above the tide. The boats come back with the catch, and it is not noon in the village yet. The bell rings for the fishermen. Fishermen";
    let cases = [
        (
            "mid",
            "# N\n\none two three four five six seven eight nine ten\n".to_string(),
            "three",
            "nine",
        ),
        (
            "line-end",
            format!("# N\n\n{long}\n"),
            "fishermen.",
            "Morning",
        ),
        (
            "first",
            "# N\n\none two three four five six seven eight\n".to_string(),
            "one",
            "seven",
        ),
        (
            "list",
            "# N\n\n- one two three four five six seven\n".to_string(),
            "two",
            "seven",
        ),
        ("two-line", format!("# N\n\n{long}\n"), two_line, "light"),
        (
            "home",
            "# N\n\none two three four five six seven eight\n".to_string(),
            "three",
            "",
        ),
    ];
    for (width, scale) in [(1440., 1.), (390., 2.75)] {
        for (i, (name, note, run, slot)) in cases.iter().enumerate() {
            let (ws, cx, block, at) = drag_polish_hold(
                cx,
                note,
                &format!("matrix-{i}"),
                run,
                width,
                scale,
                crate::design::motion::Level::Off,
            );
            let aim = if slot.is_empty() {
                caret_point(&ws, cx, block, at + 2) + point(px(1.), px(6.))
            } else {
                v4_glide_aim(&ws, cx, block, slot)
            };
            cx.simulate_mouse_move(aim, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
            draw(cx, &ws, (width, 900.));
            let held = painted_glyphs_at(&ws, cx, block, (width, 900.));
            let preview = ws
                .read_with(cx, |w, cx| {
                    w.editor
                        .as_ref()
                        .expect("the note")
                        .read(cx)
                        .text_drag_preview_texts_debug()
                })
                .map(|(_, _, text, _)| text.plain_text())
                .expect("the held preview");
            cx.simulate_mouse_up(aim, gpui::MouseButton::Left, gpui::Modifiers::none());
            draw(cx, &ws, (width, 900.));
            assert_eq!(
                body_text(&ws, cx, block),
                preview,
                "{name} at {width}@{scale}: the drop is the held text"
            );
            let dropped = painted_glyphs_at(&ws, cx, block, (width, 900.));
            let by_index: std::collections::HashMap<usize, gpui::Bounds<gpui::Pixels>> =
                dropped.into_iter().collect();
            assert_eq!(
                held.len(),
                by_index.len(),
                "{name} at {width}@{scale}: every glyph is dropped"
            );
            for (index, b) in &held {
                let after = by_index.get(index).unwrap_or_else(|| {
                    panic!("{name} at {width}@{scale}: glyph {index} after the drop")
                });
                assert!(
                    (b.origin.x - after.origin.x).abs() <= px(0.5)
                        && (b.origin.y - after.origin.y).abs() <= px(0.5),
                    "{name} at {width}@{scale} glyph {index} moved: {b:?} -> {after:?}"
                );
            }
            motion::freeze(None);
            motion::set_test_level(None);
        }
    }
}

/// The owner's Android crash: the finger's release reached `window.request_animation_frame()`
/// from an event listener, where `current_view()` has no rendered view. These are raw touches,
/// so GPUI's own recognizer supplies the phases; a 3 px jitter stays a tap on the scrim.
#[gpui::test]
fn phone_a_jittery_tap_and_a_swipe_close_the_drawer_without_a_panic(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_text(cx, "# N\n\nbody words here\n");
    draw(cx, &ws, (390., 844.));
    let (block, _) = text_block(&ws, cx);
    let before = body_text(&ws, cx, block);
    let note = ws.read_with(cx, |w, _| w.current.clone());
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(500)));
    let toggle = cx
        .debug_bounds("sidebar-toggle")
        .expect("the phone's sidebar control");
    cx.simulate_click(toggle.center(), gpui::Modifiers::none());
    draw(cx, &ws, (390., 844.));
    assert!(
        ws.read_with(cx, |w, _| w.mobile.drawer),
        "the drawer is open"
    );

    // A real finger's tap that wandered 3 px: the recognizer's 8 px slop keeps it a tap.
    let at = point(px(350.), px(400.));
    let jittered = at + point(px(3.), px(2.));
    phone_touch(cx, 61, gpui::TouchPhase::Started, at);
    phone_touch(cx, 61, gpui::TouchPhase::Moved, jittered);
    phone_touch(cx, 61, gpui::TouchPhase::Ended, jittered);
    draw(cx, &ws, (390., 844.));
    assert!(
        !ws.read_with(cx, |w, _| w.mobile.drawer),
        "the scrim tap closes it"
    );
    assert_eq!(ws.read_with(cx, |w, _| w.mobile.drawer_flow.p()), 0.);
    assert!(
        cx.debug_bounds("drawer-scrim").is_none(),
        "the scrim is gone with the drawer"
    );
    assert_eq!(body_text(&ws, cx, block), before, "the note is intact");
    assert_eq!(
        ws.read_with(cx, |w, _| w.current.clone()),
        note,
        "the note stays open"
    );

    // Reopen, then a quick left flick: it closes by velocity, and this release was the crash.
    let toggle = cx
        .debug_bounds("sidebar-toggle")
        .expect("the phone's sidebar control");
    cx.simulate_click(toggle.center(), gpui::Modifiers::none());
    draw(cx, &ws, (390., 844.));
    assert!(ws.read_with(cx, |w, _| w.mobile.drawer), "it opened again");
    drawer_swipe(cx, 62, 250., 190., 500., std::time::Duration::ZERO);
    draw(cx, &ws, (390., 844.));
    // A flick leaves GPUI's fling steps behind. Deliver them: they must not drag the closed
    // drawer back on screen after the finger has gone.
    for _ in 0..24 {
        let ran = cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
        plain_frame(cx);
        if ran == 0 {
            break;
        }
    }
    assert!(
        !ws.read_with(cx, |w, _| w.mobile.drawer),
        "the swipe closes it"
    );
    assert_eq!(ws.read_with(cx, |w, _| w.mobile.drawer_flow.p()), 0.);
    assert!(!ws.read_with(cx, |w, _| w.mobile.drawer_flow.has_drag()));
    assert_eq!(
        body_text(&ws, cx, block),
        before,
        "the note survives the swipe"
    );
    assert_eq!(
        ws.read_with(cx, |w, _| w.current.clone()),
        note,
        "no note changed"
    );
    crate::design::motion::freeze(None);
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// A flick that does not cross halfway settles back open (the other half of the crash: the
/// release's `Some(true)` branch asked for the same frame from the same illegal place).
#[gpui::test]
fn phone_a_swipe_that_ends_open_settles_back_open(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_text(cx, "# N\n\nbody words here\n");
    draw(cx, &ws, (390., 844.));
    let (block, _) = text_block(&ws, cx);
    let before = body_text(&ws, cx, block);
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(500)));
    ws.update(cx, |w, _| w.mobile.drawer = true);
    draw(cx, &ws, (390., 844.));
    assert_eq!(ws.read_with(cx, |w, _| w.mobile.drawer_flow.p()), 1.);

    // The same travel, taken slowly: no flick, so it settles open by distance.
    drawer_swipe(
        cx,
        71,
        250.,
        190.,
        500.,
        std::time::Duration::from_millis(400),
    );
    draw(cx, &ws, (390., 844.));
    ws.read_with(cx, |w, _| {
        assert!(w.mobile.drawer, "the short swipe leaves the drawer open");
        assert_eq!(w.mobile.drawer_flow.p(), 1., "it settles back open");
        assert!(!w.mobile.drawer_flow.has_drag());
    });
    assert!(
        cx.debug_bounds("mobile-drawer").is_some(),
        "it is still drawn"
    );
    assert_eq!(body_text(&ws, cx, block), before, "the note is intact");
    crate::design::motion::freeze(None);
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// Closing over a selected word gives the selection's bar and handles straight back, and the
/// swipe that does it is the release that used to destroy the window.
#[gpui::test]
fn phone_a_swipe_close_returns_the_selection_bar_and_handles(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_text(cx, "# N\n\nalpha bravo charlie delta\n");
    draw(cx, &ws, (390., 844.));
    let (block, _) = text_block(&ws, cx);
    select_text(&ws, cx, block, 0, 5);
    draw(cx, &ws, (390., 844.));
    let sel = ws.read_with(cx, |w, cx| {
        w.editor.as_ref().expect("the note").read(cx).core.sel
    });
    let before = body_text(&ws, cx, block);
    assert!(cx.debug_bounds("hs").is_some(), "the start handle is drawn");
    assert!(cx.debug_bounds("he").is_some(), "the end handle is drawn");
    assert!(
        cx.debug_bounds("selection-bar").is_some(),
        "the selection bar is drawn"
    );

    crate::design::motion::freeze(Some(std::time::Duration::from_millis(500)));
    let toggle = cx
        .debug_bounds("sidebar-toggle")
        .expect("the phone's sidebar control");
    cx.simulate_click(toggle.center(), gpui::Modifiers::none());
    draw(cx, &ws, (390., 844.));
    assert!(
        ws.read_with(cx, |w, _| w.mobile.drawer),
        "the drawer is open"
    );
    assert!(
        cx.debug_bounds("hs").is_none()
            && cx.debug_bounds("he").is_none()
            && cx.debug_bounds("selection-bar").is_none(),
        "the drawer covers the selection's controls"
    );

    drawer_swipe(cx, 81, 250., 190., 500., std::time::Duration::ZERO);
    draw(cx, &ws, (390., 844.));
    assert!(
        !ws.read_with(cx, |w, _| w.mobile.drawer),
        "the swipe closes it"
    );
    assert_eq!(ws.read_with(cx, |w, _| w.mobile.drawer_flow.p()), 0.);
    assert!(cx.debug_bounds("hs").is_some(), "the start handle is back");
    assert!(cx.debug_bounds("he").is_some(), "the end handle is back");
    assert!(
        cx.debug_bounds("selection-bar").is_some(),
        "the selection bar is back"
    );
    assert_eq!(
        ws.read_with(cx, |w, cx| {
            w.editor.as_ref().expect("the note").read(cx).core.sel
        }),
        sel,
        "the selection survived"
    );
    assert_eq!(body_text(&ws, cx, block), before, "the note survived");
    crate::design::motion::freeze(None);
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// A long run with the owner's own highlight and margin note on it: the
/// held tint, the dropped selection and the sidecar marks must all still be
/// on those same words, and an undo must bring back the annotations too.
#[gpui::test]
fn drag_polish_long_run_carries_its_highlight_note_and_tint(cx: &mut TestAppContext) {
    use crate::design::motion;
    let note = include_str!(
        "../../../../platforms/web/delu-demo/Essays/A street is a room without a ceiling.md"
    );
    let mut prefs = crate::settings::prefs();
    prefs.reader.provider = crate::delu_settings::Provider::Mock;
    crate::settings::set_prefs_for_test(prefs);
    motion::set_test_level(Some(motion::Level::Off));
    let cases = [
        (
            "start",
            "a street is a room without a ceiling",
            "street is a room without a ceiling",
        ),
        (
            "end",
            "street is a room without a ceiling. It",
            "street is a room without a ceiling",
        ),
        ("seam", "street is a room", "street is a room "),
    ];
    for (case, marked, run) in cases {
        let (ws, cx) = open_with_text(cx, note);
        let raw_run = run;
        let run = run.trim();
        let _ = case;
        let block = block_with_text(&ws, cx, run);
        let original = body_text(&ws, cx, block);
        select_words(&ws, cx, marked);
        cx.update(|window, cx| ws.update(cx, |w, cx| w.reader_highlight(window, cx)));
        select_words(&ws, cx, marked);
        cx.update(|window, cx| ws.update(cx, |w, cx| w.reader_margin_note(window, cx)));
        ws.update(cx, |w, cx| {
            w.reader
                .note_field
                .update(cx, |f, cx| f.set_text("mine", cx));
            w.reader_note_submit(cx);
        });
        cx.run_until_parked();
        for _ in 0..4 {
            cx.executor()
                .advance_clock(std::time::Duration::from_secs(1));
            cx.run_until_parked();
        }
        let before_quotes = quotes_of(&ws, cx);
        let before_shape = ws.read_with(cx, |w, _| shape_of(w));
        assert_eq!(before_shape.0, 1, "one author highlight before the move");
        assert_eq!(before_shape.2, 0, "nothing detached before the move");
        assert!(
            before_quotes
                .iter()
                .filter(|(_, q)| q.trim() == marked.trim())
                .count()
                >= 2,
            "the highlight and the note are on the run: {before_quotes:?}"
        );
        let own_card = ws.read_with(cx, |w, _| {
            w.reader
                .cards
                .iter()
                .find(|c| c.is_own())
                .map(|c| c.id.clone())
                .expect("the author's card")
        });

        let block = block_with_text(&ws, cx, run);
        let at = body_text(&ws, cx, block).find(raw_run).expect("the run");
        select_text(&ws, cx, block, at, at + raw_run.len());
        draw(cx, &ws, (1440., 900.));
        let press = caret_point(&ws, cx, block, at + 4) + point(px(1.), px(6.));
        cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
        cx.simulate_mouse_move(
            press + point(px(24.), px(0.)),
            Some(gpui::MouseButton::Left),
            gpui::Modifiers::none(),
        );
        draw(cx, &ws, (1440., 900.));
        let stable_at = ws
            .read_with(cx, |w, cx| {
                w.editor
                    .as_ref()
                    .expect("the note")
                    .read(cx)
                    .text_drag_preview_texts_debug()
            })
            .map(|(_, stable, _, _)| stable.text.find("buildings").expect("the slot"))
            .expect("the preview");
        let aim = ws.read_with(cx, |w, cx| {
            let e = w.editor.as_ref().expect("the note").read(cx);
            let cache = e.cache.borrow();
            cache
                .get(&block)
                .expect("the stable layout")
                .position_for(stable_at)
        }) + point(px(1.), px(6.));
        cx.simulate_mouse_move(aim, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
        draw(cx, &ws, (1440., 900.));
        draw(cx, &ws, (1440., 900.));
        let _ = crate::editor::text::take_tint_probe();
        crate::editor::text::deco_probe::start();
        draw(cx, &ws, (1440., 900.));
        let held_deco = crate::editor::text::deco_probe::take();
        let tint = crate::editor::text::take_tint_probe();
        let (preview_text, sel) = ws.read_with(cx, |w, cx| {
            let e = w.editor.as_ref().expect("the note").read(cx);
            (
                e.text_drag_preview_texts_debug()
                    .map(|(_, _, text, carried)| (text.plain_text(), carried)),
                e.text_drag_preview_debug().map(|(_, offset, _)| offset),
            )
        });
        let (preview_text, carried) = preview_text.expect("the held preview");
        let after_quote = preview_text
            .get(carried.clone())
            .expect("the carried run")
            .to_owned();
        assert_eq!(
            preview_text.get(carried.clone()),
            Some(after_quote.as_str()),
            "the held tint is on the moved run: {carried:?} in {preview_text:?}"
        );
        let mut tinted: Vec<(usize, &str)> = tint
            .iter()
            .filter(|(id, _, _)| *id == block.0)
            .filter_map(|(_, range, _)| preview_text.get(range.clone()).map(|s| (range.start, s)))
            .collect();
        tinted.sort_by_key(|(at, _)| *at);
        let tinted: String = tinted.into_iter().map(|(_, s)| s).collect();
        assert_eq!(
            tinted.trim_end(),
            run,
            "the painted tint covers the moved run: {tinted:?}"
        );
        assert!(sel.is_some(), "the held frame has a drop byte for the run");
        let held_marks: Vec<_> = held_deco
            .iter()
            .filter(|(id, kind, _, _, _)| *id == block.0 && *kind == "mark")
            .map(|(_, _, range, b, _)| {
                (
                    range.clone(),
                    b.origin.x,
                    b.origin.y,
                    b.size.width,
                    b.size.height,
                )
            })
            .collect();
        assert!(
            !held_marks.is_empty(),
            "the held run still paints the author's mark ({case}): {held_deco:?}"
        );
        let held_mark_top = held_marks
            .iter()
            .map(|(_, _, y, _, _)| f32::from(*y))
            .fold(f32::MAX, f32::min);
        let held_card = cx
            .update(|window, _| window.debug_bounds(&format!("mn-card-{own_card}")))
            .expect("the author's card is on screen while held");
        let oy = ws.read_with(cx, |w, cx| {
            f32::from(
                w.editor
                    .as_ref()
                    .expect("e")
                    .read(cx)
                    .content_origin
                    .get()
                    .y,
            )
        });
        let block_top = ws.read_with(cx, |w, cx| {
            f32::from(
                w.editor
                    .as_ref()
                    .expect("e")
                    .read(cx)
                    .block_bounds
                    .borrow()
                    .get(&block)
                    .expect("the block is laid out")
                    .top(),
            )
        });
        let card_top = f32::from(held_card.top()) + oy;
        assert!(
            (card_top - held_mark_top).abs() < (card_top - block_top).abs(),
            "the held card sits with the mark's line, not the block top: card {card_top}, mark {held_mark_top}, block {block_top}"
        );
        cx.simulate_mouse_up(aim, gpui::MouseButton::Left, gpui::Modifiers::none());
        let dropped = body_text(&ws, cx, block);
        assert_eq!(
            drag_polish_selected(&ws, cx).trim(),
            after_quote.trim(),
            "the dropped selection is on the moved run"
        );
        assert!(
            dropped.matches(run).count() == 1,
            "the run is still in the paragraph once: {dropped:?}"
        );
        for _ in 0..4 {
            cx.executor()
                .advance_clock(std::time::Duration::from_secs(1));
            cx.run_until_parked();
        }
        draw(cx, &ws, (1440., 900.));
        crate::editor::text::deco_probe::start();
        draw(cx, &ws, (1440., 900.));
        let dropped_deco = crate::editor::text::deco_probe::take();
        let dropped_marks: Vec<_> = dropped_deco
            .iter()
            .filter(|(id, kind, _, _, _)| *id == block.0 && *kind == "mark")
            .map(|(_, _, range, b, _)| {
                (
                    range.clone(),
                    b.origin.x,
                    b.origin.y,
                    b.size.width,
                    b.size.height,
                )
            })
            .collect();
        assert_eq!(
            held_marks.len(),
            dropped_marks.len(),
            "the held frame paints the same mark quads as the drop: {held_marks:?} vs {dropped_marks:?}"
        );
        for (held, dropped) in held_marks.iter().zip(&dropped_marks) {
            assert_eq!(held.0, dropped.0, "the mark covers the same bytes");
            assert!(
                (held.1 - dropped.1).abs() <= px(0.5)
                    && (held.2 - dropped.2).abs() <= px(0.5)
                    && (held.3 - dropped.3).abs() <= px(0.5)
                    && (held.4 - dropped.4).abs() <= px(0.5),
                "the mark paints in the same place held and dropped: {held:?} vs {dropped:?}"
            );
        }
        draw(cx, &ws, (1440., 900.));
        let dropped_mark_top = dropped_marks
            .iter()
            .map(|(_, _, y, _, _)| f32::from(*y))
            .fold(f32::MAX, f32::min);
        let dropped_card = cx
            .update(|window, _| window.debug_bounds(&format!("mn-card-{own_card}")))
            .expect("the author's card is on screen after the drop");
        let dropped_card_top = f32::from(dropped_card.top()) + oy;
        assert!(
            (dropped_card_top - dropped_mark_top).abs() < (dropped_card_top - block_top).abs(),
            "the dropped card sits with the mark's line: card {dropped_card_top}, mark {dropped_mark_top}, block {block_top}"
        );
        let shape = ws.read_with(cx, |w, _| shape_of(w));
        assert_eq!(shape.2, 0, "the move detaches nothing: {shape:?}");
        assert_eq!(shape.0, 1, "the author highlight stays");
        let quotes = quotes_of(&ws, cx);
        assert!(
            quotes
                .iter()
                .filter(|(_, q)| q.trim() == after_quote.trim())
                .count()
                >= 2,
            "the sidecar quotes the moved run: {quotes:?}"
        );
        let mark_quotes = ws.read_with(cx, |w, cx| {
            w.editor
                .as_ref()
                .expect("the note")
                .read(cx)
                .margin
                .by_block
                .values()
                .flat_map(|marks| marks.iter().map(|m| m.quote.clone()))
                .collect::<Vec<_>>()
        });
        assert!(
            mark_quotes
                .iter()
                .filter(|q| q.trim() == after_quote.trim())
                .count()
                >= 2,
            "the marks in the editor are still on the run: {mark_quotes:?}"
        );
        ws.update(cx, |w, cx| {
            let ed = w.editor.clone().expect("the note");
            ed.update(cx, |e, _| {
                assert!(e.core.undo(), "the move is one undo step");
            });
        });
        ws.update_in(cx, |w, window, cx| w.reader_changed(window, cx));
        for _ in 0..4 {
            cx.executor()
                .advance_clock(std::time::Duration::from_secs(1));
            cx.run_until_parked();
        }
        draw(cx, &ws, (1440., 900.));
        assert_eq!(
            body_text(&ws, cx, block),
            original,
            "undo restores the text"
        );
        assert_eq!(
            ws.read_with(cx, |w, _| shape_of(w)),
            before_shape,
            "undo restores the marks"
        );
        assert_eq!(
            quotes_of(&ws, cx),
            before_quotes,
            "undo restores the quotes"
        );
    }
    motion::set_test_level(None);
}
