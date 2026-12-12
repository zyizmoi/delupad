//! What the cached regions render on a notify.
//!
//! Tests moved verbatim from `app::render_tests`; library data is temporary.

use super::{draw, open_files, open_with_note, open_with_text};
use crate::app::View;
use gpui::{TestAppContext, point, px};

fn count(map: &std::collections::BTreeMap<&'static str, u64>, name: &str) -> u64 {
    map.iter()
        .filter(|(k, _)| k.rsplit("::").next() == Some(name))
        .map(|(_, v)| *v)
        .sum()
}

#[gpui::test]
fn regions_follow_the_workspace_and_not_the_editor(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    crate::design::motion::freeze(Some(std::time::Duration::ZERO));
    // the sidebar is shown whatever the machine's saved preference says
    ws.update(cx, |w, _| w.sidebar_open = true);
    draw(cx, &ws, (1360., 900.));
    // the note's arrival fade is over, and so is the first-draw settling, frozen
    // past their ends instead of slept (A16-05)
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(400)));
    draw(cx, &ws, (1360., 900.));
    draw(cx, &ws, (1360., 900.));

    // A caret blink is a caret-sized repaint: it toggles the blink view, never the Editor
    // (frames-rootcause: a blink used to rebuild the whole note every 500 ms).
    let ed = ws
        .read_with(cx, |w, _| w.editor.clone())
        .expect("a note is open");
    let focus = ed.read_with(cx, |e, _| e.focus.clone());
    cx.update(|window, cx| window.focus(&focus, cx));
    ed.update_in(cx, |e, window, cx| e.restart_blink(window, cx));
    cx.run_until_parked();
    draw(cx, &ws, (1360., 900.));
    for _ in 0..2 {
        let before = gpui::render_counts::snapshot();
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(600));
        cx.run_until_parked();
        let d = gpui::render_counts::snapshot().since(&before);
        assert_eq!(
            count(&d.renders, "Editor"),
            0,
            "a caret blink rebuilt the editor: {d:?}"
        );
        assert!(
            count(&d.renders, "CaretBlink") >= 1,
            "a caret blink did not render the caret view: {d:?}"
        );
        for region in ["Sidebar", "TopBar", "StatusBar"] {
            assert_eq!(count(&d.renders, region), 0, "{region} on a blink: {d:?}");
        }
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

/// One caret blink renders only the caret overlay: not the Editor, not the
/// cached shell regions, and not the Workspace root itself
/// (`docs/plans/caret-blink-cost.md`).
#[gpui::test]
fn a_caret_blink_renders_only_the_caret_overlay(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    crate::design::motion::freeze(Some(std::time::Duration::ZERO));
    ws.update(cx, |w, _| w.sidebar_open = true);
    draw(cx, &ws, (1360., 900.));
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(400)));
    draw(cx, &ws, (1360., 900.));
    draw(cx, &ws, (1360., 900.));
    let ed = ws
        .read_with(cx, |w, _| w.editor.clone())
        .expect("a note is open");
    let focus = ed.read_with(cx, |e, _| e.focus.clone());
    cx.update(|window, cx| window.focus(&focus, cx));
    ed.update_in(cx, |e, window, cx| e.restart_blink(window, cx));
    cx.run_until_parked();
    draw(cx, &ws, (1360., 900.));
    for _ in 0..2 {
        let before = gpui::render_counts::snapshot();
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(600));
        cx.run_until_parked();
        let d = gpui::render_counts::snapshot().since(&before);
        assert_eq!(
            count(&d.renders, "Editor"),
            0,
            "blink rebuilt editor: {d:?}"
        );
        assert_eq!(
            count(&d.renders, "Workspace"),
            0,
            "a caret blink re-rendered the Workspace root: {d:?}"
        );
        assert!(
            count(&d.renders, "CaretBlink") >= 1,
            "a caret blink did not render the caret overlay: {d:?}"
        );
        for region in ["Sidebar", "TopBar", "StatusBar"] {
            assert_eq!(count(&d.renders, region), 0, "{region} on a blink: {d:?}");
        }
    }
}

/// Restarts reuse the focus's one blink timer task: a burst of keys spawns
/// nothing, the blink still runs after the burst, and only an expiry (or a
/// blur) lets the next restart spawn again
/// (`docs/plans/caret-blink-cost.md`).
#[gpui::test]
fn blink_restarts_reuse_one_timer_task(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    let ed = ws
        .read_with(cx, |w, _| w.editor.clone())
        .expect("a note is open");
    let focus = ed.read_with(cx, |e, _| e.focus.clone());
    cx.update(|window, cx| window.focus(&focus, cx));
    cx.run_until_parked();
    let spawned = |cx: &mut TestAppContext| ed.read_with(cx, |e, _| e.blink_spawns());
    let before = spawned(cx);
    for _ in 0..5 {
        ed.update_in(cx, |e, window, cx| e.restart_blink(window, cx));
    }
    cx.run_until_parked();
    assert_eq!(
        spawned(cx) - before,
        0,
        "each key spawned a new blink timer task"
    );
    // The blink still runs after the burst.
    draw(cx, &ws, (1360., 900.));
    let before_counts = gpui::render_counts::snapshot();
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(1100));
    cx.run_until_parked();
    let d = gpui::render_counts::snapshot().since(&before_counts);
    assert!(
        count(&d.renders, "CaretBlink") >= 1,
        "no blink after a restart burst: {d:?}"
    );
    // Let the blink expire (10 blinks of 500 ms), then a restart spawns again.
    for _ in 0..24 {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(600));
        cx.run_until_parked();
    }
    let settled = gpui::render_counts::snapshot();
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(600));
    cx.run_until_parked();
    let d = gpui::render_counts::snapshot().since(&settled);
    assert_eq!(
        count(&d.renders, "CaretBlink"),
        0,
        "blink still running after expiry: {d:?}"
    );
    ed.update_in(cx, |e, window, cx| e.restart_blink(window, cx));
    assert_eq!(
        spawned(cx) - before,
        1,
        "a restart after expiry must spawn the next focus's one timer task"
    );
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
    crate::design::motion::freeze(Some(std::time::Duration::ZERO));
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
        crate::design::motion::freeze(Some(std::time::Duration::from_millis(400)));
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
    crate::design::motion::freeze(Some(std::time::Duration::ZERO));
    ws.update(cx, |w, _| w.sidebar_open = true);
    draw(cx, &ws, (1360., 900.));
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(400)));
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
    crate::design::motion::freeze(Some(std::time::Duration::ZERO));
    ws.update_in(cx, |w, window, cx| w.open_search(window, cx));
    for _ in 0..2 {
        crate::design::motion::freeze(Some(std::time::Duration::from_millis(400)));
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
