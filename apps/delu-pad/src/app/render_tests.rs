//! Draws the main views of a real `Workspace` on GPUI's test platform, in a debug build, so the
//! debug_asserts GPUI only checks there (`.hover()` twice on one element, a second tooltip, ...)
//! fail `cargo test` instead of the owner's native debug build. The web build is release-like and
//! never trips them. The library is in memory (`TopFolders::transient`): nothing is read from or
//! written to a real library.
//!
//! `cargo test -p delu-pad --bin delu-pad app::render_tests`

use super::{OpenSettings, SaveStatus, View, Workspace};
use crate::delu_graph::ui::Mode;
use crate::settings::Page;
use crate::shared_store::SharedStore;
use gpui::{Entity, TestAppContext, VisualTestContext, point, px, size};

mod ai;
mod check_nav;
mod editor;
mod formatting;
mod graph;
mod navigation;
mod palette;
mod reflow;
#[cfg(feature = "devtools")]
mod region_counts;
mod settings;
mod surfaces;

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

/// The ↻ control clears GPUI's frame window, not just the HUD's corner: QA's "reset before each
/// step" readings were all polluted by the last 240 frames.
#[cfg(feature = "perf-hud")]
#[gpui::test]
fn the_perf_hud_reset_clears_the_window(cx: &mut TestAppContext) {
    let _hud = crate::perf_hud::test_lock();
    let (ws, cx) = open_with_note(cx);
    show_hud(cx, &ws, None);
    draw(cx, &ws, (1200., 800.));
    draw(cx, &ws, (1200., 800.));
    std::thread::sleep(std::time::Duration::from_millis(350));
    draw(cx, &ws, (1200., 800.));
    ws.read_with(cx, |w, _| {
        let lines = w.perf_hud.lines_for_test();
        assert!(
            lines.iter().any(|l| l.contains("fps")),
            "frames before reset: {lines:?}"
        );
    });
    let reset = cx
        .debug_bounds("perf-hud-reset")
        .expect("the HUD's reset control");
    cx.simulate_click(reset.center(), gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    ws.read_with(cx, |w, _| {
        let lines = w.perf_hud.lines_for_test();
        assert!(
            lines.iter().any(|l| l.contains("collecting")),
            "the ring is empty after reset: {lines:?}"
        );
    });
    ws.update(cx, |_, cx| {
        crate::perf_hud::developer_mode_changed(false, cx)
    });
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
        size(px(344.), px(156.)),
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
        point(px(700. - 172.), px(360. - 78.)),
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
        size(px(344.), px(156.)),
        "a resize re-clamps the place, never the size: {small:?}"
    );
    ws.update(cx, |_, cx| {
        crate::perf_hud::developer_mode_changed(false, cx);
    });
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

const WORDS: &str =
    "Cities keep copying the same parking quota from each other and nobody checks the numbers.";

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

/// Undo is a deliberate command: the Connections pill must show the restored note's graph as soon
/// as its save lands, not the discarded edit's count until the three-second debounce expires.
#[gpui::test]
fn undo_restores_the_connections_pill(cx: &mut TestAppContext) {
    use crate::delu_graph::ui::Mode;
    let files: Vec<_> = [
        ("A", "# A\n\nA note about A.\n"),
        ("B", "# B\n\nA note about B.\n"),
        ("C", "# C\n\nSee [[A]] and [[B]].\n"),
        ("D", "# D\n\nA note about D.\n"),
    ]
    .iter()
    .map(|(n, text)| ((*n).to_owned(), (*text).to_owned()))
    .collect();
    let (ws, cx) = open_files(cx, &files);
    ws.update(cx, |w, cx| {
        w.gx_open(Mode::Graph, cx);
    });
    draw_graph_until_ready(cx, &ws, (1440., 900.));
    ws.update(cx, |w, cx| w.show_view(crate::app::View::Doc, cx));
    draw(cx, &ws, (1440., 900.));
    let before = ws.read_with(cx, |w, cx| w.gx_chip(cx).expect("a chip").0);

    // Type a new link into A, let the save and the debounce land, and see one more connection.
    let (block, len) = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        let mut found = None;
        e.core.doc.for_each_block(|b| {
            if found.is_none() && b.text.text.contains("See ") {
                found = Some((b.id, b.text.text.len()));
            }
        });
        found.expect("the body block")
    });
    select_text(&ws, cx, block, len, len);
    cx.update(|window, cx| {
        let ed = ws.read(cx).editor.clone().expect("the note");
        window.focus(&ed.read(cx).focus.clone(), cx);
    });
    cx.simulate_keystrokes(" [[D]]");
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(900));
    cx.run_until_parked();
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(4));
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    let edited = ws.read_with(cx, |w, cx| w.gx_chip(cx).expect("a chip").0);
    assert!(
        edited > before,
        "the new link arrived: {before} -> {edited}"
    );

    // Undo, save, and read the pill before a fresh debounce could have run.
    cx.dispatch_action(crate::editor::keymap::Undo);
    cx.run_until_parked();
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(900));
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        ws.read_with(cx, |w, cx| w.gx_chip(cx).expect("a chip").0),
        before,
        "undo restored the count on the save, not three seconds later"
    );
    cx.dispatch_action(crate::editor::keymap::Redo);
    cx.run_until_parked();
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(900));
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        ws.read_with(cx, |w, cx| w.gx_chip(cx).expect("a chip").0),
        edited,
        "redo brings the count back on its save"
    );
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
const HUD: (f32, f32) = (344., 156.);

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

/// A chip is one inline box: even at a wrap point its words stay on one row and carry one fill
/// (`design/mockup.html`'s `white-space: nowrap`). The desktop and phone widths both get a chip
/// that starts near a row's end.
#[gpui::test]
fn a_wikilink_chip_never_breaks_across_rows(cx: &mut TestAppContext) {
    for (size, words) in [((1440., 900.), 20), ((390., 844.), 9)] {
        let text = format!(
            "# N\n\n{}[[A thought about umbrellas]] and some more words to finish it.\n",
            "word ".repeat(words)
        );
        let (ws, cx) = open_with_text(cx, &text);
        draw(cx, &ws, size);
        let (painted, glyphs) = painted_frame(&ws, cx);
        let wiki: Vec<_> = painted
            .iter()
            .filter(|(_, kind, ..)| *kind == "wiki")
            .collect();
        assert_eq!(wiki.len(), 1, "one chip fill at {size:?}: {wiki:?}");
        let top = wiki[0].3.top();
        assert!(
            wiki.iter().all(|(_, _, _, at, _)| at.top() == top),
            "the chip stays on one row at {size:?}: {wiki:?}"
        );
        let block = wiki[0].0;
        let span = wiki[0].2.clone();
        let on_row: Vec<_> = glyphs
            .iter()
            .filter(|(b, i, g)| *b == block && span.contains(i) && g.top() > top)
            .collect();
        assert!(
            on_row.iter().all(|(_, _, g)| g.top() == on_row[0].2.top()),
            "every chip glyph is on the chip's row at {size:?}"
        );
    }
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
/// start position, so the gesture stays over a drawer that follows the finger. A frame between
/// steps re-hit-tests the sliding drawer as the app's loop does; without it the stuck drag hid
/// behind the last painted frame. `pause` makes the release a slow drag (settle by distance);
/// zero makes it a flick (settle by velocity).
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
        plain_frame(cx);
    }
    if !pause.is_zero() {
        std::thread::sleep(pause);
    }
    phone_touch(cx, id, gpui::TouchPhase::Ended, point(px(to), px(y)));
    plain_frame(cx);
}

/// The drawer's edge passes the finger's start point: the old `on_scroll` listener lost the
/// gesture to a fresh hit test, so the drag was never released and the scrim held every tap.
#[gpui::test]
fn phone_a_swipe_whose_edge_passes_the_finger_still_settles(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_text(cx, "# N\n\nbody words here\n");
    draw(cx, &ws, (390., 844.));
    let (block, _) = text_block(&ws, cx);
    let before = body_text(&ws, cx, block);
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

    // 300 → 100 in a 320 px drawer: its edge crosses the finger's start at p≈0.94.
    drawer_swipe(cx, 91, 300., 100., 500., std::time::Duration::ZERO);
    draw(cx, &ws, (390., 844.));
    ws.read_with(cx, |w, _| {
        assert!(!w.mobile.drawer, "the fast left flick closes it");
        assert_eq!(w.mobile.drawer_flow.p(), 0., "it lands fully closed");
        assert!(
            !w.mobile.drawer_flow.has_drag(),
            "the release was delivered"
        );
    });
    assert!(
        cx.debug_bounds("mobile-drawer").is_none(),
        "the drawer is gone"
    );
    assert_eq!(body_text(&ws, cx, block), before, "the note is intact");

    // Taps work again after the settle.
    let toggle = cx
        .debug_bounds("sidebar-toggle")
        .expect("the phone's sidebar control");
    cx.simulate_click(toggle.center(), gpui::Modifiers::none());
    draw(cx, &ws, (390., 844.));
    assert!(ws.read_with(cx, |w, _| w.mobile.drawer), "it reopens");
    let drawer_bounds = cx.debug_bounds("mobile-drawer").expect("the drawer");
    cx.simulate_click(
        point(
            drawer_bounds.right() + px(20.),
            drawer_bounds.top() + px(20.),
        ),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (390., 844.));
    assert!(
        !ws.read_with(cx, |w, _| w.mobile.drawer),
        "a tap outside closes it"
    );

    crate::design::motion::freeze(None);
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// A release that never arrived must not hold the drawer forever: a fresh press proves the old
/// finger is gone, so the next close can settle.
#[gpui::test]
fn a_lost_drag_does_not_hold_the_next_close(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, "# N\n\nbody words here\n");
    draw(cx, &ws, (390., 844.));
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(500)));
    ws.update(cx, |w, _| w.mobile.drawer = true);
    draw(cx, &ws, (390., 844.));
    assert_eq!(ws.read_with(cx, |w, _| w.mobile.drawer_flow.p()), 1.);

    // The gesture died with its listener: a claimed drag is left behind, with no release.
    ws.update(cx, |w, _| {
        let f = &mut w.mobile.drawer_flow;
        assert!(f.drag_by(60., 0., 320., gpui::TouchPhase::Started));
        assert!(f.drag_by(-30., 0., 320., gpui::TouchPhase::Moved));
        assert!(f.has_drag());
    });
    // A press on the drawer or the scrim proves the previous gesture is over.
    let drawer = cx.debug_bounds("mobile-drawer").expect("the drawer");
    cx.simulate_click(
        point(drawer.left() + px(20.), drawer.top() + px(20.)),
        gpui::Modifiers::none(),
    );
    ws.update(cx, |w, _| w.mobile.drawer = false);
    draw(cx, &ws, (390., 844.));
    ws.read_with(cx, |w, _| {
        assert_eq!(w.mobile.drawer_flow.p(), 0., "the close lands");
        assert!(!w.mobile.drawer_flow.has_drag(), "the phantom drag is gone");
    });
    crate::design::motion::freeze(None);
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

#[cfg(not(target_family = "wasm"))]
struct GraphNoticeAndRow(gpui::Entity<Workspace>);

#[cfg(not(target_family = "wasm"))]
impl gpui::Render for GraphNoticeAndRow {
    fn render(
        &mut self,
        _: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) -> impl gpui::IntoElement {
        use gpui::{ParentElement, Styled};
        self.0.update(cx, |w, cx| {
            let notice = w.gx_notice(cx);
            let row = w.sync_search_row(cx);
            gpui::div()
                .relative()
                .size_full()
                .children(notice)
                .child(row)
        })
    }
}

/// The graph notice is a way to turn on earlier-note search, so it opens the Delu page where that
/// row lives, not Vault and files. Today it opens the library page and this test catches it.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn the_graph_meaning_notice_opens_the_earlier_note_search_row(cx: &mut TestAppContext) {
    use crate::settings::Page;

    let (ws, cx) = open_with_two_notes(cx);
    let for_view = ws.clone();
    let (_, cx) = cx.add_window_view(move |_, _| GraphNoticeAndRow(for_view));
    cx.simulate_resize(size(px(1000.), px(700.)));
    cx.run_until_parked();
    let button = cx
        .debug_bounds("gx-notice-btn")
        .expect("the notice is drawn while earlier-note search is off");
    cx.simulate_click(button.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    ws.read_with(cx, |w, _| {
        assert_eq!(
            w.settings_page,
            Page::Reader,
            "Turn on leads to the earlier-note search row"
        );
    });
    assert!(
        cx.debug_bounds("search-meaning").is_some(),
        "the Delu page draws the earlier-note search row"
    );
}

/// The browser build cannot run earlier-note search: the graph switches say so and are inert,
/// while the saved preference is untouched. Today they draw on and clickable.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn the_web_capability_shows_similar_rows_as_desktop_only(cx: &mut TestAppContext) {
    use crate::delu_sync::capability::{MeaningSearch, set_for_test};

    set_for_test(Some(MeaningSearch::DesktopOnly));
    let (ws, cx) = open_with_note(cx);
    let before = crate::settings::prefs().graph.similar;
    ws.update(cx, |w, cx| w.open_settings(Page::Graph, cx));
    draw(cx, &ws, (1360., 900.));
    assert!(
        cx.debug_bounds("graph-similar-desktop-only").is_some(),
        "the row says why the browser cannot search by meaning"
    );
    let switch = cx
        .debug_bounds("graph-similar")
        .expect("the similar-notes switch is drawn");
    cx.simulate_click(switch.center(), gpui::Modifiers::none());
    draw(cx, &ws, (1360., 900.));
    assert_eq!(
        crate::settings::prefs().graph.similar,
        before,
        "a disabled row does not write the saved preference"
    );
    set_for_test(None);
}

#[cfg(not(target_family = "wasm"))]
struct GraphTopReason(gpui::Entity<Workspace>);

#[cfg(not(target_family = "wasm"))]
impl gpui::Render for GraphTopReason {
    fn render(
        &mut self,
        _: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) -> impl gpui::IntoElement {
        use gpui::{ParentElement, Styled};
        let top = self.0.update(cx, |w, cx| w.gx_cached_top(cx));
        gpui::div().relative().w(px(1360.)).h(px(60.)).child(top)
    }
}

/// Meaning stays disabled until v1.1, but its hover reason is on the control itself.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn the_meaning_tab_carries_its_reason(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    let for_view = ws.clone();
    let (_, cx) = cx.add_window_view(move |_, _| GraphTopReason(for_view));
    cx.simulate_resize(size(px(1360.), px(700.)));
    cx.run_until_parked();
    assert!(
        cx.debug_bounds("gx-meaning-reason").is_some(),
        "the disabled Meaning tab has a hover reason"
    );
}

/// The sheet preselects the saved cadence while the bar still describes the hold, and the
/// consequence line under the control comes from the same Cadence table.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn the_consent_sheet_preselects_the_saved_cadence_while_the_bar_says_held(cx: &mut TestAppContext) {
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
        cx.debug_bounds("consent-cadence-2").is_some(),
        "the saved On ask row is drawn"
    );
    assert!(
        cx.debug_bounds("consent-cadence-note").is_some(),
        "the consequence line is under the cadence control"
    );
    assert!(
        ws.read_with(cx, |w, _| w
            .reader
            .status_text()
            .contains("held until you choose")),
        "the bar still describes the hold"
    );
    ws.update(cx, |w, cx| w.consent_confirm(cx));
    draw(cx, &ws, (1360., 900.));
    assert_eq!(crate::settings::prefs().reader.cadence, Cadence::OnAsk);
    assert!(!ws.read_with(cx, |w, _| w.reader.consent_held));
}
