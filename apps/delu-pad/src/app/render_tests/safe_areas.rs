//! Safe areas with made-up insets: what a finger can press stays clear of the system bars and the
//! cutout on every touch surface (design-notes 11.10).

use super::{draw, open_files, open_with_note};
use crate::app::{View, Workspace};
use crate::delu_mobile::{
    Insets, clear_safe, set_gestures, set_keyboard, set_safe, set_touch_for_test,
};
use delu_doc::editor::core::{Pos, Selection};
use gpui::{Entity, TestAppContext, VisualTestContext};

/// The room between the lowest control of a bar or a sheet and an inset (Material 3: a 48 dp
/// target in a 64 dp bar).
const GAP: f32 = 8.;

#[derive(Clone, Copy)]
struct Device {
    name: &'static str,
    size: (f32, f32),
    safe: Insets,
}

const fn inset(top: f32, right: f32, bottom: f32, left: f32) -> Insets {
    Insets {
        top,
        right,
        bottom,
        left,
    }
}

const GESTURE: Device = Device {
    name: "gesture navigation",
    size: (412., 915.),
    safe: inset(48., 0., 24., 0.),
};
const THREE_BUTTON: Device = Device {
    name: "3-button navigation",
    size: (412., 915.),
    safe: inset(48., 0., 48., 0.),
};
const NONE: Device = Device {
    name: "no insets",
    size: (412., 915.),
    safe: inset(0., 0., 0., 0.),
};
const PHONES: [Device; 3] = [GESTURE, THREE_BUTTON, NONE];

/// A phone on its side: the cutout on one side and the 3-button bar on the other.
const SIDE_BARS: Device = Device {
    name: "landscape, cutout and side bar",
    size: (915., 412.),
    safe: inset(24., 48., 0., 48.),
};
const LANDSCAPE: Device = Device {
    name: "landscape, gesture navigation",
    size: (915., 412.),
    safe: inset(24., 0., 24., 48.),
};
const TABLET: Device = Device {
    name: "tablet",
    size: (1180., 820.),
    safe: inset(24., 0., 24., 0.),
};

/// Draws the window as `d` sees it, with a finger for a pointer.
fn show(cx: &mut VisualTestContext, ws: &Entity<Workspace>, d: Device) {
    cx.update(|_, cx| set_touch_for_test(cx, true));
    set_safe(d.safe);
    for _ in 0..3 {
        draw(cx, ws, d.size);
    }
    // sheets and cards rise from the edge: let them land before measuring
    for _ in 0..12 {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(100));
        draw(cx, ws, d.size);
    }
}

/// Every one of `names` is on screen and clear of `d`'s insets, `gap` above the bottom one.
#[track_caller]
fn assert_clear(cx: &mut VisualTestContext, d: Device, names: &[&'static str], gap: f32) {
    let Insets {
        top,
        right,
        bottom,
        left,
    } = d.safe;
    let (w, h) = d.size;
    let floor = if bottom > 0. { h - bottom - gap } else { h };
    let mut bad = Vec::new();
    for &name in names {
        let Some(b) = cx.debug_bounds(name) else {
            panic!("{}: {name} is not drawn", d.name);
        };
        let (l, t) = (f32::from(b.left()), f32::from(b.top()));
        let (r, bt) = (f32::from(b.right()), f32::from(b.bottom()));
        if t < top - 0.5 || bt > floor + 0.5 || l < left - 0.5 || r > w - right + 0.5 {
            bad.push(format!("{name} x {l}..{r} y {t}..{bt}"));
        }
    }
    assert!(
        bad.is_empty(),
        "{}: under a system bar (window {w}x{h}, clear area x {left}..{} y {top}..{floor}): {bad:?}",
        d.name,
        w - right,
    );
}

fn note(cx: &mut TestAppContext) -> (Entity<Workspace>, &mut VisualTestContext) {
    let headings: String = (0..30)
        .map(|i| format!("## Heading {i}\n\nOne two three.\n\n"))
        .collect();
    open_files(
        cx,
        &[("A street".to_owned(), format!("# A street\n\n{headings}"))],
    )
}

#[gpui::test]
fn the_phone_dock_clears_the_navigation_bar(cx: &mut TestAppContext) {
    let (ws, cx) = note(cx);
    for d in PHONES {
        show(cx, &ws, d);
        assert_clear(
            cx,
            d,
            &["bb-notes", "bb-search", "phone-new-note", "bb-check"],
            GAP,
        );
    }
    clear_safe();
}

#[gpui::test]
fn the_library_and_drawer_feet_clear_the_navigation_bar(cx: &mut TestAppContext) {
    let (ws, cx) = note(cx);
    let id = ws.read_with(cx, |w, _| w.current.clone().expect("a note is open"));
    for d in PHONES {
        show(cx, &ws, d);
        ws.update(cx, |w, cx| w.show_view(View::Default, cx));
        show(cx, &ws, d);
        assert_clear(cx, d, &["lib-folder", "lib-new"], GAP);
        ws.update_in(cx, |w, window, cx| {
            w.open(&id, window, cx);
            w.mobile.drawer = true;
        });
        show(cx, &ws, d);
        assert_clear(cx, d, &["lib-folder", "lib-new"], GAP);
        ws.update(cx, |w, cx| {
            w.mobile.drawer = false;
            cx.notify();
        });
    }
    clear_safe();
}

#[gpui::test]
fn a_quick_pages_buttons_clear_the_navigation_bar(cx: &mut TestAppContext) {
    let (ws, cx) = note(cx);
    ws.update(cx, |w, cx| {
        w.show_view(View::Quick(crate::delu_shell::Quick::Today), cx)
    });
    for d in PHONES {
        show(cx, &ws, d);
        assert_clear(cx, d, &["bb-search", "phone-new-note"], GAP);
    }
    clear_safe();
}

#[gpui::test]
fn the_pinned_sidebar_clears_the_bars_and_the_cutout(cx: &mut TestAppContext) {
    let (ws, cx) = note(cx);
    ws.update(cx, |w, cx| {
        w.sidebar_open = true;
        cx.notify();
    });
    let side = Device {
        name: "tablet on its side bar",
        size: (1180., 820.),
        safe: inset(24., 48., 0., 48.),
    };
    for d in [TABLET, side] {
        show(cx, &ws, d);
        assert_clear(cx, d, &["sb-settings", "sb-search"], GAP);
        assert_clear(cx, d, &["doc-more"], 0.);
    }
    clear_safe();
}

#[gpui::test]
fn a_landscape_phone_keeps_the_page_clear_of_the_sides(cx: &mut TestAppContext) {
    let (ws, cx) = note(cx);
    for d in [SIDE_BARS, LANDSCAPE] {
        show(cx, &ws, d);
        assert_clear(cx, d, &["top-bar", "doc-more"], 0.);
        ws.update(cx, |w, cx| {
            w.mobile.drawer = true;
            cx.notify();
        });
        show(cx, &ws, d);
        assert_clear(cx, d, &["sb-settings", "sb-search"], GAP);
        ws.update(cx, |w, cx| {
            w.mobile.drawer = false;
            cx.notify();
        });
    }
    clear_safe();
}

#[gpui::test]
fn getting_started_clears_the_navigation_bar(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.getting_started_seen = false, cx);
        w.gs_open_at(2, true, cx);
    });
    for d in [GESTURE, THREE_BUTTON, NONE, SIDE_BARS, LANDSCAPE] {
        show(cx, &ws, d);
        let gap = if d.size.0 < 600. { GAP } else { 0. };
        assert_clear(cx, d, &["gs-next", "gs-back"], gap);
    }
    clear_safe();
}

#[gpui::test]
fn the_history_drawer_clears_the_bars(cx: &mut TestAppContext) {
    let (ws, cx) = note(cx);
    show(cx, &ws, GESTURE);
    let id = ws.read_with(cx, |w, _| w.current.clone().expect("a note is open"));
    ws.update_in(cx, |w, window, cx| w.open_history(&id, window, cx));
    for d in [GESTURE, THREE_BUTTON, SIDE_BARS, TABLET] {
        show(cx, &ws, d);
        assert_clear(cx, d, &["history-snapshot"], GAP);
        assert_clear(cx, d, &["history-drawer"], 0.);
    }
    clear_safe();
}

#[gpui::test]
fn the_sheets_clear_the_navigation_bar(cx: &mut TestAppContext) {
    let (ws, cx) = note(cx);
    for d in PHONES {
        show(cx, &ws, d);
        ws.update(cx, |w, cx| w.open_outline_sheet(cx));
        show(cx, &ws, d);
        assert_clear(cx, d, &["outline-list"], GAP);
        ws.update(cx, |w, cx| w.close_outline_sheet(cx));
        show(cx, &ws, d);
        ws.update_in(cx, |w, window, cx| w.open_note_sheet(window, cx));
        show(cx, &ws, d);
        assert_clear(cx, d, &["note-sheet-list"], GAP);
        ws.update(cx, |w, cx| w.close_note_sheet(cx));
        show(cx, &ws, d);
    }
    clear_safe();
}

#[gpui::test]
fn the_consent_sheet_clears_the_bars(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    let (ws, cx) = open_with_note(cx);
    show(cx, &ws, GESTURE);
    super::ready_remote(&ws, cx);
    show(cx, &ws, GESTURE);
    ws.update(cx, |_, cx| crate::delu_consent::review(cx));
    for d in [GESTURE, THREE_BUTTON, NONE, SIDE_BARS, LANDSCAPE] {
        show(cx, &ws, d);
        let gap = if d.size.0 < 600. { GAP } else { 0. };
        assert_clear(cx, d, &["consent-turn-on", "consent-not-now"], gap);
    }
    clear_safe();
}

#[gpui::test]
fn the_graphs_panel_sheet_and_toast_clear_the_bars(cx: &mut TestAppContext) {
    let (ws, cx) = note(cx);
    for d in PHONES {
        show(cx, &ws, d);
        ws.update(cx, |w, cx| w.show_toast("Saved", cx));
        show(cx, &ws, d);
        assert_clear(cx, d, &["toaster"], GAP);
    }
    ws.update_in(cx, |w, window, cx| w.gx_toggle_panel(window, cx));
    for d in PHONES {
        show(cx, &ws, d);
        assert_clear(cx, d, &["gx-panel-foot"], 0.);
    }
    clear_safe();
}

#[gpui::test]
fn the_search_chips_clear_the_navigation_bar(cx: &mut TestAppContext) {
    let (ws, cx) = note(cx);
    show(cx, &ws, GESTURE);
    cx.dispatch_action(crate::app::FocusSearch);
    for d in PHONES {
        show(cx, &ws, d);
        assert_clear(cx, d, &["chip-cmd", "chip-blk", "pal-chips"], 0.);
    }
    clear_safe();
}

#[gpui::test]
fn settings_last_rows_scroll_clear_of_the_navigation_bar(cx: &mut TestAppContext) {
    let (ws, cx) = note(cx);
    for bottom in [24., 48.] {
        // short enough that the list of pages scrolls
        let d = Device {
            name: "short phone",
            size: (360., 340.),
            safe: inset(24., 0., bottom, 0.),
        };
        ws.update(cx, |w, cx| {
            w.open_settings(crate::settings::Page::General, cx);
            crate::delu_settings::set_phone_list(true, cx);
        });
        show(cx, &ws, d);
        super::wheel_at(cx, (180., 250.), -4000.);
        show(cx, &ws, d);
        assert_clear(cx, d, &["settings-list-row-About"], 0.);
    }
    clear_safe();
}

#[gpui::test]
fn a_comment_sheet_reaches_the_edge_and_keeps_its_buttons_clear(cx: &mut TestAppContext) {
    let (ws, cx) = note(cx);
    super::seed_comments(&ws, cx, 1);
    for d in PHONES {
        show(cx, &ws, d);
        ws.update_in(cx, |w, window, cx| {
            w.reader_select(Some("seeded-0".into()), window, cx)
        });
        // the sheet rises from the edge: let it land
        for _ in 0..10 {
            cx.run_until_parked();
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(50));
        }
        show(cx, &ws, d);
        let sheet = cx.debug_bounds("touch-sheet").expect("the sheet");
        assert!(
            (f32::from(sheet.bottom()) - d.size.1).abs() < 0.5,
            "{}: the sheet's fill runs to the screen's edge: {sheet:?}",
            d.name
        );
        assert_clear(cx, d, &["sheet-close"], 0.);
        // a note's own buttons end the sheet: they keep the gap above the gesture or button bar
        assert_clear(cx, d, &["own-edit", "own-delete"], GAP);
        ws.update_in(cx, |w, window, cx| w.reader_select(None, window, cx));
        show(cx, &ws, d);
    }
    clear_safe();
}

/// Every one of `names` is above an on-screen keyboard of `kb` in a window `h` tall.
#[track_caller]
fn assert_above_keyboard(cx: &mut VisualTestContext, h: f32, kb: f32, names: &[&'static str]) {
    for &name in names {
        let b = cx
            .debug_bounds(name)
            .unwrap_or_else(|| panic!("{name} is drawn"));
        assert!(
            f32::from(b.bottom()) <= h - kb + 0.5,
            "{name} is behind the keyboard (top at {}): {b:?}",
            h - kb
        );
    }
}

/// A note row's menu is eleven rows of 44 under a finger (DESIGN.md 10b): taller than a small
/// phone has left over its keyboard, so it stops there and scrolls.
#[gpui::test]
fn a_long_menu_stands_on_the_keyboard_and_scrolls(cx: &mut TestAppContext) {
    const SMALL: Device = Device {
        name: "small phone",
        size: (360., 693.),
        safe: inset(0., 0., 0., 0.),
    };
    let (ws, cx) = open_with_note(cx);
    set_keyboard(320.);
    show(cx, &ws, SMALL);
    ws.update(cx, |w, cx| {
        let id = w.current.clone().expect("a note is open");
        w.row_menu = Some(crate::app::RowMenu {
            top: w.store.key(&id).folder().to_string(),
            id,
            pos: gpui::point(gpui::px(40.), gpui::px(160.)),
            corner: gpui::Anchor::TopLeft,
            sub: false,
            batch: false,
            from: None,
        });
        cx.notify();
    });
    show(cx, &ws, SMALL);
    let menu = cx.debug_bounds("row-menu").expect("the menu");
    let whole = ws.read_with(cx, |w, _| {
        let row = w.store.key(w.current.as_ref().expect("a note is open"));
        crate::item_menu::height(&w.row_acts(&row, None))
    });
    assert_above_keyboard(cx, SMALL.size.1, 320., &["row-menu"]);
    assert!(f32::from(menu.top()) >= 0., "off the top: {menu:?}");
    assert!(
        f32::from(menu.size.height) < whole,
        "the whole list is not there at once, so it scrolls: {menu:?}"
    );
    set_keyboard(0.);
    clear_safe();
}

/// Seen on a phone: the keyboard, still up from the key field, covered the sheet's two answers.
#[gpui::test]
fn the_consent_sheet_stands_on_the_keyboard(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    let (ws, cx) = open_with_note(cx);
    show(cx, &ws, GESTURE);
    super::ready_remote(&ws, cx);
    set_keyboard(360.);
    show(cx, &ws, GESTURE);
    ws.update(cx, |_, cx| crate::delu_consent::review(cx));
    show(cx, &ws, GESTURE);
    assert_above_keyboard(
        cx,
        GESTURE.size.1,
        360.,
        &["consent-turn-on", "consent-not-now"],
    );
    set_keyboard(0.);
    clear_safe();
}

#[gpui::test]
fn getting_started_stands_on_the_keyboard(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.getting_started_seen = false, cx);
        w.gs_open_at(2, true, cx);
    });
    set_keyboard(360.);
    show(cx, &ws, GESTURE);
    assert_above_keyboard(cx, GESTURE.size.1, 360., &["gs-next", "gs-back"]);
    set_keyboard(0.);
    clear_safe();
}

/// Seen on a phone on its side: the keyboard left only the search field to see.
#[gpui::test]
fn search_on_its_side_stands_on_the_keyboard(cx: &mut TestAppContext) {
    let (ws, cx) = note(cx);
    set_keyboard(230.);
    show(cx, &ws, LANDSCAPE);
    cx.dispatch_action(crate::app::FocusSearch);
    show(cx, &ws, LANDSCAPE);
    assert_above_keyboard(cx, LANDSCAPE.size.1, 230., &["search-dialog"]);
    set_keyboard(0.);
    clear_safe();
}

#[gpui::test]
fn the_history_timeline_keeps_clear_of_the_back_swipe(cx: &mut TestAppContext) {
    // two versions: the drawer draws its timeline
    let (ws, cx, ..) = super::history_scrub::two_versions(
        cx,
        "# Title\n\nThe first words.\n",
        "# Title\n\nThe second words, later.\n",
    );
    set_gestures((30., 30.));
    show(cx, &ws, GESTURE);
    let track = cx
        .debug_bounds("history-scrub-drawer")
        .expect("the timeline");
    assert!(
        f32::from(track.right()) <= GESTURE.size.0 - 30. + 0.5,
        "the timeline's end is in the back swipe's strip: {track:?}"
    );
    clear_safe();
}

/// The note's editor takes the keys, its caret at the end of the last paragraph.
fn type_at_the_end(cx: &mut VisualTestContext, ws: &Entity<Workspace>) {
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
}

/// The caret's line, top and bottom, in window coordinates.
fn caret_line(cx: &mut VisualTestContext, ws: &Entity<Workspace>) -> (f32, f32) {
    ws.read_with(cx, |w, cx| {
        let ed = w.editor.as_ref().expect("the note is open").read(cx);
        let (at, line) = ed.touch_caret_point().expect("the caret is laid out");
        (f32::from(at.y), f32::from(at.y + line))
    })
}

/// Seen on a phone on its side: the title bar and the keyboard toolbar left room for one line.
#[gpui::test]
fn typing_on_its_side_keeps_the_whole_line_in_view(cx: &mut TestAppContext) {
    const KEYBOARD: f32 = 274.;
    let (ws, cx) = note(cx);
    set_keyboard(KEYBOARD);
    show(cx, &ws, LANDSCAPE);
    type_at_the_end(cx, &ws);
    show(cx, &ws, LANDSCAPE);
    assert!(
        cx.debug_bounds("region-top-bar").is_none(),
        "the title bar gives way"
    );
    assert!(cx.debug_bounds("region-status-bar").is_none());
    assert!(
        cx.debug_bounds("kb-toolbar").is_none(),
        "the toolbar gives way"
    );
    let (top, bottom) = caret_line(cx, &ws);
    assert!(
        bottom <= LANDSCAPE.size.1 - KEYBOARD + 0.5,
        "the caret's line {top}..{bottom} is under the keyboard"
    );
    // room above it for the line before, a paragraph's gap between them
    let line = crate::editor_theme::body_line() + crate::editor_theme::block_gap();
    assert!(
        top - LANDSCAPE.safe.top >= line - 0.5,
        "no second line above the caret's at {top}"
    );
    // the keyboard closed: the title bar and status strip are back
    set_keyboard(0.);
    show(cx, &ws, LANDSCAPE);
    assert!(cx.debug_bounds("region-top-bar").is_some());
    assert!(cx.debug_bounds("region-status-bar").is_some());
    clear_safe();
}

/// Only a short window gives its title bar and toolbar away.
#[gpui::test]
fn typing_in_a_tall_window_keeps_the_title_bar(cx: &mut TestAppContext) {
    let (ws, cx) = note(cx);
    set_keyboard(300.);
    show(cx, &ws, TABLET);
    type_at_the_end(cx, &ws);
    show(cx, &ws, TABLET);
    assert!(cx.debug_bounds("region-top-bar").is_some());
    assert!(cx.debug_bounds("region-status-bar").is_some());
    assert!(cx.debug_bounds("kb-toolbar").is_some());
    set_keyboard(0.);
    clear_safe();
}

#[gpui::test]
fn the_keyboard_toolbar_keys_clear_the_side_bars(cx: &mut TestAppContext) {
    set_keyboard(180.);
    let (ws, cx) = note(cx);
    show(cx, &ws, SIDE_BARS);
    // the caret in the body, as a tap in the text leaves it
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
    show(cx, &ws, SIDE_BARS);
    let bar = cx.debug_bounds("kb-toolbar").expect("the toolbar");
    assert!(
        (f32::from(bar.size.width) - SIDE_BARS.size.0).abs() < 0.5,
        "the bar's fill runs to both edges: {bar:?}"
    );
    // the last key on the right
    let hide = cx.debug_bounds("tb-hide").expect("Hide keyboard");
    assert!(
        f32::from(hide.right()) <= SIDE_BARS.size.0 - SIDE_BARS.safe.right + 0.5,
        "Hide keyboard is under the side bar: {hide:?}"
    );
    set_keyboard(0.);
    clear_safe();
}

#[gpui::test]
fn a_row_menu_and_a_dialog_stay_clear_of_the_bars(cx: &mut TestAppContext) {
    let (ws, cx) = note(cx);
    let id = ws.read_with(cx, |w, _| w.current.clone().expect("a note is open"));
    for d in [GESTURE, THREE_BUTTON, SIDE_BARS] {
        ws.update(cx, |w, cx| {
            w.mobile.drawer = true;
            cx.notify();
        });
        show(cx, &ws, d);
        let at = gpui::point(gpui::px(d.size.0 - 10.), gpui::px(d.size.1 - 5.));
        ws.update_in(cx, |w, window, cx| {
            let row = w.store.key(&id);
            w.open_touch_row_menu_at(&row, at, gpui::Anchor::TopLeft, true, window, cx)
        });
        show(cx, &ws, d);
        assert_clear(cx, d, &["row-menu"], 0.);
        cx.simulate_keystrokes("escape");
        ws.update_in(cx, |w, window, cx| {
            w.open_move(vec![id.clone()], window, cx)
        });
        show(cx, &ws, d);
        assert_clear(cx, d, &["dialog-card"], 0.);
        ws.update(cx, |w, cx| {
            w.move_dlg = None;
            cx.notify();
        });
    }
    clear_safe();
}
