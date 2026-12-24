//! Whole-window smoke tests, bars, hit-testing and devtools region probes.
//!
//! Tests moved verbatim from `app::render_tests`; library data is temporary.

use super::settings::draw_until_view;
use super::{
    SIZES, a_card, assert_inside, caret_point, draw, long_note, open, open_files,
    open_in_subfolder, open_page, open_with_note, open_with_text, select_text, text_block,
    touch_device,
};
use crate::app::{View, Workspace};
use crate::delu_graph::ui::Mode;
use crate::settings::Page;
use gpui::{GlyphProbeEntry, Modifiers, MouseButton, TestAppContext, VisualTestContext, px};

#[gpui::test]
fn main_views_draw(cx: &mut TestAppContext) {
    let (ws, cx) = open(cx);
    for s in SIZES {
        draw(cx, &ws, s);
        for v in [
            View::Default,
            View::Folder,
            View::Trash,
            View::Quick(crate::delu_shell::Quick::Pinned),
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
        Page::Appearance,
        Page::Reader,
        Page::Sync,
        Page::Shortcuts,
        #[cfg(feature = "perf-hud")]
        Page::Developer,
        Page::About,
    ];
    for s in SIZES {
        for p in pages {
            ws.update(cx, |w, cx| w.open_settings(p, cx));
            draw(cx, &ws, s);
        }
    }
}

/// The sidebar toggle is in one place on every screen and width, open or closed, and it works
/// from both states. Screens: the note, the Graph, Table, a folder page, Trash, Settings, Home
/// and a Pinned page. (The palette is a modal layer over the screen, not a screen: its own close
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
        "note", "graph", "table", "folder", "trash", "settings", "home", "pinned",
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
                        _ => w.show_view(View::Quick(crate::delu_shell::Quick::Pinned), cx),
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
                    continue; // this control is not drawn at this width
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
    // The Appearance column grew (Paper mode, Titles travel rows): the fog
    // switch now paints below a 900 px fold, so give the window height for
    // this segment (the next draw at 900 restores it).
    if let Some(fog0) = cx.debug_bounds("pref-fog")
        && fog0.origin.y > px(820.)
    {
        draw(cx, &ws, (1440., 1100.));
    }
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
    // Inbox is a fixed row (with its count), present even when every note is filed.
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

/// What a press at `(x, y)` asks of the window once the pointer moves: true when the strip starts
/// a window move (on the press, or on Linux with the first move).
fn drags_at(cx: &mut VisualTestContext, x: f32, y: f32) -> bool {
    crate::ui::TITLE_BAR_ACTS.with(|a| a.borrow_mut().clear());
    let at = gpui::point(px(x), px(y));
    cx.simulate_mouse_move(at, None, Default::default());
    cx.simulate_mouse_down(at, gpui::MouseButton::Left, Default::default());
    cx.simulate_mouse_move(at, gpui::MouseButton::Left, Default::default());
    crate::ui::TITLE_BAR_ACTS.with(|a| !a.borrow().is_empty())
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
                    // every 16 px: a control or the empty strip is wider than that, so
                    // the share is the same as at 8 px, in half the draws
                    x += 16.;
                }
                // A phone's Settings bar is mostly controls: the exit row named after the place
                // it goes back to, the title and the close. Its empty strip is narrow by design,
                // so the share there is smaller (QA 49: 9 to 10 of 49 points at 390, under load).
                let need = if w <= 390. && page == "settings" {
                    3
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
            for sel in ["gx-pill-tb-tens", "gx-layout", "gx-pill-tb-props"] {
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

/// QA 24 item 7 under the owner's one rule (2026-12-16): at medium widths the title
/// keeps its minimum, sidebar shown or not; the whole title waits for a wide bar.
#[gpui::test]
fn the_title_keeps_its_minimum_at_medium_widths(cx: &mut TestAppContext) {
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
        // The owner's one rule (2026-12-16): the title keeps its minimum while
        // every earlier step has its room; the whole title waits for the wide bar.
        let got = f32::from(title.size.width);
        if w >= 900. {
            assert!(
                got >= 200. - 1.,
                "the title is cut under its minimum at {w}, sidebar {sidebar}: {got}"
            );
        } else {
            assert!(
                got > 0.,
                "the title is drawn at {w}, sidebar {sidebar}: {got}"
            );
        }
    }
}

fn graph_hint_probe(
    cx: &mut VisualTestContext,
    ws: &gpui::Entity<Workspace>,
    size: (f32, f32),
) -> Vec<GlyphProbeEntry> {
    draw(cx, ws, size);
    ws.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    let mut last = Vec::new();
    for _ in 0..16 {
        gpui::start_glyph_probe();
        ws.update(cx, |_, cx| cx.notify());
        let ran = cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let painted = gpui::take_glyph_probe();
        if !painted.is_empty() {
            last = painted;
        }
        if ran == 0 {
            break;
        }
    }
    let mut seen = std::collections::HashSet::new();
    last.retain(|entry| {
        seen.insert((
            entry.0, entry.1, entry.2, entry.3, entry.4, entry.5, entry.6, entry.7,
        ))
    });
    last.into_iter()
        .filter(|entry| entry.0 == crate::delu_shell::GRAPH_HINT_PROBE_TAG)
        .collect()
}

/// The Graph hint is the picture, not three separated advances: the exact faces, glyph ids, ink
/// rects and every frame of a text drag must be the same as the design's `⇧⌘G` at 10 px.
#[gpui::test]
fn graph_sidebar_shortcut_is_shaped_in_the_key_faces(cx: &mut TestAppContext) {
    use crate::shortcuts::{KeyHints, set_key_hints_for_test};
    // The design's hint is the Mac notation, `⇧⌘G`; off a Mac the row writes `Ctrl+Shift+G`.
    set_key_hints_for_test(Some(KeyHints::Mac));
    let text = "\u{21e7}\u{2318}G";
    let (ws, cx) = open_with_text(cx, "# Parking\n\none two three four five six\n");
    let cap = cx
        .debug_bounds("sidebar-shortcut-graph")
        .expect("the Graph row draws its key hint");

    // What the key-hint face *should* shape, from the same text system the app paints with.
    let expected: Vec<(usize, gpui::FontId, gpui::GlyphId)> = cx.update(|window, _| {
        let font = crate::design::badge::key_hint_font();
        let string: gpui::SharedString = text.into();
        let run = gpui::TextRun {
            len: string.len(),
            font,
            color: gpui::black(),
            ..Default::default()
        };
        let lines = window
            .text_system()
            .shape_text(string, px(10.), &[run], None, None)
            .expect("the hint shapes");
        lines[0]
            .runs()
            .iter()
            .flat_map(|run| {
                run.glyphs
                    .clone()
                    .into_iter()
                    .map(move |g| (g.index, run.font_id, g.id))
            })
            .collect()
    });
    assert_eq!(expected.len(), 3, "the hint is three glyphs: {expected:?}");

    let first = graph_hint_probe(cx, &ws, (1440., 900.));
    assert_eq!(
        first.len(),
        3,
        "the painted hint is three glyphs: {first:?}"
    );
    assert_eq!(
        first.iter().map(|e| e.4).collect::<Vec<_>>(),
        vec![0, 3, 6],
        "the design's exact text, with no inserted spaces"
    );
    for (entry, (index, font, glyph)) in first.iter().zip(expected.iter()) {
        assert_eq!(entry.4, *index, "byte index");
        assert_eq!(entry.1, *font, "the glyph's face");
        assert_eq!(entry.2, *glyph, "the glyph's id");
        assert_ne!(entry.2, gpui::GlyphId(0), "no .notdef in the hint");
        assert_eq!(entry.3, px(10.), "the design's 10 px hint size: {entry:?}");
    }

    // CoreText's probe reports one resolved font id for the whole line, and its raster-bounds
    // call is empty for those ids, so ink comes from the bundled faces themselves: the same
    // outlines the text system shapes, at the probe's painted origins.
    let face =
        |path: &str| ttf_parser::Face::parse(crate::assets::get(path).expect(path), 0).expect(path);
    let mono = face("fonts/delu/GeistMono-Medium.ttf");
    let symbol = face("fonts/delu/DeluSymbols.ttf");
    let chars = ['⇧', '⌘', 'G'];
    let rects: Vec<gpui::Bounds<gpui::Pixels>> = first
        .iter()
        .zip(chars)
        .map(|(entry, ch)| {
            let (font, upem) = if symbol.glyph_index(ch).is_some() {
                (&symbol, symbol.units_per_em() as f32)
            } else {
                (&mono, mono.units_per_em() as f32)
            };
            let id = font.glyph_index(ch).expect("the hint glyph is bundled");
            let box_ = font
                .glyph_bounding_box(id)
                .expect("the glyph has an outline");
            let scale = f32::from(entry.3) / upem;
            gpui::Bounds::new(
                gpui::point(
                    gpui::px(f32::from(entry.5.x) + f32::from(box_.x_min) * scale),
                    gpui::px(f32::from(entry.5.y) - f32::from(box_.y_max) * scale),
                ),
                gpui::size(
                    gpui::px(f32::from(box_.x_max - box_.x_min) * scale),
                    gpui::px(f32::from(box_.y_max - box_.y_min) * scale),
                ),
            )
        })
        .collect();
    for rect in &rects {
        assert!(
            f32::from(rect.origin.y) >= f32::from(cap.top()) - 3.
                && f32::from(rect.origin.y) + f32::from(rect.size.height)
                    <= f32::from(cap.bottom()) + 3.,
            "the glyph's ink stays inside the row's line box: {rect:?} in {cap:?}"
        );
    }
    for pair in rects.windows(2) {
        let left = f32::from(pair[0].origin.x) + f32::from(pair[0].size.width);
        let right = f32::from(pair[1].origin.x);
        assert!(
            left < right,
            "key glyphs must not intersect: {left} >= {right}"
        );
        // The design's device-2x crop has 2 px (1 CSS px) between ⇧ and ⌘ and between ⌘ and G.
        assert!(
            right - left >= 1.,
            "the design leaves a 1 px gap between hint glyphs: {left} -> {right}"
        );
    }
    let ink_width =
        f32::from(rects.last().expect("three glyphs").right()) - f32::from(rects[0].origin.x);
    assert!(
        ink_width <= 18.,
        "the hint fits the design's width: {ink_width}"
    );

    let identity = |e: &GlyphProbeEntry| (e.0, e.1, e.2, e.3, e.4, e.5, e.6, e.7);
    let identities = |entries: &[GlyphProbeEntry]| entries.iter().map(identity).collect::<Vec<_>>();
    let rest = identities(&first);
    assert_eq!(
        identities(&graph_hint_probe(cx, &ws, (1440., 900.))),
        rest,
        "a redraw is identical"
    );

    let (block, len) = text_block(&ws, cx);
    select_text(&ws, cx, block, 1, 8);
    draw(cx, &ws, (1440., 900.));
    let press = caret_point(&ws, cx, block, 2) + gpui::point(px(2.), px(6.));
    let target = caret_point(&ws, cx, block, len.saturating_sub(2)) + gpui::point(px(60.), px(6.));
    cx.simulate_mouse_down(press, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(target, Some(MouseButton::Left), Modifiers::none());
    let held = graph_hint_probe(cx, &ws, (1440., 900.));
    assert_eq!(
        identities(&held),
        rest,
        "a held text drag paints no second hint"
    );
    cx.simulate_mouse_up(target, MouseButton::Left, Modifiers::none());
    assert_eq!(
        identities(&graph_hint_probe(cx, &ws, (1440., 900.))),
        rest,
        "the hint is unchanged after the drop"
    );

    // The device decides next: a phone with no keyboard shows no hints, with one the Mac notation.
    set_key_hints_for_test(None);
    touch_device(cx, false);
    ws.update(cx, |w, _| w.mobile.drawer = true);
    assert!(
        graph_hint_probe(cx, &ws, (390., 844.)).is_empty(),
        "a phone without a hardware keyboard shows no key hints"
    );
    set_key_hints_for_test(Some(KeyHints::Mac));
    touch_device(cx, true);
    let phone = graph_hint_probe(cx, &ws, (390., 844.));
    set_key_hints_for_test(None);
    assert!(
        phone.is_empty() || identities(&phone) == rest,
        "the drawer never paints a third hint shape: {phone:?}"
    );
}

/// A note's sheet or selected card is a layer on that note only. Once a full-page surface replaces
/// it, neither can swallow the close: the X leaves Settings and two Escs step page, list, note.
#[gpui::test]
fn a_note_layer_is_no_layer_on_settings_or_the_graph(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    for card in [false, true] {
        let what = if card {
            "selected card"
        } else {
            "Connections sheet"
        };
        ws.update(cx, |w, cx| {
            w.gx.note_connections = true;
            if card {
                w.reader.selected = Some("qa-note-layer".into());
            }
            w.open_settings(Page::Reader, cx);
        });
        draw(cx, &ws, (390., 844.));
        assert!(
            !ws.read_with(cx, |w, _| w.nav_layer_open()),
            "{what}: a note's layer is no layer on Settings"
        );
        let b = cx
            .debug_bounds("settings-close")
            .or_else(|| {
                let back = cx
                    .debug_bounds("settings-back")
                    .unwrap_or_else(|| panic!("{what}: phone page back is drawn"));
                cx.simulate_click(back.center(), gpui::Modifiers::none());
                draw(cx, &ws, (390., 844.));
                cx.debug_bounds("settings-close")
            })
            .unwrap_or_else(|| panic!("{what}: the exit is drawn"));
        cx.simulate_click(b.center(), gpui::Modifiers::none());
        draw_until_view(
            cx,
            &ws,
            (390., 844.),
            View::Doc,
            &format!("{what}: X leaves"),
        );

        ws.update(cx, |w, cx| {
            w.open_settings(Page::Reader, cx);
            crate::delu_settings::set_phone_list(false, cx);
        });
        draw(cx, &ws, (390., 844.));
        for _ in 0..2 {
            cx.simulate_keystrokes("escape");
            draw(cx, &ws, (390., 844.));
        }
        assert_eq!(
            ws.read_with(cx, |w, _| w.view),
            View::Doc,
            "{what}: two Escs leave Settings"
        );
        ws.update(cx, |w, _| {
            w.gx.note_connections = false;
            w.reader.selected = None;
        });
    }
}

/// An overlay above the page covers the editor's hover handle and takes its floating layers with
/// it: the handle used to be a deferred draw that painted over the drawer and Settings (owner's
/// screenshot). It is part of the page now, so the drawer covers it and takes the press meant for
/// it; Settings replaces the page.
#[gpui::test]
fn an_overlay_covers_the_editors_block_handle_and_its_press_area(cx: &mut TestAppContext) {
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
    crate::design::motion::freeze(Some(std::time::Duration::ZERO));
    cx.simulate_click(b.center(), gpui::Modifiers::none());
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(400)));
    draw(cx, &ws, (390., 844.));
    assert!(
        ws.read_with(cx, |w, _| w.mobile.drawer),
        "the drawer is open"
    );
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        assert!(e.covered, "the editor knows the drawer covers it");
    });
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
        "Settings replaces the page, handle and all"
    );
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
    assert!(
        cx.debug_bounds("pal-cap-- []").is_none(),
        "no Turn-block cap without a keyboard either (QA3)"
    );
    // QA3: the bottom chip row clipped at the phone's right edge; every chip
    // fits inside it — at 390 and at 360 (the compact phone chips).
    let all_chips_fit = |cx: &mut VisualTestContext| {
        let chips = cx.debug_bounds("pal-chips").expect("the chip row");
        for chip in ["chip-cmd", "chip-tag", "chip-link", "chip-blk"] {
            let b = cx.debug_bounds(chip).unwrap_or_else(|| panic!("{chip}"));
            assert!(
                b.right() <= chips.right() + px(1.),
                "{chip} runs past the chip row: {b:?} vs {chips:?}"
            );
        }
    };
    all_chips_fit(cx);
    draw(cx, &ws, (360., 844.));
    all_chips_fit(cx);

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
    // Item 11: on a phone the drawer search never shows the ⌘K chip, keyboard or not.
    assert!(
        cx.debug_bounds("sb-search-hint").is_none(),
        "no search hint chip on the phone drawer"
    );
    set_key_hints_for_test(None);
}

/// The sidebar Graph hint takes the platform notation from the one path
/// (`shortcuts::hint`): rendered as Linux/Windows writes it, the painted glyphs
/// are Ctrl+Shift+G's and no ⌘ glyph is shaped (VM finding: Linux showed ⇧⌘G).
#[gpui::test]
fn the_sidebar_graph_hint_writes_no_cmd_glyph_off_a_mac(cx: &mut TestAppContext) {
    use crate::shortcuts::{KeyHints, set_key_hints_for_test};
    set_key_hints_for_test(Some(KeyHints::Pc));
    let (ws, cx) = open_with_text(cx, "# Parking\n\none two three four five six\n");
    draw(cx, &ws, (1440., 900.));
    assert!(
        cx.debug_bounds("sidebar-shortcut-graph").is_some(),
        "the Graph row draws its key hint"
    );
    let painted = graph_hint_probe(cx, &ws, (1440., 900.));
    // What "Ctrl+Shift+G" should shape, from the same text system the app paints with.
    let expected: Vec<(usize, gpui::FontId, gpui::GlyphId)> = cx.update(|window, _| {
        let font = crate::design::badge::key_hint_font();
        let string: gpui::SharedString = "Ctrl+Shift+G".into();
        let run = gpui::TextRun {
            len: string.len(),
            font,
            color: gpui::black(),
            ..Default::default()
        };
        let lines = window
            .text_system()
            .shape_text(string, px(10.), &[run], None, None)
            .expect("the Pc hint shapes");
        lines[0]
            .runs()
            .iter()
            .flat_map(|run| {
                run.glyphs
                    .clone()
                    .into_iter()
                    .map(move |g| (g.index, run.font_id, g.id))
            })
            .collect()
    });
    assert_eq!(
        painted.len(),
        expected.len(),
        "the painted Pc hint is Ctrl+Shift+G, not the three Mac glyphs: {painted:?}"
    );
    for (entry, (index, font, glyph)) in painted.iter().zip(expected.iter()) {
        assert_eq!(entry.4, *index, "byte index");
        assert_eq!(entry.1, *font, "the glyph's face");
        assert_eq!(entry.2, *glyph, "the glyph's id");
        assert_ne!(entry.2, gpui::GlyphId(0), "no .notdef in the hint");
    }
    set_key_hints_for_test(None);
}

// ---- GPU UI ideas D1–D3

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
    // The margin's freshness window (`FRESH_MS`) reads the reader's wall clock: pin it to
    // the instant the run starts, so a slow draw under load cannot expire the note between
    // the run and the last frame. Cards are stamped from the same clock.
    let run_at = crate::delu_reader::clock::now_ms();
    crate::clock::set_unix_ms(run_at);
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

/// delu (patch 0147): editing one long line reuses the previous frame's
/// shaping for its unchanged prefix. The reused layout must be exactly the
/// cold layout — glyphs, positions and wrap boundaries — for appends,
/// mid-line edits, truncations and start edits (the fallback).
#[gpui::test]
fn edited_line_prefix_reuse_matches_cold_shape(cx: &mut TestAppContext) {
    use gpui::Styled as _;
    type Snap = (
        gpui::Pixels,
        usize,
        Vec<(gpui::GlyphId, usize, gpui::Point<gpui::Pixels>, bool)>,
        Vec<gpui::WrapBoundary>,
    );
    fn snap(line: &gpui::WrappedLine) -> Snap {
        (
            line.width(),
            line.len(),
            line.runs()
                .iter()
                .flat_map(|run| {
                    run.glyphs
                        .iter()
                        .map(|g| (g.id, g.index, g.position, g.is_emoji))
                })
                .collect(),
            line.wrap_boundaries().to_vec(),
        )
    }
    // Shapes one line in a fresh window's draw (so finish_frame runs and the
    // layout lands in the previous-frame cache the next shape reuses from).
    struct ShapeView(
        std::rc::Rc<std::cell::RefCell<Option<Snap>>>,
        gpui::SharedString,
        f32,
    );
    impl gpui::Render for ShapeView {
        fn render(
            &mut self,
            _: &mut gpui::Window,
            _: &mut gpui::Context<Self>,
        ) -> impl gpui::IntoElement {
            let slot = self.0.clone();
            let text = self.1.clone();
            let width = self.2;
            gpui::canvas(
                |_, _, _| {},
                move |_, _, window, _| {
                    let run = gpui::TextRun {
                        len: text.len(),
                        font: gpui::font(".AppleSystemUIFont"),
                        color: gpui::black(),
                        ..Default::default()
                    };
                    let lines = window
                        .text_system()
                        .shape_text(text, gpui::px(16.), &[run], Some(gpui::px(width)), None)
                        .expect("the line shapes");
                    *slot.borrow_mut() = Some(snap(&lines[0]));
                },
            )
            .size_full()
        }
    }
    fn shape(cx: &mut TestAppContext, text: &str, width: f32) -> Snap {
        let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
        cx.add_window(|_, _| ShapeView(slot.clone(), text.into(), width));
        slot.borrow_mut().take().expect("the shape view painted")
    }
    fn assert_case(cx: &mut TestAppContext, old: &str, new: &str, width: f32) {
        let _ = shape(cx, old, width);
        let reused = shape(cx, new, width);
        let mut cold_cx = cx.new_app();
        let cold = shape(&mut cold_cx, new, width);
        assert_eq!(
            reused, cold,
            "edited line shapes identically with prefix reuse: {old:?} -> {new:?} at {width}px"
        );
    }
    let old = "the quick brown fox jumps over the lazy dog and keeps running until the line is long enough to wrap several times";
    assert_case(cx, old, &format!("{old} again"), 160.);
    assert_case(
        cx,
        old,
        "the quick brown fox jumps over the lazy cog and keeps running until the line is long enough to wrap several times",
        160.,
    );
    assert_case(cx, old, &old[..40], 160.);
    assert_case(cx, old, &format!("X{old}"), 160.);
}
