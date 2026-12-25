//! Phone chrome, drawer, settings, library, tensions and check surfaces.
//!
//! Tests moved verbatim from `app::render_tests`; library data is temporary.

use super::{
    TensionFilterProbe, assert_inside, block_with_text, body_text, caret_point, draw,
    draw_graph_until_ready, drawer_swipe, editor_focused, open_bytes_with, open_files,
    open_in_subfolder, open_with_a_tension, open_with_note, open_with_text, open_with_two_notes,
    phone_touch, plain_frame, ready_remote, select_text, text_block, utf16, wheel_at,
};
use crate::app::{View, Workspace};
use crate::delu_graph::ui::Mode;
use crate::settings::Page;
use gpui::{Entity, Focusable as _, TestAppContext, VisualTestContext, point, px, size};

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
    assert_inside(cx, "lib-footer", "lib-foot-text");
    let text = cx
        .debug_bounds("lib-foot-text")
        .expect("the drawer's words");
    let new = cx.debug_bounds("lib-new").expect("the drawer's New note");
    assert!(
        text.right() <= new.left() + px(4.),
        "the drawer's words run under New note: {text:?} vs {new:?}"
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

/// The opens a cold launch must not change: a note picked inside the app (the drawer's,
/// the palette's and a link's one path, `open`) puts the keys in the editor, a new note
/// starts focused for typing, and redraws without a reopen — a warm resume's shape —
/// leave the focus exactly as found. The Android-only half of the decision (a cold
/// launch there opens keyboard-down) is `launch_focus_tests` in app.rs, whose platform
/// comes in as a parameter; here, off Android, even the launch-restore open keeps the
/// desktop focus it always had.
#[gpui::test]
fn in_app_open_and_new_note_take_the_editor_focus(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_two_notes(cx);
    cx.update(|_window, cx| crate::delu_mobile::set_touch_for_test(cx, true));
    draw(cx, &ws, (390., 844.));
    let (current, other) = ws.read_with(cx, |w, _| {
        let current = w.current.clone().expect("a note is open");
        let other = w
            .entries
            .iter()
            .map(|e| e.id.clone())
            .find(|id| id != &current)
            .expect("a second note");
        (current, other)
    });
    assert!(
        editor_focused(&ws, cx),
        "the first note is open and focused"
    );
    ws.update_in(cx, |w, window, cx| w.open(&other, window, cx));
    draw(cx, &ws, (390., 844.));
    assert!(editor_focused(&ws, cx), "an in-app open focuses the editor");
    ws.update_in(cx, |w, window, cx| {
        w.try_open_at(&current, true, window, cx);
    });
    draw(cx, &ws, (390., 844.));
    assert!(
        editor_focused(&ws, cx),
        "off Android a launch-restore open keeps its focus"
    );
    draw(cx, &ws, (390., 844.));
    assert!(
        editor_focused(&ws, cx),
        "redraws with no reopen leave the focus as found"
    );
    ws.update_in(cx, |w, window, cx| w.create_doc(None, window, cx));
    draw(cx, &ws, (390., 844.));
    assert!(editor_focused(&ws, cx), "a new note is focused for typing");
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
    let asks = ws.read_with(cx, |w, _| w.mobile.keyboard_requests);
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
    crate::clock::advance(std::time::Duration::from_millis(400));
    draw(cx, &ws, (390., 844.));
    assert!(
        !ws.read_with(cx, |w, _| w.mobile.drawer),
        "the scrim closes it"
    );
    assert!(
        editor_focused(&ws, cx),
        "the keys go back to the note they were taken from"
    );
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note").read(cx);
        assert_eq!(e.core.sel, sel, "the caret and selection are still there");
    });
    // The keyboard stays down: the focus came back, but only a tap in the text asks for the IME.
    assert_eq!(
        ws.read_with(cx, |w, _| w.mobile.keyboard_requests),
        asks,
        "no IME request just from closing the drawer"
    );
    // a tap in the text keeps the editor's keys (and on Android brings the IME)
    let text = cx.debug_bounds("page-text").expect("the text column");
    cx.simulate_click(text.center(), gpui::Modifiers::none());
    draw(cx, &ws, (390., 844.));
    assert!(editor_focused(&ws, cx), "a tap on the text resumes typing");
    crate::delu_mobile::set_keyboard(0.);
}

/// Beta 3 (QA r7-76, r7-82, r7-83): the drawer is a layer that borrows the keys. Closed by its
/// toggle or by Esc, it gives them back to the note they came from, and a typed letter lands at
/// the caret. The keyboard stays down: only a tap in the text asks for the IME.
#[gpui::test]
fn closing_the_drawer_gives_the_keys_back_to_the_note(cx: &mut TestAppContext) {
    use delu_doc::editor::core::{Pos, Selection};
    let (ws, cx) = open_with_text(cx, "# Parking\n\nCities copy the same parking quota.\n");
    draw(cx, &ws, (900., 800.));
    // a caret at the end of the body, the note holding the keys
    let block = ws.update_in(cx, |w, window, cx| {
        let ed = w.editor.clone().expect("the note is open");
        let focus = ed.read(cx).focus.clone();
        window.focus(&focus, cx);
        ed.update(cx, |e, cx| {
            let block = e.core.units().last().expect("the body").id;
            let mut end = 0;
            e.core.doc.for_each_block(|b| {
                if b.id == block {
                    end = b.text.len();
                }
            });
            e.core.sel = Selection::caret(Pos::new(block, end));
            cx.notify();
            block
        })
    });
    draw(cx, &ws, (900., 800.));
    assert!(editor_focused(&ws, cx), "the note is being typed in");
    let asks = ws.read_with(cx, |w, _| w.mobile.keyboard_requests);
    let mut want = "Cities copy the same parking quota.".to_owned();
    for way in ["toggle", "escape"] {
        ws.update_in(cx, |w, window, cx| w.toggle_drawer(window, cx));
        draw(cx, &ws, (900., 800.));
        assert!(
            ws.read_with(cx, |w, _| w.mobile.drawer),
            "{way}: the drawer opens"
        );
        assert!(!editor_focused(&ws, cx), "{way}: the drawer has the keys");
        if way == "toggle" {
            ws.update_in(cx, |w, window, cx| w.toggle_drawer(window, cx));
        } else {
            cx.simulate_keystrokes("escape");
        }
        draw(cx, &ws, (900., 800.));
        assert!(
            !ws.read_with(cx, |w, _| w.mobile.drawer),
            "{way}: the drawer closes"
        );
        assert!(
            editor_focused(&ws, cx),
            "{way}: the keys go back to the note"
        );
        cx.simulate_input("x");
        cx.run_until_parked();
        want.push('x');
        let body = ws.read_with(cx, |w, cx| {
            let ed = w.editor.as_ref().expect("editor").read(cx);
            let mut text = String::new();
            ed.core.doc.for_each_block(|b| {
                if b.id == block {
                    text = b.text.plain_text();
                }
            });
            text
        });
        assert_eq!(body, want, "{way}: the letter lands at the caret");
    }
    assert_eq!(
        ws.read_with(cx, |w, _| w.mobile.keyboard_requests),
        asks,
        "no IME request from borrowing and giving back the keys"
    );
}

/// Owner, 11 Dec 2026: tapping any button on the note page puts the soft keyboard
/// down. The Links pill and Check me both blur the editor while the IME is up;
/// with no soft keyboard up (a hardware keyboard, the desktop) the same taps
/// dismiss nothing.
#[gpui::test]
fn note_page_buttons_dismiss_the_soft_keyboard(cx: &mut TestAppContext) {
    crate::delu_mobile::set_keyboard(320.);
    let (ws, cx) = open_with_text(cx, "# Parking\n\nCities copy the same parking quota.\n");
    // At desktop width the first open can land back on the folder page after a
    // draw: open the note explicitly, as the Connections tests do.
    let id = ws.read_with(cx, |w, _| w.current.clone().expect("the note is listed"));
    ws.update_in(cx, |w, window, cx| w.open(&id, window, cx));
    draw(cx, &ws, (1800., 900.));
    let focus_editor = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| {
        ws.update_in(cx, |w, window, cx| {
            let ed = w.editor.clone().expect("the note is open");
            let focus = ed.read(cx).focus.clone();
            window.focus(&focus, cx);
        });
        draw(cx, ws, (1800., 900.));
        assert!(editor_focused(ws, cx), "the note is being typed in");
    };
    focus_editor(&ws, cx);
    let hides = ws.read_with(cx, |w, _| w.mobile.keyboard_hides);
    let links = cx.debug_bounds("tb-conn").expect("the Links pill");
    cx.simulate_click(links.center(), gpui::Modifiers::none());
    draw(cx, &ws, (1800., 900.));
    ws.read_with(cx, |w, _| {
        assert!(w.gx.note_connections, "the Connections sheet opens");
        assert_eq!(
            w.mobile.keyboard_hides,
            hides + 1,
            "Links put the keyboard down"
        );
    });
    assert!(
        !editor_focused(&ws, cx),
        "the editor blurred with the keyboard"
    );
    focus_editor(&ws, cx);
    let check = cx.debug_bounds("reader-check").expect("Check me");
    cx.simulate_click(check.center(), gpui::Modifiers::none());
    draw(cx, &ws, (1800., 900.));
    ws.read_with(cx, |w, _| {
        assert_eq!(
            w.mobile.keyboard_hides,
            hides + 2,
            "Check me put the keyboard down too"
        );
    });
    assert!(!editor_focused(&ws, cx), "the editor blurred for Check me");
    // No soft keyboard up: the same buttons dismiss nothing.
    crate::delu_mobile::set_keyboard(0.);
    cx.update(|window, _| window.refresh());
    focus_editor(&ws, cx);
    let links = cx.debug_bounds("tb-conn").expect("the Links pill");
    cx.simulate_click(links.center(), gpui::Modifiers::none());
    draw(cx, &ws, (1800., 900.));
    ws.read_with(cx, |w, _| {
        assert_eq!(
            w.mobile.keyboard_hides,
            hides + 2,
            "no soft keyboard up: nothing to dismiss"
        );
    });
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
    // General's Web search picker, one every platform draws (Open links lists browsers only on macOS)
    ws.update(cx, |w, cx| w.open_settings(Page::General, cx));
    draw(cx, &ws, phone);
    let at = ws
        .read_with(cx, |w, _| {
            *w.pref_anchors
                .borrow()
                .get("search-engine")
                .expect("the Web search picker is drawn")
        })
        .center();
    cx.simulate_click(at, gpui::Modifiers::none());
    draw(cx, &ws, phone);
    inside(cx, "pref-menu");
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

/// The phone drawer's Today row opens the Today page in the main pane (the drawer
/// closes under it), like Pinned always did; a page row opens its note and Back
/// returns to the page. No row expands in the drawer.
#[gpui::test]
fn the_phone_drawer_today_row_opens_the_today_page(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    let note = ws.read_with(cx, |w, _| w.current.clone().expect("a note is open"));
    draw(cx, &ws, (390., 844.));
    // The drawer settles on the real clock (`motion::since`): pin its age past the
    // open and close spans so each lands on the first frame (the Pinned drawer's
    // flake-avoidance, shared here).
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(500)));
    let b = cx
        .debug_bounds("sidebar-toggle")
        .expect("the sidebar control");
    cx.simulate_click(b.center(), gpui::Modifiers::none());
    draw(cx, &ws, (390., 844.));
    assert!(ws.read_with(cx, |w, _| w.mobile.drawer));
    assert_eq!(
        ws.read_with(cx, |w, _| w.mobile.drawer_flow.p()),
        1.,
        "the drawer lands open"
    );
    let row = cx
        .debug_bounds("tr-quick-Today")
        .expect("Today in the drawer");
    cx.simulate_click(row.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    draw(cx, &ws, (390., 844.));
    ws.read_with(cx, |w, _| {
        assert!(!w.mobile.drawer, "the drawer closed under the page");
        assert_eq!(
            w.mobile.drawer_flow.p(),
            0.,
            "the close landed: no drawer hitboxes left"
        );
        assert_eq!(w.view, View::Quick(crate::delu_shell::Quick::Today));
    });
    assert!(cx.debug_bounds("today-heading").is_some(), "the Today page");
    let note_row = cx
        .update(|window, _| window.debug_bounds(&format!("today-row-{note}")))
        .expect("the Today page's row for the note");
    cx.simulate_click(note_row.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    draw(cx, &ws, (390., 844.));
    ws.read_with(cx, |w, _| {
        assert_eq!(w.view, View::Doc);
        assert_eq!(w.current.as_deref(), Some(note.as_str()));
    });
    cx.simulate_keystrokes("cmd-[");
    cx.run_until_parked();
    draw(cx, &ws, (390., 844.));
    ws.read_with(cx, |w, _| {
        assert_eq!(
            w.view,
            View::Quick(crate::delu_shell::Quick::Today),
            "Back returns to Today"
        )
    });
    crate::design::motion::freeze(None);
}

/// The drawer's opening scroll keeps both ends reachable: when the open note sits
/// within the first screen, the drawer lands at the head — the fixed quick rows
/// (Today, Inbox, Pinned, Graph) are drawn at the top and the current note's row
/// is drawn with them. A current note below the first screen is revealed instead
/// (QA 60 F3's `phone_rows_answer_where_they_paint_after_a_scroll_or_a_change`).
#[gpui::test]
fn the_phone_drawer_opens_at_its_head_when_the_current_note_is_in_view(cx: &mut TestAppContext) {
    let files: Vec<(String, String)> = (0..12)
        .map(|i| (format!("Note {i}"), format!("# Note {i}\n\nWords {i}.\n")))
        .collect();
    let (ws, cx) = open_files(cx, &files);
    let near = ws.read_with(cx, |w, _| {
        w.sidebar_model
            .rows
            .iter()
            .filter(|r| !r.folder && r.hidden.is_none())
            .nth(2)
            .map(|r| r.id.clone())
            .expect("a third tree note")
    });
    ws.update_in(cx, |w, window, cx| w.open(&near, window, cx));
    draw(cx, &ws, (390., 844.));
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(500)));
    let b = cx
        .debug_bounds("sidebar-toggle")
        .expect("the sidebar control");
    cx.simulate_click(b.center(), gpui::Modifiers::none());
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    assert!(ws.read_with(cx, |w, _| w.mobile.drawer));
    for name in [
        "tr-quick-Today",
        "tr-quick-Inbox",
        "tr-quick-Pinned",
        "tr-graph-graph",
    ] {
        let bounds = cx
            .debug_bounds(name)
            .unwrap_or_else(|| panic!("{name} drawn at the head of the opened drawer"));
        assert!(
            bounds.origin.y < px(400.),
            "{name} near the top of the opened drawer: {bounds:?}"
        );
    }
    assert!(
        cx.update(|window, _| window.debug_bounds(&format!("tr-doc-{near}")))
            .is_some(),
        "the current note's row is drawn with the head rows"
    );
    crate::design::motion::freeze(None);
}

/// At phone width the library's Today row opens the Today page listing every note;
/// the page bar's Back chevron returns to the library with its rows where they were
/// (Pinned's row top is unchanged), because nothing expanded in the list.
#[gpui::test]
fn the_phone_library_today_row_opens_its_page(cx: &mut TestAppContext) {
    let files: Vec<(String, String)> = (0..7)
        .map(|i| (format!("Note {i}"), format!("# Note {i}\n\nWords {i}.\n")))
        .collect();
    let (ws, cx) = open_files(cx, &files);
    let today_ids: Vec<String> = ws.read_with(cx, |w, _| {
        assert_eq!(w.sidebar_model.quick[0].len(), 7, "all seven edited today");
        w.sidebar_model.quick[0]
            .iter()
            .filter_map(|ix| w.entries.get(*ix))
            .map(|e| e.id.clone())
            .collect()
    });
    draw(cx, &ws, (390., 844.));
    ws.update(cx, |w, cx| w.show_view(View::Default, cx));
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    let pinned_y = cx
        .debug_bounds("tr-quick-Pinned")
        .expect("Pinned in the library")
        .origin
        .y;
    let row = cx
        .debug_bounds("tr-quick-Today")
        .expect("Today in the library");
    cx.simulate_click(row.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    draw(cx, &ws, (390., 844.));
    ws.read_with(cx, |w, _| {
        assert_eq!(w.view, View::Quick(crate::delu_shell::Quick::Today));
    });
    assert!(cx.debug_bounds("today-heading").is_some(), "the Today page");
    assert!(
        cx.update(|window, _| { window.debug_bounds(&format!("today-row-{}", today_ids[6])) })
            .is_some(),
        "the seventh Today note is on its page"
    );
    let back = cx
        .debug_bounds("phone-back")
        .expect("the phone Back chevron in the quick page bar");
    cx.simulate_click(back.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    ws.read_with(cx, |w, _| {
        assert_eq!(w.view, View::Default, "Back to the library")
    });
    assert_eq!(
        cx.debug_bounds("tr-quick-Pinned")
            .expect("Pinned in the library again")
            .origin
            .y,
        pinned_y,
        "Pinned's row top did not move"
    );
}

/// The phone library's Inbox row is fixed navigation too: there at zero, opening
/// the empty Inbox page.
#[gpui::test]
fn the_phone_library_inbox_row_is_there_at_zero(cx: &mut TestAppContext) {
    let files: Vec<(String, String)> = ["Alpha", "Beta"]
        .into_iter()
        .map(|n| (format!("Essays/{n}"), format!("# {n}\n\nWords.\n")))
        .collect();
    let (ws, cx) = open_files(cx, &files);
    draw(cx, &ws, (390., 844.));
    ws.update(cx, |w, cx| w.show_view(View::Default, cx));
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    ws.read_with(cx, |w, _| assert!(w.sidebar_model.quick[1].is_empty()));
    let row = cx
        .debug_bounds("tr-quick-Inbox")
        .expect("the Inbox row at zero");
    cx.simulate_click(row.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    draw(cx, &ws, (390., 844.));
    ws.read_with(cx, |w, _| {
        assert_eq!(w.view, View::Quick(crate::delu_shell::Quick::Inbox));
    });
    assert!(
        cx.debug_bounds("inbox-heading").is_some(),
        "the empty Inbox page"
    );
}

/// In the drawer Pinned keeps its page — the row opens it (drawer closing under
/// it), a pinned row opens the note, Back returns.
#[gpui::test]
fn the_phone_drawer_pinned_row_opens_the_pinned_page(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    let note = ws.read_with(cx, |w, _| w.current.clone().expect("a note is open"));
    ws.update(cx, |w, cx| w.toggle_pin(&note, cx));
    draw(cx, &ws, (390., 844.));
    // The drawer settles on the real clock (`motion::since`): pin its age past the open and
    // close spans so each lands on the first frame. A fixed number of draws is not a wait —
    // how far the close got decided whether the pinned row below was clickable at all, or a
    // drawer row behind the closing scrim took the tap instead (the flake: view stayed Pinned).
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(500)));
    let b = cx
        .debug_bounds("sidebar-toggle")
        .expect("the sidebar control");
    cx.simulate_click(b.center(), gpui::Modifiers::none());
    draw(cx, &ws, (390., 844.));
    assert!(ws.read_with(cx, |w, _| w.mobile.drawer));
    assert_eq!(
        ws.read_with(cx, |w, _| w.mobile.drawer_flow.p()),
        1.,
        "the drawer lands open"
    );
    let row = cx
        .debug_bounds("tr-quick-Pinned")
        .expect("Pinned in the drawer");
    cx.simulate_click(row.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    draw(cx, &ws, (390., 844.));
    ws.read_with(cx, |w, _| {
        assert!(!w.mobile.drawer, "the drawer closed under the page");
        assert_eq!(
            w.mobile.drawer_flow.p(),
            0.,
            "the close landed: no drawer hitboxes left"
        );
        assert_eq!(w.view, View::Quick(crate::delu_shell::Quick::Pinned));
    });
    assert!(
        cx.debug_bounds("pinned-heading").is_some(),
        "the Pinned page"
    );
    let note_row = cx
        .update(|window, _| window.debug_bounds(&format!("pinned-row-{note}")))
        .expect("the pinned note's row");
    cx.simulate_click(note_row.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    draw(cx, &ws, (390., 844.));
    ws.read_with(cx, |w, _| {
        assert_eq!(w.view, View::Doc);
        assert_eq!(w.current.as_deref(), Some(note.as_str()));
    });
    cx.simulate_keystrokes("cmd-[");
    cx.run_until_parked();
    draw(cx, &ws, (390., 844.));
    ws.read_with(cx, |w, _| {
        assert_eq!(
            w.view,
            View::Quick(crate::delu_shell::Quick::Pinned),
            "Back returns to Pinned"
        )
    });
    crate::design::motion::freeze(None);
}

/// Ux-simplify slice 9 (folder pages unchanged) in the drawer: a folder row's chevron
/// folds it (drawer stays), its name opens the folder page (drawer closes over it).
#[gpui::test]
fn the_phone_drawer_folder_row_folds_and_opens(cx: &mut TestAppContext) {
    let (ws, cx, _dir) = open_in_subfolder(cx);
    draw(cx, &ws, (390., 844.));
    let (note, folder) = ws.read_with(cx, |w, _| {
        let note = w.current.clone().expect("the note is open");
        let folder = w
            .entries
            .iter()
            .find(|e| e.meta.folder.is_some() && e.note.is_none())
            .map(|e| e.id.clone())
            .expect("the folder");
        (note, folder)
    });
    let b = cx
        .debug_bounds("sidebar-toggle")
        .expect("the sidebar control");
    cx.simulate_click(b.center(), gpui::Modifiers::none());
    crate::clock::advance(std::time::Duration::from_millis(400));
    draw(cx, &ws, (390., 844.));
    assert!(ws.read_with(cx, |w, _| w.mobile.drawer));
    let was_open = ws.read_with(cx, |w, _| w.expanded.contains(&w.store.key(&folder)));
    let fold = cx.debug_bounds("folder-fold").expect("the folder chevron");
    cx.simulate_click(fold.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    draw(cx, &ws, (390., 844.));
    ws.read_with(cx, |w, _| {
        assert!(w.mobile.drawer, "folding keeps the drawer open");
        assert_eq!(w.view, View::Doc, "folding stays on the note");
        assert_eq!(w.current.as_deref(), Some(note.as_str()));
        assert_eq!(w.expanded.contains(&w.store.key(&folder)), !was_open);
    });
    let row = cx
        .update(|window, _| window.debug_bounds(&format!("tr-doc-{folder}")))
        .expect("the folder row");
    cx.simulate_click(row.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    draw(cx, &ws, (390., 844.));
    ws.read_with(cx, |w, _| {
        assert!(!w.mobile.drawer, "the drawer closed over the page");
        assert_eq!(w.view, View::Folder);
        assert_eq!(w.folder_current.as_deref(), Some(folder.as_str()));
    });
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
    // a fresh note has nothing behind it: no Back chevron yet (owner, 12 Dec 2026)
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
    ws.update_in(cx, |w, window, cx| w.toggle_drawer(window, cx));
    draw(cx, &ws, (390., 844.));
    assert!(open(cx));
    cx.simulate_click(point(px(380.), px(400.)), Modifiers::none());
    draw(cx, &ws, (390., 844.));
    assert!(!open(cx));
    assert_eq!(ws.read_with(cx, |w, _| (w.view, w.current.clone())), here);

    // the control toggles
    ws.update_in(cx, |w, window, cx| w.toggle_drawer(window, cx));
    assert!(open(cx));
    ws.update_in(cx, |w, window, cx| w.toggle_drawer(window, cx));
    assert!(!open(cx));

    // picking another note opens it and shuts the drawer
    ws.update_in(cx, |w, window, cx| w.toggle_drawer(window, cx));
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
    crate::clock::advance(std::time::Duration::from_millis(500));
    draw(cx, &ws, (390., 844.));
    let at = center(cx, name);
    cx.simulate_click(at, Modifiers::none());
    cx.run_until_parked();
    draw(cx, &ws, (390., 844.));
    assert!(!open(cx));
    assert_eq!(ws.read_with(cx, |w, _| w.current.clone()), Some(other));
}

/// The phone note chrome is one set however the note was opened: the drawer button,
/// title, Links and more in the top bar, search, the notes pill and Check me in the
/// dock, and the drawer button opens the library over the note (owner change, 5 Dec
/// 2026). Graph zoom landing opens
/// the note through the same page, so its landing test reruns these assertions
/// through the Graph path.
#[gpui::test]
fn the_phone_note_chrome_leads_back_to_the_library(cx: &mut TestAppContext) {
    let files: Vec<_> = [
        ("A", "# A\n\nA note about A.\n"),
        ("B", "# B\n\nSee [[A]].\n"),
    ]
    .iter()
    .map(|(n, text)| ((*n).to_owned(), (*text).to_owned()))
    .collect();
    let (ws, cx) = open_files(cx, &files);
    ws.update(cx, |w, cx| {
        w.gx_open(Mode::Graph, cx);
    });
    draw_graph_until_ready(cx, &ws, (390., 844.));
    ws.update(cx, |w, cx| w.show_view(View::Doc, cx));
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    for name in [
        "sidebar-toggle",
        "phone-conn",
        "doc-more",
        "bb-search",
        "bb-notes",
        "bb-check",
    ] {
        assert!(
            cx.debug_bounds(name).is_some(),
            "{name} drawn on a phone note"
        );
    }
    let here = ws.read_with(cx, |w, _| (w.view, w.current.clone()));
    assert!(
        !ws.read_with(cx, |w, _| w.mobile.drawer),
        "the drawer starts shut"
    );
    let toggle = cx
        .debug_bounds("sidebar-toggle")
        .expect("the sidebar toggle");
    let at = point(
        toggle.origin.x + toggle.size.width / 2.,
        toggle.origin.y + toggle.size.height / 2.,
    );
    cx.simulate_click(at, gpui::Modifiers::none());
    draw(cx, &ws, (390., 844.));
    assert!(
        ws.read_with(cx, |w, _| w.mobile.drawer),
        "the drawer button opens the library"
    );
    assert_eq!(
        ws.read_with(cx, |w, _| (w.view, w.current.clone())),
        here,
        "the note stays open under the drawer"
    );
}

/// Picking a note in the drawer splits the switch across frames: the closing drawer's
/// first frame draws over the old page alone, and the new editor is created for the next
/// one, so no single frame pays a closing drawer and a first editor layout together
/// (the compound frame behind the note-switch budget misses).
#[gpui::test]
fn picking_a_note_in_the_drawer_opens_it_after_the_closing_frame(cx: &mut TestAppContext) {
    let files: Vec<(String, String)> = (0..3)
        .map(|i| (format!("Note {i}"), format!("# Note {i}\n\nWords {i}.\n")))
        .collect();
    let (ws, cx) = open_files(cx, &files);
    draw(cx, &ws, (390., 844.));
    let here = ws
        .read_with(cx, |w, _| w.current.clone())
        .expect("a note is open");
    let other = ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .find(|e| e.id != here)
            .map(|e| e.id.clone())
            .expect("another note")
    });
    ws.update_in(cx, |w, window, cx| w.toggle_drawer(window, cx));
    crate::clock::advance(std::time::Duration::from_millis(450));
    draw(cx, &ws, (390., 844.));
    assert!(
        ws.read_with(cx, |w, _| w.mobile.drawer),
        "the drawer is open"
    );
    let name: &'static str = Box::leak(format!("tr-doc-{other}").into_boxed_str());
    let at = cx
        .debug_bounds(name)
        .expect("the other row is drawn")
        .center();
    cx.simulate_click(at, gpui::Modifiers::none());
    cx.run_until_parked();
    ws.read_with(cx, |w, _| {
        assert!(!w.mobile.drawer, "the drawer closed on the tap");
        assert_eq!(
            w.current.as_deref(),
            Some(here.as_str()),
            "the new editor is not created in the closing drawer's first frame"
        );
    });
    draw(cx, &ws, (390., 844.));
    assert_eq!(
        ws.read_with(cx, |w, _| w.current.clone()),
        Some(other),
        "the picked note opens on the next frame"
    );
}

/// Opening the phone drawer and closing it again keeps the caret where it was, on every way of
/// closing it (QA 35: the caret jumped to the end of the note), and gives the keys back to the
/// note (beta 3, QA r7-76/r7-82/r7-83: they went nowhere). The keyboard stays down until a tap
/// in the text.
#[gpui::test]
fn the_drawer_keeps_the_caret_and_gives_the_keys_back_on_every_close(cx: &mut TestAppContext) {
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
            ws.update_in(cx, |w, window, cx| w.toggle_drawer(window, cx));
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
        ws.update_in(cx, |w, window, cx| w.toggle_drawer(window, cx));
        draw(cx, &ws, (390., 844.));
        assert!(ws.read_with(cx, |w, _| w.mobile.drawer));
        close(cx, &ws);
        draw(cx, &ws, (390., 844.));
        assert!(!ws.read_with(cx, |w, _| w.mobile.drawer), "{name}: closed");
        let after = state(cx);
        assert_eq!(after.0, before.0, "{name}: the caret comes back exactly");
        assert!(
            after.1,
            "{name}: the keys go back to the note; a tap brings the keyboard"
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
    ws.update_in(cx, |w, window, cx| w.toggle_drawer(window, cx));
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
    ws.update_in(cx, |w, window, cx| w.toggle_drawer(window, cx));
    draw(cx, &ws, (390., 844.));
    assert_eq!(
        zoom(cx),
        before,
        "the drawer shut: same camera, same canvas"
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

/// ⌘\ works the phone drawer, as the top-left control does (S2): it opens over
/// the note, closes on the second press with the caret kept and the keys back
/// in the note, and does nothing on the library screen. A tablet keeps it too.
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
        editor_focused(&ws, cx),
        "the keys go back to the note; a tap in the text brings the keyboard"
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

/// QA 60 F1: the phone's library shows the notes a `Folder/*` line hides, under a "Show n more" row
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
    let (hidden, items, rows, head) = ws.read_with(cx, |w, _| {
        (
            w.sidebar_model.rows.iter().position(|r| r.hidden.is_some()),
            w.mobile.library_list.as_ref().map_or(0, |l| l.item_count()),
            w.sidebar_model.rows.len(),
            // Today, Inbox, Pinned, Graph and the label: fixed rows, never expanding.
            5,
        )
    });
    let at = hidden.expect("the phone's rows carry the reveal row");
    assert_eq!(
        ws.read_with(cx, |w, _| w.sidebar_model.rows[at].hidden),
        Some(2)
    );
    assert_eq!(
        items,
        rows + head,
        "the tree plus the fixed quick rows (Today, Inbox, Pinned, Graph) and the label"
    );
    let name: &'static str = Box::leak(format!("tr-show-more-{essays}").into_boxed_str());
    let row = cx.debug_bounds(name).expect("the Show more row is drawn");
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
    crate::clock::advance(std::time::Duration::from_millis(400));
    draw(cx, &ws, (390., 844.));
    let row = cx.debug_bounds(name).expect("the drawer's Show more row");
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
    crate::clock::advance(std::time::Duration::from_millis(400));
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    // The drawer's list is virtualised: its scroll position is the list state's, read the
    // way a scrollbar reads it (negative y scrolled down, 0 at the top).
    let offset = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| {
        ws.read_with(cx, |w, _| {
            f32::from(
                w.mobile
                    .drawer_list
                    .as_ref()
                    .expect("the drawer list")
                    .scroll_px_offset_for_scrollbar()
                    .y,
            )
        })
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
    let max = ws.read_with(cx, |w, _| {
        f32::from(
            w.mobile
                .drawer_list
                .as_ref()
                .expect("the drawer list")
                .max_offset_for_scrollbar()
                .y,
        )
    });
    assert!(
        end < -100. && (end + max).abs() < 1.,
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

/// The drawer list is virtualised: a frame builds the rows in view (plus overdraw), never
/// the library, so a settle frame or a cold first open does not rebuild and shape every
/// row. An off-screen note has no row until the list reveals it.
#[gpui::test]
fn the_phone_drawer_builds_only_the_rows_in_view(cx: &mut TestAppContext) {
    let files: Vec<(String, String)> = (0..60)
        .map(|i| (format!("Note {i}"), format!("# Note {i}\n\nx\n")))
        .collect();
    let (ws, cx) = open_files(cx, &files);
    draw(cx, &ws, (390., 844.));
    ws.update(cx, |w, cx| {
        w.mobile.drawer = true;
        cx.notify();
    });
    crate::clock::advance(std::time::Duration::from_millis(400));
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    let (far, ix) = ws.read_with(cx, |w, _| {
        let k = w
            .sidebar_model
            .rows
            .iter()
            .rposition(|r| r.hidden.is_none() && !r.folder)
            .expect("a note row is in the model");
        (w.sidebar_model.rows[k].id.clone(), 5 + k)
    });
    let name: &'static str = Box::leak(format!("tr-doc-{far}").into_boxed_str());
    assert!(
        cx.debug_bounds(name).is_none(),
        "an off-screen row is not built in the drawer"
    );
    let built = ws.read_with(cx, |w, _| w.mobile.drawer_built.get());
    assert!(
        built < 30,
        "the drawer frame built {built} rows for a 60-note library, not the library"
    );
    // Scrolling to it builds it where it paints.
    assert!(ix > 5, "the far row is past the first screen: {ix}");
    let mut drawn = false;
    for _ in 0..40 {
        wheel_at(cx, (150., 500.), -3000.);
        draw(cx, &ws, (390., 844.));
        if cx.debug_bounds(name).is_some() {
            drawn = true;
            break;
        }
    }
    assert!(drawn, "the scrolled-to row is drawn");
}

/// Frames-rootcause: the drawer's first build, measurement and shaping happen once at idle
/// after the note settles, off-edge, so the first real open is warm. One-shot, and it never
/// opens the drawer or takes the keyboard.
#[gpui::test]
fn the_phone_drawer_prewarms_once_at_idle(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, "# Parking\n\nCities copy the same parking quota.\n");
    draw(cx, &ws, (390., 844.));
    // the opening fade settles (it runs on the real clock: `motion::since`)
    crate::clock::advance(std::time::Duration::from_millis(400));
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    let (built, open, hides) = ws.read_with(cx, |w, _| {
        (
            w.mobile.drawer_built.get(),
            w.mobile.drawer,
            w.mobile.keyboard_hides,
        )
    });
    assert!(
        built > 0,
        "the drawer built no rows at idle before any open (built {built})"
    );
    assert!(!open, "prewarm opened the drawer");
    assert_eq!(hides, 0, "prewarm took the keyboard");
    // one-shot: a settled window does not build it again
    ws.update(cx, |w, _| w.mobile.drawer_built.set(0));
    draw(cx, &ws, (390., 844.));
    assert_eq!(
        ws.read_with(cx, |w, _| w.mobile.drawer_built.get()),
        0,
        "prewarm ran again after settling"
    );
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
    crate::clock::advance(std::time::Duration::from_millis(400));
    ws.update(cx, |w, cx| {
        w.mobile.drawer = true;
        cx.notify();
    });
    crate::clock::advance(std::time::Duration::from_millis(400));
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
            cx.debug_bounds("lib-foot-name"),
            cx.debug_bounds("lib-foot-count")
                .expect("the footer's count"),
        )
    };
    // The test library's name is a long temp name (~48 chars): whole it fits
    // neither at 390 nor at 560 beside the count and buttons, so (item 4) it
    // is left out at both and the count stands alone, whole. A short real
    // name ("Umbrella Notes") still fits at 390, as the live build shows.
    let (name, count) = widths(cx, (390., 844.));
    let bar = cx.debug_bounds("lib-footer").expect("the footer");
    let folder = cx.debug_bounds("lib-folder").expect("the folder button");
    let new = cx.debug_bounds("lib-new").expect("New note");
    assert!(
        count.right() <= folder.left(),
        "the count ends before the folder button: {count:?} vs {folder:?}"
    );
    assert!(
        name.is_none(),
        "the long temp name does not fit at 390, so it is left out: {name:?}"
    );
    assert!(
        new.right() <= bar.right() && folder.right() <= new.left(),
        "the footer's buttons stay inside it: {bar:?} {folder:?} {new:?}"
    );
    // the count is the same size in a window with room to spare (a phone one class wider): it is
    // never the part cut
    let (wide_name, wide_count) = widths(cx, (560., 844.));
    assert_eq!(
        count.size.width, wide_count.size.width,
        "the count is whole at 390: {count:?} vs {wide_count:?}"
    );
    assert!(
        wide_name.is_none(),
        "the long temp name is left out at 560 too: {wide_name:?}"
    );
}

/// Items 10 and 4: in the drawer (320 px) the long library name fits neither
/// whole nor wrapped: it is left out and the file count stands alone and whole
/// ("408 files"), never the name wrapping mid-word or cut to "Field…".
#[gpui::test]
fn the_drawer_footer_name_stays_on_one_line(cx: &mut TestAppContext) {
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
        w.mobile.drawer = true;
        w.mobile.notify_layer(cx);
        cx.notify();
    });
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    let count = cx.debug_bounds("lib-foot-count").expect("the file count");
    assert!(
        cx.debug_bounds("lib-foot-name").is_none(),
        "the long name does not fit the drawer footer, so it is left out"
    );
    assert!(
        count.size.height <= px(20.),
        "the count is one whole line: {count:?}"
    );
}

/// The pill with no comments opens the one comments sheet (it used to show a
/// toast): every word in the bar opens it, with nothing to show or not.
#[gpui::test]
fn the_notes_pill_opens_the_sheet_when_there_is_nothing(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    // PO follow-up 2: with no AI connected the sheet says the state in plain
    // words, not a bare "nothing here", with the way to connect one.
    ws.update(cx, |w, _| {
        w.reader.held = crate::delu_reader::state::Hold::NoProvider
    });
    let pill = cx.debug_bounds("bb-notes").expect("the notes pill");
    cx.simulate_click(pill.center(), gpui::Modifiers::none());
    for _ in 0..10 {
        cx.run_until_parked();
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(50));
    }
    draw(cx, &ws, (390., 844.));
    assert!(
        cx.debug_bounds("touch-sheet").is_some(),
        "tapping the empty pill opens the sheet"
    );
    assert!(
        cx.debug_bounds("sheet-sentence").is_some(),
        "the sheet carries the plain state line"
    );
    assert_eq!(
        ws.read_with(cx, |w, cx| w.reader.sentence(cx, ws.entity_id())),
        Some((
            "Set up an AI and Delu can read this note.".to_owned(),
            Some(crate::delu_reader::state::SentenceAction::SetUp)
        )),
    );
    assert!(cx.debug_bounds("sheet-sentence-action").is_some(), "Set up");
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// Follow-up L3 (item 33): a phone toast's bottom clears the dock, with the
/// keyboard down and raised, so it never covers Check me, notes or search.
#[gpui::test]
fn a_toast_clears_the_phone_dock(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    crate::delu_mobile::set_keyboard(0.);
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    ws.update(cx, |w, cx| w.show_toast("Saved", cx));
    draw(cx, &ws, (390., 844.));
    let toast = cx.debug_bounds("toaster").expect("the toast is drawn");
    let dock = cx.debug_bounds("bb-notes").expect("the dock is drawn");
    assert!(
        toast.bottom() <= dock.origin.y,
        "keyboard down: the toast clears the dock: {toast:?} vs {dock:?}"
    );
    crate::delu_mobile::set_keyboard(320.);
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    let toast = cx
        .debug_bounds("toaster")
        .expect("the toast is still drawn");
    // With the keyboard up the dock leaves the frame by design (app.rs: out
    // of the frame that follows the keyboard away); the toast clears the
    // keyboard and the 48 px the dock would ride at.
    assert!(
        toast.bottom() <= px(844. - 320. - 48.),
        "keyboard up: the toast clears the keyboard: {toast:?}"
    );
    crate::delu_mobile::set_keyboard(0.);
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// Item 45 (round 3): on a phone the quick pages carry the note dock's search
/// button (bb-search, bottom-left), so Today, Inbox and Pinned are searchable
/// with the sidebar closed.
#[gpui::test]
fn the_phone_quick_pages_carry_the_dock_search(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_note(cx);
    for kind in [
        crate::delu_shell::Quick::Today,
        crate::delu_shell::Quick::Inbox,
        crate::delu_shell::Quick::Pinned,
    ] {
        ws.update(cx, |w, cx| w.show_view(View::Quick(kind), cx));
        draw(cx, &ws, (390., 844.));
        draw(cx, &ws, (390., 844.));
        let search = cx
            .debug_bounds("bb-search")
            .expect("the dock search button on the quick page");
        assert!(
            f32::from(search.size.width) >= 40. && search.bottom() <= px(844.),
            "the search button sits at the bottom on a phone: {search:?}"
        );
        // Item 2 (round 4): the note dock's pen stands beside search, same size.
        let pen = cx
            .debug_bounds("phone-new-note")
            .expect("the dock pen on the quick page");
        assert!(
            (f32::from(pen.size.width) - 48.).abs() <= 1.
                && pen.left() >= search.right()
                && (f32::from(pen.center().y) - f32::from(search.center().y)).abs() <= 1.,
            "the pen sits beside search at dock size: pen {pen:?} search {search:?}"
        );
    }
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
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
    crate::clock::advance(std::time::Duration::from_millis(400));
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
    let pencil = cx.debug_bounds("lib-new").expect("the drawer's New note");
    phone_touch(cx, 91, gpui::TouchPhase::Started, pencil.center());
    phone_touch(cx, 91, gpui::TouchPhase::Ended, pencil.center());
    crate::clock::advance(std::time::Duration::from_millis(300));
    draw(cx, &ws, (390., 844.));
    cx.simulate_input("a");
    cx.run_until_parked();
    let (after, opened, drawer) = ws.update(cx, |w, _| {
        (w.store.list().len(), w.current.clone(), w.mobile.drawer)
    });
    assert!(!drawer, "the pencil's touch closes the drawer");
    assert_ne!(opened, old, "the pencil's touch opens the new note");
    assert_eq!(after, before + 1, "exactly one note was added");
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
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

/// A Check me that lands nothing leaves the phone chip the face alone: at zero there is no
/// count to show. The old notice phrase was squeezed to one character in a 36 px pill; a count
/// never is.
#[gpui::test]
fn the_phone_count_chip_never_shows_a_word(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    // the top bar has the chip while the keyboard is up
    crate::delu_mobile::set_keyboard(320.);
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
    assert!(
        cx.debug_bounds("phone-count-label").is_none(),
        "at zero the chip is the face alone, no number (follow-up B1)"
    );
    assert!(
        cx.debug_bounds("phone-count-notice").is_none(),
        "no word takes the count's place"
    );
    let b = cx
        .debug_bounds("phone-count")
        .expect("the count chip is drawn");
    assert!(b.right() <= px(390.), "the chip stays in the bar: {b:?}");
    crate::delu_mobile::set_keyboard(0.);
}

/// The phone drawer is the phone library: the same footer as the home screen, with Settings in
/// the header instead of the footer.
#[gpui::test]
fn the_phone_drawer_has_the_librarys_footer(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (390., 844.));
    ws.update(cx, |w, cx| {
        w.mobile.drawer = true;
        w.mobile.notify_layer(cx);
        cx.notify();
    });
    draw(cx, &ws, (390., 844.));
    for selector in ["lib-footer", "lib-folder", "lib-new", "sb-settings"] {
        assert!(
            cx.debug_bounds(selector).is_some(),
            "{selector} belongs to the phone drawer"
        );
    }
    let settings = cx
        .debug_bounds("sb-settings")
        .expect("the drawer's Settings is drawn");
    let search = cx.debug_bounds("sb-search").expect("the drawer's search");
    assert!(
        settings.origin.y < search.origin.y,
        "Settings is in the header: {settings:?} above {search:?}"
    );
}

/// Phone drawer rows show the library's edited-time meta and are 60 px tall; the tablet drawer
/// keeps its one-line 44 px rows.
#[gpui::test]
fn the_phone_drawer_rows_show_their_meta(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_two_notes(cx);
    draw(cx, &ws, (390., 844.));
    ws.update(cx, |w, cx| {
        w.mobile.drawer = true;
        w.mobile.notify_layer(cx);
        cx.notify();
    });
    draw(cx, &ws, (390., 844.));
    let row = cx
        .debug_bounds("active-touch-row")
        .expect("the active drawer row is drawn");
    assert!(
        f32::from(row.size.height) >= 60.,
        "a row with meta is at least 60 high: {row:?}"
    );
    assert!(
        cx.debug_bounds("touch-sub").is_some(),
        "the drawer draws the row's edited meta"
    );
}

/// The tablet drawer keeps its own footer (sliders; the labelled New note stands
/// by its search field, §11.3) and one-line rows.
#[gpui::test]
fn the_tablet_drawer_keeps_its_own_footer_and_rows(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, true));
    draw(cx, &ws, (820., 1100.));
    ws.update(cx, |w, cx| {
        w.mobile.drawer = true;
        w.mobile.notify_layer(cx);
        cx.notify();
    });
    draw(cx, &ws, (820., 1100.));
    for selector in ["sb-footer", "tr-new-note-new-note", "sb-settings"] {
        assert!(
            cx.debug_bounds(selector).is_some(),
            "{selector} stays in the tablet drawer"
        );
    }
    for selector in ["lib-footer", "lib-folder", "lib-new"] {
        assert!(
            cx.debug_bounds(selector).is_none(),
            "{selector} is the phone library's, not the tablet drawer's"
        );
    }
}

/// The phone's Tensions card uses the whole window width and keeps its actions inside it.
#[gpui::test]
fn the_phone_tensions_card_fits_the_window(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_a_tension(cx);
    draw(cx, &ws, (390., 844.));
    ws.update(cx, |w, cx| w.gx_open(Mode::Tensions, cx));
    for _ in 0..4 {
        draw(cx, &ws, (390., 844.));
    }
    let card = cx
        .debug_bounds("gx-tension-card-0")
        .expect("a tension card is drawn");
    assert!(
        card.origin.x >= px(20.) - px(0.5)
            && card.right() <= px(370.) + px(0.5)
            && card.size.width >= px(300.),
        "the card fills the phone page with its margins: {card:?}"
    );
    let line = cx
        .debug_bounds("tn-line-0")
        .expect("the card's line, which opens its menu");
    assert!(
        line.right() <= px(382.) + px(0.5) && f32::from(line.size.height) >= 48.,
        "the line stays inside and is a touch target: {line:?}"
    );
}

#[gpui::test]
fn the_phone_tensions_view_row_is_in_the_filter_sheet(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_a_tension(cx);
    draw(cx, &ws, (390., 844.));
    ws.update(cx, |w, cx| w.gx_open(Mode::Tensions, cx));
    draw_graph_until_ready(cx, &ws, (390., 844.));
    assert!(
        cx.debug_bounds("vr-All notes").is_none(),
        "the phone has no Show/Sorted strip above the cards"
    );
    let _filters = cx
        .debug_bounds("gx-filters")
        .expect("the phone's filter button");
    let for_sheet = ws.clone();
    let (_, probe) = cx.add_window_view(move |_, _| TensionFilterProbe(for_sheet));
    probe.simulate_resize(size(px(390.), px(844.)));
    probe.run_until_parked();
    let sheet = probe
        .debug_bounds("gx-tensions-view-row")
        .expect("Show/Sorted is in the filter sheet");
    assert!(
        probe.debug_bounds("vr-All notes").is_some(),
        "the sheet carries the Show control"
    );
    assert!(
        sheet.right() <= px(382.) + px(0.5),
        "the sheet row fits: {sheet:?}"
    );
}

/// The notes pill is one 48 px row in every reader state: idle, held, reading and after consent.
/// Its mark and label never leave the pill's box (a plain pill: mark + count, no kind tiles).
#[gpui::test]
fn the_phone_notes_pill_stays_one_row_in_every_state(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_a_tension(cx);
    draw(cx, &ws, (390., 844.));
    let fits = |cx: &mut VisualTestContext, state: &str| {
        let pill = cx
            .debug_bounds("bb-notes")
            .unwrap_or_else(|| panic!("{state}: the notes pill is drawn"));
        assert!(
            (f32::from(pill.size.height) - 48.).abs() <= 0.5,
            "{state}: the pill is one row: {pill:?}"
        );
        for child in ["bb-notes-mark", "bb-notes-label"] {
            let b = cx
                .debug_bounds(child)
                .unwrap_or_else(|| panic!("{state}: {child} is drawn"));
            assert!(
                b.origin.x >= pill.origin.x - px(0.5)
                    && b.right() <= pill.right() + px(0.5)
                    && b.origin.y >= pill.origin.y - px(0.5)
                    && b.bottom() <= pill.bottom() + px(0.5),
                "{state}: {child} leaves the pill: {b:?} in {pill:?}"
            );
        }
    };

    ws.update(cx, |w, cx| {
        w.reader.consent_held = false;
        cx.notify();
    });
    draw(cx, &ws, (390., 844.));
    fits(cx, "idle");

    ws.update(cx, |w, cx| {
        w.reader.consent_held = true;
        cx.notify();
    });
    draw(cx, &ws, (390., 844.));
    fits(cx, "permission");

    ws.update(cx, |w, cx| {
        w.reader.consent_held = false;
        w.reader_check_me(cx);
    });
    draw(cx, &ws, (390., 844.));
    fits(cx, "reading");

    for _ in 0..6 {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(400));
        cx.run_until_parked();
    }
    draw(cx, &ws, (390., 844.));
    fits(cx, "after consent");
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// UX slice 2 (phone dock): the pill is plain — Delu mark + count text ("5 notes", pinned by
/// the `pill_text` unit test), no kind tiles — and the mic rides the `voice` feature:
/// present only in a voice build, absent in the default graph.
#[gpui::test]
fn the_phone_dock_pill_is_plain_and_the_mic_is_dev_only(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let files: Vec<(String, String)> = (1..=5)
        .map(|i| (format!("Note {i}"), format!("# Note {i}\n\nWords.\n")))
        .collect();
    let (ws, cx) = open_files(cx, &files);
    draw(cx, &ws, (390., 844.));
    let label = cx
        .debug_bounds("bb-notes-label")
        .expect("the pill's label: \"5 notes\"");
    assert!(
        label.size.width > px(20.),
        "the count label is drawn whole: {label:?}"
    );
    assert!(
        cx.debug_bounds("bb-notes-tiles").is_none(),
        "no kind tiles in the plain pill"
    );
    #[cfg(feature = "voice")]
    let _ = cx.debug_bounds("bb-speak").expect("the voice dock mic");
    #[cfg(not(feature = "voice"))]
    assert!(
        cx.debug_bounds("bb-speak").is_none(),
        "no dock mic without the voice feature"
    );
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// Item 4: the phone library footer shows the library name only when it fits
/// whole beside the count; the test library's long temp name does not fit the
/// drawer footer, so the count stands alone and whole (the name is at the top).
#[gpui::test]
fn the_phone_library_footer_keeps_the_name_and_count(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (390., 844.));
    ws.update(cx, |w, cx| {
        w.mobile.drawer = true;
        w.mobile.notify_layer(cx);
        cx.notify();
    });
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    assert!(
        cx.debug_bounds("lib-foot-name").is_none(),
        "the long temp name is left out of the drawer footer"
    );
    let count = cx
        .debug_bounds("lib-foot-count")
        .expect("the file count is drawn");
    assert!(
        f32::from(count.size.width) >= 30.,
        "the file count stays whole: {count:?}"
    );
}

/// UI audit F01/F02 probe, updated for the quick pages: at phone width, a tap on each
/// drawn row centre must do that row's job — in the full-screen library, the Today row
/// opens the Today page and a page note opens the note; on the Settings list
/// across repeated visits, the General row opens General every time (the audit saw the
/// hit area drift down one row per visit). Back from the note lands on the library and
/// never traps.
#[gpui::test]
fn phone_list_row_centres_open_their_screens(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (390., 844.));
    let first_today = ws.read_with(cx, |w, _| {
        w.sidebar_model.quick[0]
            .first()
            .and_then(|ix| w.entries.get(*ix))
            .map(|e| e.id.clone())
            .expect("a Today note")
    });
    // Full-screen phone library: the Today row opens the Today page.
    ws.update(cx, |w, cx| w.show_view(View::Default, cx));
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    let today = cx
        .debug_bounds("tr-quick-Today")
        .expect("Today in the library");
    cx.simulate_click(today.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    draw(cx, &ws, (390., 844.));
    ws.read_with(cx, |w, _| {
        assert_eq!(
            w.view,
            View::Quick(crate::delu_shell::Quick::Today),
            "the Today row opens its page"
        );
    });
    assert!(cx.debug_bounds("today-heading").is_some(), "the Today page");
    // A page note's centre opens the note.
    let row = cx
        .update(|window, _| window.debug_bounds(&format!("today-row-{first_today}")))
        .expect("a Today page row");
    cx.simulate_click(row.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    draw(cx, &ws, (390., 844.));
    ws.read_with(cx, |w, _| {
        assert_eq!(w.view, View::Doc, "note row centre opens the note");
        assert_eq!(w.current.as_deref(), Some(first_today.as_str()));
    });
    // Back from the note lands on the Today page; Back again lands on the library
    // (never a trap).
    cx.simulate_keystrokes("cmd-[");
    cx.run_until_parked();
    draw(cx, &ws, (390., 844.));
    ws.read_with(cx, |w, _| {
        assert_eq!(
            w.view,
            View::Quick(crate::delu_shell::Quick::Today),
            "Back returns to the Today page"
        );
    });
    ws.update_in(cx, |w, window, cx| w.android_back(window, cx));
    cx.run_until_parked();
    draw(cx, &ws, (390., 844.));
    ws.read_with(cx, |w, _| {
        assert_eq!(w.view, View::Default, "Back lands on the library")
    });
    // Settings list across repeated visits: the General row centre opens General every time.
    for visit in 0..4 {
        ws.update(cx, |w, cx| w.show_view(View::Settings, cx));
        ws.update(cx, |_, cx| crate::delu_settings::set_phone_list(true, cx));
        draw(cx, &ws, (390., 844.));
        draw(cx, &ws, (390., 844.));
        let general = cx
            .debug_bounds("settings-list-row-General")
            .expect("the General row");
        cx.simulate_click(general.center(), gpui::Modifiers::none());
        cx.run_until_parked();
        draw(cx, &ws, (390., 844.));
        ws.read_with(cx, |w, _| {
            assert_eq!(
                w.settings_page,
                Page::General,
                "visit {visit}: General row centre opens General"
            );
        });
        assert!(
            !cx.update(|_, cx| crate::delu_settings::phone_list_open(cx)),
            "visit {visit}: the list gave way to the page"
        );
        // Back to the list for the next visit.
        ws.update_in(cx, |w, window, cx| w.android_back(window, cx));
        cx.run_until_parked();
        draw(cx, &ws, (390., 844.));
    }
}

/// UI audit F03: selection → Note opens a sheet with a real editor (autofocused field),
/// Done saves the words, reopening edits them, Delete removes the note. The × closes the
/// sheet (discarding a fresh empty note, the highlight stays per design-notes §11.7).
#[gpui::test]
fn phone_own_note_editor_saves_edits_and_deletes(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_text(cx, "# N\n\none two three four five six\n");
    draw(cx, &ws, (390., 844.));
    let (block, _) = text_block(&ws, cx);
    select_text(&ws, cx, block, 4, 7);
    ws.update_in(cx, |w, window, cx| w.reader_margin_note(window, cx));
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    assert!(
        cx.debug_bounds("own-note-field").is_some(),
        "the own-note sheet has an editor"
    );
    assert!(
        cx.debug_bounds("own-done").is_some(),
        "the editor offers Done"
    );
    let field = ws.read_with(cx, |w, _| w.reader.note_field.clone());
    field.update(cx, |f, cx| f.set_text("my margin words", cx));
    ws.update(cx, |w, cx| w.reader_note_submit(cx));
    draw(cx, &ws, (390., 844.));
    let own = ws.read_with(cx, |w, _| {
        w.reader
            .cards
            .iter()
            .find(|c| c.is_own() && c.body == "my margin words")
            .map(|c| c.id.clone())
            .expect("Done saved the own note")
    });
    // reopen, edit, save
    ws.update_in(cx, |w, window, cx| w.reader_edit_note(&own, window, cx));
    draw(cx, &ws, (390., 844.));
    field.update(cx, |f, cx| f.set_text("changed my mind", cx));
    ws.update(cx, |w, cx| w.reader_note_submit(cx));
    draw(cx, &ws, (390., 844.));
    ws.read_with(cx, |w, _| {
        assert!(
            w.reader
                .cards
                .iter()
                .any(|c| c.id == own && c.body == "changed my mind"),
            "the edit saved"
        );
    });
    // delete it
    ws.update(cx, |w, cx| w.reader_delete(&own, cx));
    draw(cx, &ws, (390., 844.));
    ws.read_with(cx, |w, _| {
        assert!(
            !w.reader.comments().any(|c| c.id == own),
            "Delete removed the own note"
        );
    });
    // × closes a fresh own-note sheet
    select_text(&ws, cx, block, 8, 13);
    ws.update_in(cx, |w, window, cx| w.reader_margin_note(window, cx));
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    // the full-height sheet rises on arrival: let it land (suite load makes this slower)
    crate::clock::advance(std::time::Duration::from_millis(400));
    draw(cx, &ws, (390., 844.));
    let close = cx.debug_bounds("sheet-close").expect("the sheet's ×");
    cx.simulate_click(close.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    draw(cx, &ws, (390., 844.));
    ws.read_with(cx, |w, _| {
        assert!(w.reader.selected.is_none(), "× closes the own-note sheet");
    });
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// The phone's sheet: a new comment typed and closed with the × without Done makes no comment
/// (no count, no Edit or Delete), and the draft comes back when its words are pressed.
#[gpui::test]
fn phone_new_comment_stays_a_draft_until_done(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_text(cx, "# N\n\none two three four five six\n");
    draw(cx, &ws, (390., 844.));
    let (block, _) = text_block(&ws, cx);
    let in_store = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| {
        ws.read_with(cx, |w, _| {
            let (Some(path), Some(b)) = (w.reader.path.as_deref(), w.reader.bridge.as_ref()) else {
                return 0;
            };
            b.annotations(path)
                .iter()
                .filter(|a| a.kind == delu_annot::Kind::Comment)
                .count()
        })
    };
    let (stored, counted) = (
        in_store(&ws, cx),
        ws.read_with(cx, |w, _| w.reader.comment_count()),
    );
    select_text(&ws, cx, block, 4, 7);
    ws.update_in(cx, |w, window, cx| w.reader_margin_note(window, cx));
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    assert!(
        cx.debug_bounds("own-note-field").is_some(),
        "the sheet has its editor"
    );
    let field = ws.read_with(cx, |w, _| w.reader.note_field.clone());
    field.update(cx, |f, cx| f.set_text("typed on the phone", cx));
    cx.run_until_parked();
    draw(cx, &ws, (390., 844.));
    assert_eq!(in_store(&ws, cx), stored, "typing stores no comment");
    assert_eq!(
        ws.read_with(cx, |w, _| w.reader.comment_count()),
        counted,
        "and counts none"
    );
    // the sheet's × closes it without Done
    crate::clock::advance(std::time::Duration::from_millis(400));
    draw(cx, &ws, (390., 844.));
    let close = cx.debug_bounds("sheet-close").expect("the sheet's ×");
    cx.simulate_click(close.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    assert_eq!(in_store(&ws, cx), stored, "closing makes no comment");
    assert_eq!(ws.read_with(cx, |w, _| w.reader.comment_count()), counted);
    // the sheet's exit has run its course
    crate::clock::advance(std::time::Duration::from_millis(400));
    draw(cx, &ws, (390., 844.));
    assert!(cx.debug_bounds("own-edit").is_none(), "a draft has no Edit");
    assert!(cx.debug_bounds("own-delete").is_none(), "and no Delete");
    let draft = ws.read_with(cx, |w, _| {
        w.reader
            .cards
            .iter()
            .find(|c| c.is_draft())
            .map(|c| c.id.clone())
    });
    let draft = draft.expect("the draft stays");
    assert_eq!(
        ws.read_with(cx, |w, _| w.reader.drafts.get(&draft).cloned())
            .as_deref(),
        Some("typed on the phone")
    );
    // a press on its words brings it back, field and words
    ws.update_in(cx, |w, window, cx| w.reader_show(draft.clone(), window, cx));
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    assert!(
        cx.debug_bounds("own-note-field").is_some(),
        "the editor is back"
    );
    assert_eq!(
        ws.read_with(cx, |w, cx| w.reader.note_field.read(cx).text.to_string()),
        "typed on the phone"
    );
    // Done makes the comment
    ws.update(cx, |w, cx| w.reader_note_submit(cx));
    draw(cx, &ws, (390., 844.));
    assert_eq!(in_store(&ws, cx), stored + 1, "Done makes one comment");
    assert_eq!(
        ws.read_with(cx, |w, _| w.reader.comment_count()),
        counted + 1
    );
    ws.read_with(cx, |w, _| {
        assert!(w.reader.drafts.is_empty());
        assert!(w.reader.cards.iter().all(|c| !c.is_draft()));
    });
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// A phone own-note save that cannot land: the sheet's line says to tap
/// Done (no keyboard in hand), and the bar keeps its calm face.
#[gpui::test]
fn a_failed_own_note_save_on_a_phone_says_tap_done(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_text(cx, "# N\n\none two three four five six\n");
    draw(cx, &ws, (390., 844.));
    let (block, _) = text_block(&ws, cx);
    select_text(&ws, cx, block, 4, 7);
    ws.update_in(cx, |w, window, cx| w.reader_margin_note(window, cx));
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    assert!(
        cx.debug_bounds("own-note-field").is_some(),
        "setup: the sheet editor is open"
    );
    let field = ws.read_with(cx, |w, _| w.reader.note_field.clone());
    field.update(cx, |f, cx| f.set_text("words that will not save", cx));
    // No bridge: the save cannot land (the frozen sidecar's twin).
    ws.update(cx, |w, _| w.reader.bridge = None);
    ws.update(cx, |w, cx| w.reader_note_submit(cx));
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    assert!(
        cx.debug_bounds("note-save-failed").is_some(),
        "the sheet's failed line is drawn (Tap Done wording)"
    );
    ws.read_with(cx, |w, _| {
        assert!(w.reader.comment_failed.is_some(), "the failure is recorded");
        assert!(
            !w.reader.troubled(),
            "no failed word for a local keeping failure"
        );
    });
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// QA3/F03 follow-up: with Gboard up, the peek sheet's Delete sat at the window's bottom
/// edge behind the keyboard, so three taps landed in the text. The peek sheet now ends
/// above the keyboard, and a tap at Delete's drawn centre deletes the note.
#[gpui::test]
fn phone_own_note_delete_tap_works_with_the_keyboard_up(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    crate::delu_mobile::set_keyboard(320.);
    let (ws, cx) = open_with_text(cx, "# N\n\none two three four five six\n");
    draw(cx, &ws, (390., 844.));
    let (block, _) = text_block(&ws, cx);
    select_text(&ws, cx, block, 4, 7);
    // The sheet rises on the real clock over its SHEET span: pin its age past that span so it
    // is at rest when Delete is measured and tapped. Two draws on a fast machine otherwise
    // leave it mid-rise, Delete still travelling below the keyboard line (the flake).
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(500)));
    ws.update_in(cx, |w, window, cx| w.reader_margin_note(window, cx));
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    let field = ws.read_with(cx, |w, _| w.reader.note_field.clone());
    field.update(cx, |f, cx| f.set_text("my margin words", cx));
    ws.update(cx, |w, cx| w.reader_note_submit(cx));
    draw(cx, &ws, (390., 844.));
    let own = ws.read_with(cx, |w, _| {
        w.reader
            .cards
            .iter()
            .find(|c| c.is_own() && c.body == "my margin words")
            .map(|c| c.id.clone())
            .expect("Done saved the own note")
    });
    // reopen the saved note without editing: the peek sheet, keyboard still up
    ws.update_in(cx, |w, window, cx| {
        w.reader_select(Some(own.clone()), window, cx)
    });
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    let delete = cx
        .debug_bounds("own-delete")
        .expect("the peek sheet's Delete");
    assert!(
        delete.bottom() <= px(844. - 320. + 1.),
        "Delete ends above the keyboard: {delete:?}"
    );
    cx.simulate_click(delete.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    crate::design::motion::freeze(None);
    draw(cx, &ws, (390., 844.));
    ws.read_with(cx, |w, _| {
        assert!(
            !w.reader.comments().any(|c| c.id == own),
            "the tap on Delete removed the own note"
        );
    });
    crate::delu_mobile::set_keyboard(0.);
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// UI audit F08: the margin sheet's glyph tabs are 48 px hit targets and tapping one
/// moves to that note, even with several notes on the page.
#[gpui::test]
fn phone_sheet_glyph_tabs_move_between_notes(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    // two reader notes on one paragraph, seeded like `open_with_a_tension`
    let ann1 = r#"{"type":"created","event_id":"ev1","at":1,"annotation":{"id":"01QA48CARD00000000000000001","note_id":"01QA48SELF","kind":"contradiction","by":"ai","anchor":{"exact":"Pick the dull tool and keep it for ten years.","prefix":"","suffix":"","start":36,"end":85},"title":"Contradicts an earlier note","body":"Both can be true.","severity":"medium","state":"open","at":1,"updated_at":1,"model":"mock","sources":[{"note_id":"01QA48SRC","block_id":"b1","quote":"I kept the tool for six weeks."}]}}"#;
    let ann2 = r#"{"type":"created","event_id":"ev2","at":2,"annotation":{"id":"01QA48CARD00000000000000002","note_id":"01QA48SELF","kind":"counterpoint","by":"ai","anchor":{"exact":"keep it for ten years","prefix":"Pick the dull tool and ","suffix":". See","start":41,"end":63},"title":"Counterpoint","body":"Cheap tools replaced yearly can cost less.","severity":"medium","state":"open","at":2,"updated_at":2,"model":"mock","sources":[]}}"#;
    let files = [
        (
            "Essays/In defence of boring software".to_owned(),
            "---\ndelu-id: 01QA48SELF\n---\n# In defence of boring software\n\nPick the dull tool and keep it for ten years. See [[Why I quit tracking habits]].\n".to_owned(),
        ),
        (
            "Essays/Why I quit tracking habits".to_owned(),
            "---\ndelu-id: 01QA48SRC\ncreated: 2026-09-19\n---\n# Why I quit tracking habits\n\nI kept the tool for six weeks.\n".to_owned(),
        ),
        (
            ".delu/annotations/01QA48SELF.jsonl".to_owned(),
            format!("{ann1}\n{ann2}\n"),
        ),
    ];
    let (ws, cx) = open_files(cx, &files);
    let note = ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .find(|e| e.title == "In defence of boring software")
            .map(|e| e.id.clone())
            .expect("the note")
    });
    ws.update_in(cx, |w, window, cx| w.open(&note, window, cx));
    draw(cx, &ws, (390., 844.));
    let (first, second) = ws.read_with(cx, |w, _| {
        let cards: Vec<String> = w
            .reader
            .cards
            .iter()
            .filter(|c| !c.is_own())
            .map(|c| c.id.clone())
            .collect();
        assert_eq!(cards.len(), 2, "two reader notes: {:?}", cards);
        (cards[0].clone(), cards[1].clone())
    });
    // The sheet rises on the real clock over its SHEET span (360 ms): pin its age past
    // that span so it is at rest when the tab is measured and tapped. Mid-rise the tab
    // sits at the window's bottom edge, and whether its centre is inside the window
    // (tappable) or below it (dropped) is decided by how fast the machine drew the
    // frames — the flake this guards (cf. `phone_own_note_delete_tap_works_with_the_keyboard_up`).
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(500)));
    ws.update_in(cx, |w, window, cx| {
        w.reader_select(Some(first.clone()), window, cx)
    });
    draw(cx, &ws, (390., 844.));
    cx.run_until_parked();
    draw(cx, &ws, (390., 844.));
    let sel = format!("tab-{second}");
    let tab = cx
        .update(|window, _| window.debug_bounds(&sel))
        .expect("the second note's glyph tab");
    assert!(
        f32::from(tab.size.height) >= 48.,
        "the tab meets the 48 px touch minimum: {tab:?}"
    );
    cx.simulate_click(tab.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    crate::design::motion::freeze(None);
    draw(cx, &ws, (390., 844.));
    ws.read_with(cx, |w, _| {
        assert_eq!(
            w.reader.selected.as_deref(),
            Some(second.as_str()),
            "the tab moved to the second note"
        );
    });
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// UI audit F14: opening the drawer closes the margin sheet — one transient layer at a
/// time, so closing the drawer never returns to a stale sheet.
#[gpui::test]
fn phone_opening_the_drawer_closes_the_margin_sheet(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_a_tension(cx);
    draw(cx, &ws, (390., 844.));
    let card = ws.read_with(cx, |w, _| {
        w.reader
            .cards
            .first()
            .map(|c| c.id.clone())
            .expect("a margin note")
    });
    ws.update_in(cx, |w, window, cx| w.reader_select(Some(card), window, cx));
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    assert!(cx.debug_bounds("touch-sheet").is_some(), "the sheet is up");
    ws.update_in(cx, |w, window, cx| w.toggle_drawer(window, cx));
    draw(cx, &ws, (390., 844.));
    assert!(
        cx.debug_bounds("touch-sheet").is_none(),
        "no sheet, not even its exit ghost, under the opening drawer (QA3/F14)"
    );
    ws.read_with(cx, |w, _| {
        assert!(w.mobile.drawer, "the drawer opened");
        assert!(w.reader.selected.is_none(), "the sheet closed under it");
    });
    ws.update_in(cx, |w, window, cx| w.toggle_drawer(window, cx));
    draw(cx, &ws, (390., 844.));
    ws.read_with(cx, |w, _| {
        assert!(!w.mobile.drawer, "the drawer shut");
        assert!(w.reader.selected.is_none(), "no stale sheet underneath");
    });
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// QA3: Settings opened over a still-open drawer hid behind it (the drawer must be closed
/// with its toggle first). Opening Settings closes the drawer: one transient layer.
#[gpui::test]
fn phone_opening_settings_closes_the_drawer(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (390., 844.));
    ws.update(cx, |w, _| w.mobile.drawer = true);
    ws.update(cx, |w, cx| w.show_view(crate::app::View::Settings, cx));
    draw(cx, &ws, (390., 844.));
    ws.read_with(cx, |w, _| {
        assert_eq!(w.view, crate::app::View::Settings, "Settings is up");
        assert!(!w.mobile.drawer, "the drawer closed under Settings");
    });
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// UI audit F15: the Focus chip exits focus mode from a tap at its drawn centre.
#[gpui::test]
fn phone_focus_chip_exits_focus_mode(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (390., 844.));
    ws.update(cx, |w, cx| w.enter_focus(cx));
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    let chip = cx.debug_bounds("focus-exit").expect("the Focus chip");
    assert!(
        f32::from(chip.size.height) >= 48.,
        "the chip meets the 48 px touch minimum: {chip:?}"
    );
    cx.simulate_click(chip.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    draw(cx, &ws, (390., 844.));
    ws.read_with(cx, |w, _| {
        assert!(!w.focus_mode.on(), "the chip left focus mode")
    });
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// QA3: a late tap at the Moved toast went through it and hit Check me behind it. The
/// toast's whole bounds take the tap while it is visible: a tap on the card (away from
/// its Undo button) reaches nothing beneath.
#[gpui::test]
fn phone_tap_on_the_toast_does_not_reach_beneath_it(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (390., 844.));
    ws.update_in(cx, |w, window, cx| {
        w.show_toast_with(
            crate::design::Toast::new(crate::ui::ToastKind::Success, "Moved")
                .action(crate::settings::tr("撤销", "Undo"), |_, _| {}),
            cx,
        );
        let _ = window;
    });
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    let toast = cx.debug_bounds("toaster").expect("the toast stack");
    let search = cx
        .debug_bounds("bb-search")
        .expect("the dock search button");
    // On a phone the toast sits above the dock now, never over its buttons
    // (the dock's search top is below the toast's bottom).
    assert!(
        toast.bottom() <= search.top(),
        "the toast clears the dock: toast {toast:?}, search {search:?}"
    );
    // a point on the toast card, away from its Undo button
    let point = gpui::point(toast.right() - px(10.), toast.center().y);
    cx.simulate_click(point, gpui::Modifiers::none());
    cx.run_until_parked();
    draw(cx, &ws, (390., 844.));
    ws.read_with(cx, |w, _| {
        assert!(
            !w.search_open,
            "the tap stayed on the toast: the dock search beneath did not open"
        );
    });
    let titles = cx.update(|_, cx| crate::design::toast::titles(cx));
    assert!(
        titles.iter().any(|t| t == "Moved"),
        "the toast is still up: {titles:?}"
    );
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// UI audit F09: a long press on a URL selects the word and never opens the browser;
/// the release after it keeps the selection and stays in the note.
#[gpui::test]
fn phone_long_press_on_a_url_selects_instead_of_opening(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_text(cx, "# N\n\nsee https://example.com/page now\n");
    draw(cx, &ws, (390., 844.));
    let (block, _) = text_block(&ws, cx);
    let press = caret_point(&ws, cx, block, 12) + point(px(2.), px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_event(gpui::LongPressEvent {
        phase: gpui::TouchPhase::Started,
        start_position: press,
        position: press,
    });
    let chosen = ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note is open").read(cx);
        !(e.core.sel.anchor == e.core.sel.head)
    });
    assert!(chosen, "the long press selected the word under the finger");
    cx.simulate_mouse_up(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.run_until_parked();
    draw(cx, &ws, (390., 844.));
    ws.read_with(cx, |w, _| {
        assert_eq!(w.view, View::Doc, "the release stayed in the note");
    });
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// UI audit F16: at 360 wide, every transient surface's box stays inside the window —
/// the guide dialog, the consent sheet, the palette, the margin sheet, the Graph
/// filters sheet, a delete confirmation and the voice sheet. Text overflow showed up
/// first as boxes running past the right edge (F10's guide subtitle).
#[gpui::test]
fn phone_surfaces_stay_inside_360(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let inside = |cx: &mut VisualTestContext, what: &'static str, sel: &'static str| {
        let b = cx
            .debug_bounds(sel)
            .unwrap_or_else(|| panic!("{what} ({sel}) is drawn"));
        assert!(
            b.origin.x >= px(0.) && b.right() <= px(360.5) && b.bottom() <= px(800.5),
            "{what} inside 360 wide: {sel} at {b:?}"
        );
        b
    };
    let (ws, cx) = open_with_a_tension(cx);
    draw(cx, &ws, (360., 740.));
    // the guide dialog (F10) and its subtitle inside the card
    ws.update_in(cx, |w, window, cx| w.open_network_guide(window, cx));
    draw(cx, &ws, (360., 740.));
    draw(cx, &ws, (360., 740.));
    let card = inside(cx, "guide dialog", "dialog-card");
    let close = inside(cx, "guide dialog", "network-guide-close");
    assert!(
        close.bottom() <= card.bottom() + px(0.5),
        "the guide Close docks inside the card: {close:?} in {card:?}"
    );
    ws.update_in(cx, |w, window, cx| w.android_back(window, cx));
    cx.run_until_parked();
    draw(cx, &ws, (360., 740.));
    // the margin sheet
    let card_id = ws.read_with(cx, |w, _| {
        w.reader
            .cards
            .first()
            .map(|c| c.id.clone())
            .expect("a note")
    });
    ws.update_in(cx, |w, window, cx| {
        w.reader_select(Some(card_id), window, cx)
    });
    draw(cx, &ws, (360., 740.));
    draw(cx, &ws, (360., 740.));
    // the sheet rises by its own height (240 ms): let it land before measuring
    crate::clock::advance(std::time::Duration::from_millis(400));
    draw(cx, &ws, (360., 740.));
    inside(cx, "margin sheet", "touch-sheet");
    inside(cx, "margin sheet", "sheet-close");
    ws.update_in(cx, |w, window, cx| w.reader_select(None, window, cx));
    draw(cx, &ws, (360., 740.));
    // the palette
    ws.update_in(cx, |w, window, cx| w.open_search(window, cx));
    draw(cx, &ws, (360., 740.));
    draw(cx, &ws, (360., 740.));
    inside(cx, "palette", "pal-chips");
    ws.update_in(cx, |w, window, cx| w.close_search(window, cx));
    draw(cx, &ws, (360., 740.));
    // the Graph filters sheet
    ws.update(cx, |w, cx| w.gx_open(Mode::Graph, cx));
    draw_graph_until_ready(cx, &ws, (360., 740.));
    ws.update(cx, |w, cx| {
        w.gx.filters = true;
        cx.notify();
    });
    draw(cx, &ws, (360., 740.));
    inside(cx, "graph filters", "gx-filters-sheet");
    ws.update(cx, |w, cx| {
        w.gx.filters = false;
        cx.notify();
    });
    draw(cx, &ws, (360., 740.));
    // a delete confirmation (the shared Dialog, capped at the window)
    let note = ws.read_with(cx, |w, _| w.current.clone().unwrap_or_default());
    ws.update(cx, |w, cx| {
        w.confirm = Some(crate::app::Confirm::Delete {
            rows: vec![w.store.key(&note)],
            batch: false,
        });
        cx.notify();
    });
    draw(cx, &ws, (360., 740.));
    draw(cx, &ws, (360., 740.));
    inside(cx, "delete confirmation", "dialog-card");
    ws.update(cx, |w, cx| {
        w.confirm = None;
        cx.notify();
    });
    draw(cx, &ws, (360., 740.));
    // the consent sheet
    ready_remote(&ws, cx);
    ws.update_in(cx, |_w, _window, cx| {
        crate::delu_consent::request(crate::delu_consent::Action::CheckMe, cx);
    });
    draw(cx, &ws, (360., 740.));
    draw(cx, &ws, (360., 740.));
    crate::clock::advance(std::time::Duration::from_millis(400));
    draw(cx, &ws, (360., 740.));
    inside(cx, "consent sheet", "consent-sheet");
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// UI audit F05: opening the palette (dock search or ⌘K) starts with an empty query,
/// whatever sentence the caret sits in — the words at the caret are never preseeded.
#[gpui::test]
fn phone_palette_opens_with_an_empty_query(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(
        cx,
        "# N\n\ntalking in whether you are welcome here today friend\n",
    );
    draw(cx, &ws, (390., 844.));
    ws.update_in(cx, |w, window, cx| w.open_search(window, cx));
    draw(cx, &ws, (390., 844.));
    let query = ws.read_with(cx, |w, cx| w.search.read(cx).text.clone());
    assert_eq!(query, "", "the palette query starts empty");
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}
/// The phone outline (spec §7): a note with headings opens at 390 with no catalogue pin anywhere
/// in the frame, whatever the stored pin says; the ⋯ menu carries the Outline row, the sheet's
/// rows are 48 px, tapping one jumps, Back closes the sheet first, and a note switch clears it.
#[gpui::test]
fn phone_outline_lives_in_the_more_menu(cx: &mut TestAppContext) {
    use crate::editor::Reveal;
    use crate::nav_history::BackStep;
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(500)));

    fn headings_note() -> String {
        let mut s = String::from("First words.\n\n## Alpha\n\n");
        for i in 0..30 {
            s.push_str(&format!(
                "Filler paragraph {i} with enough words to scroll.\n\n"
            ));
        }
        s.push_str("## Beta\n\nLast words.\n");
        s
    }
    fn center(cx: &mut VisualTestContext, name: &'static str) -> gpui::Point<gpui::Pixels> {
        cx.debug_bounds(name)
            .unwrap_or_else(|| panic!("{name} is drawn"))
            .center()
    }
    fn reveal_of(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> Option<usize> {
        ws.read_with(cx, |w, cx| {
            let e = w.editor.as_ref().expect("the note is open").read(cx);
            e.reveal
                .as_ref()
                .and_then(|(r, _)| match r {
                    Reveal::Block(id) => Some(*id),
                    _ => None,
                })
                .and_then(|id| e.core.units().iter().position(|u| u.id == id))
        })
    }
    fn beta_ix(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> usize {
        ws.read_with(cx, |w, cx| {
            let e = w.editor.as_ref().expect("the note is open").read(cx);
            e.core
                .units()
                .iter()
                .position(|u| {
                    e.core
                        .text_of(u.id)
                        .is_some_and(|t| t.text.trim() == "Beta")
                })
                .expect("the Beta heading")
        })
    }

    // The headline test: no pin at 390, with the column still the phone's.
    let (ws, cx) = open_with_text(cx, &headings_note());
    ws.update(cx, |w, cx| {
        if let Some(ed) = &w.editor {
            ed.update(cx, |e, cx| e.set_catalogue_stored_pinned(true, cx));
        }
    });
    draw(cx, &ws, (390., 844.));
    assert!(
        cx.debug_bounds("cat-pin-true").is_none(),
        "a stored pin draws no catalogue button on a phone"
    );
    assert!(
        cx.debug_bounds("catalogue").is_none(),
        "no catalogue panel floats over a phone page"
    );
    let text = cx.debug_bounds("page-text").expect("the page text");
    assert!(
        (f32::from(text.origin.x) - 32.).abs() <= 1.5,
        "the text column stays the phone column: {text:?}"
    );

    // ⋯ → Outline → sheet; tap Beta → jump lands, sheet gone.
    let at = center(cx, "doc-more");
    cx.simulate_click(at, gpui::Modifiers::none());
    draw(cx, &ws, (390., 844.));
    let at = center(cx, "dm-outline");
    cx.simulate_click(at, gpui::Modifiers::none());
    draw(cx, &ws, (390., 844.));
    assert!(
        !ws.read_with(cx, |w, _| w.doc_menu),
        "selecting Outline closes the menu"
    );
    let sheet = cx.debug_bounds("outline-sheet").expect("the outline sheet");
    let win = cx.debug_bounds("page").expect("the page");
    assert!(
        sheet.origin.x >= win.origin.x && sheet.right() <= win.right() + px(0.5),
        "the sheet sits inside the window: {sheet:?} in {win:?}"
    );
    assert!(
        (f32::from(sheet.size.width) - 390.).abs() <= 0.5,
        "the sheet spans the phone width: {sheet:?}"
    );
    assert!(
        f32::from(sheet.size.height) <= 844. * 0.6 + 1.,
        "the sheet is at most 60% of the viewport: {sheet:?}"
    );
    assert!(cx.debug_bounds("outline-row-0").is_some(), "the title row");
    for (name, _) in [
        ("outline-row-0", 0),
        ("outline-row-1", 1),
        ("outline-row-2", 2),
    ] {
        let row = cx
            .debug_bounds(name)
            .unwrap_or_else(|| panic!("{name} drawn"));
        assert!(
            f32::from(row.size.height) >= 48.,
            "{name} meets the 48 px touch rule: {row:?}"
        );
    }
    assert_inside(cx, "outline-sheet", "outline-row-1");
    assert_eq!(reveal_of(&ws, cx), None, "nothing jumped yet");
    let at = center(cx, "outline-row-2");
    cx.simulate_click(at, gpui::Modifiers::none());
    assert_eq!(
        reveal_of(&ws, cx),
        Some(beta_ix(&ws, cx)),
        "the jump revealed the Beta heading"
    );
    draw(cx, &ws, (390., 844.));
    assert!(
        cx.debug_bounds("outline-sheet").is_none(),
        "tapping a heading closes the sheet"
    );

    // Back closes the sheet first, on the same note; Esc the same. Then a note switch clears it.
    ws.update(cx, |w, cx| w.open_outline_sheet(cx));
    draw(cx, &ws, (390., 844.));
    assert!(cx.debug_bounds("outline-sheet").is_some());
    let (view, note) = ws.read_with(cx, |w, _| (w.view, w.current.clone()));
    ws.update_in(cx, |w, window, cx| {
        assert_eq!(w.android_back_step(window, cx), BackStep::CloseLayer);
        w.android_back(window, cx);
        assert!(!w.outline_sheet, "Back closed the sheet");
        assert_eq!((w.view, w.current.clone()), (view, note.clone()));
    });
    draw(cx, &ws, (390., 844.));
    assert!(cx.debug_bounds("outline-sheet").is_none());
    ws.update(cx, |w, cx| w.open_outline_sheet(cx));
    draw(cx, &ws, (390., 844.));
    cx.simulate_keystrokes("escape");
    draw(cx, &ws, (390., 844.));
    assert!(
        !ws.read_with(cx, |w, _| w.outline_sheet),
        "Esc closed the sheet"
    );
    assert_eq!(ws.read_with(cx, |w, _| w.view), View::Doc);

    let other = ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .find(|e| Some(&e.id) != w.current.as_ref())
            .map(|e| e.id.clone())
            .expect("a second entry")
    });
    ws.update(cx, |w, cx| w.open_outline_sheet(cx));
    ws.update_in(cx, |w, window, cx| w.open(&other, window, cx));
    draw(cx, &ws, (390., 844.));
    assert!(
        !ws.read_with(cx, |w, _| w.outline_sheet),
        "leaving the note clears the sheet"
    );
    assert!(cx.debug_bounds("outline-sheet").is_none());
    crate::design::motion::freeze(None);
}

/// Gating (spec §7.4-5): no headings or the outline pref off means no menu row; at 820 (Overlay)
/// the desktop button stays and there is no menu row (the Compact-only lock).
#[gpui::test]
fn phone_outline_row_gating(cx: &mut TestAppContext) {
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(500)));
    fn open_phone_menu(cx: &mut VisualTestContext, ws: &Entity<Workspace>) {
        let at = cx.debug_bounds("doc-more").expect("the ⋯ button").center();
        cx.simulate_click(at, gpui::Modifiers::none());
        draw(cx, ws, (390., 844.));
    }

    let (ws, cx) = open_files(
        cx,
        &[
            (
                "Plain".to_owned(),
                "Plain words, no more headings.\n".to_owned(),
            ),
            ("Headed".to_owned(), "## A\n\nWords.\n".to_owned()),
        ],
    );
    // Open Plain by name: which entry lists first is the scan's order, not the test's to assume.
    let plain_id = ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .find(|e| e.title == "Plain")
            .map(|e| e.id.clone())
            .expect("the plain entry")
    });
    ws.update_in(cx, |w, window, cx| w.open(&plain_id, window, cx));
    draw(cx, &ws, (390., 844.));
    open_phone_menu(cx, &ws);
    assert!(ws.read_with(cx, |w, _| w.doc_menu), "the ⋯ menu is open");
    assert!(
        cx.debug_bounds("dm-outline").is_none(),
        "a note without headings shows no Outline row"
    );

    let headed_id = ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .find(|e| Some(&e.id) != w.current.as_ref())
            .map(|e| e.id.clone())
            .expect("the headed entry")
    });
    ws.update_in(cx, |w, window, cx| {
        w.doc_menu = false;
        w.open(&headed_id, window, cx);
    });
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.hide_outline = true, cx);
    });
    draw(cx, &ws, (390., 844.));
    open_phone_menu(cx, &ws);
    assert!(ws.read_with(cx, |w, _| w.doc_menu), "the ⋯ menu is open");
    assert!(
        cx.debug_bounds("dm-outline").is_none(),
        "the outline pref off shows no Outline row"
    );
    ws.update(cx, |w, cx| w.set_pref(|p| p.hide_outline = false, cx));
    draw(cx, &ws, (390., 844.));
    assert!(
        cx.debug_bounds("dm-outline").is_some(),
        "with headings and the pref on, the Outline row is there"
    );
    cx.simulate_keystrokes("escape");
    draw(cx, &ws, (820., 1100.));
    assert!(
        cx.debug_bounds("cat-pin-true").is_some() || cx.debug_bounds("cat-pin-false").is_some(),
        "the catalogue button remains at tablet width"
    );
    let at = cx.debug_bounds("doc-more").expect("the ⋯ button").center();
    cx.simulate_click(at, gpui::Modifiers::none());
    draw(cx, &ws, (820., 1100.));
    assert!(
        cx.debug_bounds("dm-outline").is_none(),
        "no Outline row above the phone width"
    );
    crate::design::motion::freeze(None);
}

/// UX slice 7 (A) outline regression set, the halves the big outline test does not
/// cover: a fresh workspace has no sheet open, open/close writes nothing to the
/// store, a tap outside (the scrim) closes it, and opening a folder clears it.
#[gpui::test]
fn the_outline_sheet_is_transient(cx: &mut TestAppContext) {
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(500)));
    let (ws, cx) = open_files(
        cx,
        &[
            (
                "Headed".to_owned(),
                "First words.\n\n## Alpha\n\nWords.\n\n## Beta\n\nLast words.\n".to_owned(),
            ),
            ("Sub/Other".to_owned(), "# Other\n\nWords.\n".to_owned()),
        ],
    );
    draw(cx, &ws, (390., 844.));
    assert!(
        !ws.read_with(cx, |w, _| w.outline_sheet),
        "a fresh workspace has no outline sheet open"
    );
    // Open the headed note itself (the folder's note may be the open one).
    let headed = ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .find(|e| e.title == "Headed")
            .map(|e| e.id.clone())
            .expect("the headed note")
    });
    ws.update_in(cx, |w, window, cx| w.open(&headed, window, cx));
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    let store_before = ws.update(cx, |w, _| format!("{:?}", w.store.list()));
    ws.update(cx, |w, cx| w.open_outline_sheet(cx));
    draw(cx, &ws, (390., 844.));
    let sheet = cx
        .debug_bounds("outline-sheet")
        .expect("the sheet is drawn");
    // A tap outside the sheet, on the scrim above it, closes it.
    cx.simulate_click(
        gpui::point(sheet.origin.x + px(8.), sheet.origin.y - px(24.)),
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (390., 844.));
    assert!(
        !ws.read_with(cx, |w, _| w.outline_sheet),
        "a tap outside closed the sheet"
    );
    assert!(
        cx.debug_bounds("outline-sheet").is_none(),
        "and it is undrawn"
    );
    let store_after = ws.update(cx, |w, _| format!("{:?}", w.store.list()));
    assert_eq!(
        store_after, store_before,
        "opening and closing the sheet wrote nothing to the store"
    );
    // Opening a folder clears a sheet left open on the note.
    let folder = ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .find(|e| e.meta.folder.is_some())
            .map(|e| e.id.clone())
            .expect("the Sub folder")
    });
    ws.update(cx, |w, cx| w.open_outline_sheet(cx));
    draw(cx, &ws, (390., 844.));
    assert!(cx.debug_bounds("outline-sheet").is_some());
    ws.update_in(cx, |w, window, cx| w.open(&folder, window, cx));
    draw(cx, &ws, (390., 844.));
    assert!(
        !ws.read_with(cx, |w, _| w.outline_sheet),
        "opening the folder cleared the sheet"
    );
    assert_eq!(ws.read_with(cx, |w, _| w.view), View::Folder);
    crate::design::motion::freeze(None);
}

/// Slice 3: at phone width the compact History banner carries the version
/// track (44px touch row under the title), the handle follows the selected
/// version, and dragging to the right end returns to Now on release.
#[gpui::test]
fn the_phone_banner_carries_the_track(cx: &mut TestAppContext) {
    // The tick math the drag relies on (the scrubber module's own unit
    // tests trip the crate recursion limit, so they live here).
    {
        use crate::design::{ScrubTick, fraction_for_index, nearest_tick};
        let tick = |dim: bool| ScrubTick {
            named: false,
            dim,
            now: false,
            label: String::new(),
        };
        assert_eq!(fraction_for_index(0, 1), 1.);
        assert!((fraction_for_index(1, 3) - 0.5).abs() < 1e-6);
        let ticks = vec![tick(false), tick(true), tick(false)];
        assert_eq!(
            nearest_tick(0.5, &ticks),
            0,
            "dimmed middle tick is skipped"
        );
        assert_eq!(nearest_tick(0.6, &ticks), 2);
        assert_eq!(nearest_tick(0.5, &[]), 0);
    }
    let (ws, cx) = open_with_text(cx, "# Parking\n\nFirst marker alpha.\n");
    let id = ws
        .read_with(cx, |w, _| w.current.clone())
        .expect("the note is open");
    draw(cx, &ws, (390., 844.));
    ws.update(cx, |w, _| {
        assert!(
            w.store
                .save_version_now(&w.store.key(&id))
                .expect("the first version saves"),
            "the first version is written"
        );
    });
    cx.simulate_input(" beta");
    cx.run_until_parked();
    ws.update(cx, |w, cx| {
        w.flush(cx);
    });
    ws.update(cx, |w, _| {
        assert!(
            w.store
                .save_version_now(&w.store.key(&id))
                .expect("the second version saves"),
            "the edited text is a second version"
        );
    });
    let versions = ws.read_with(cx, |w, _| w.store.versions(&w.store.key(&id)));
    assert_eq!(versions.len(), 2, "two versions are kept: {versions:?}");
    let older = versions[1].name.clone();
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| {
            w.open_history(&id, window, cx);
            w.preview_version(&older, window, cx);
        })
    });
    draw(cx, &ws, (390., 844.));
    let track = cx.debug_bounds("history-scrub").expect("the track");
    assert_inside(cx, "history-banner", "history-scrub");
    assert!(
        track.size.height >= px(44.),
        "the track keeps a 44px touch row: {track:?}"
    );
    let restore = cx
        .debug_bounds("history-restore")
        .expect("Restore this version");
    let drawer = cx
        .debug_bounds("history-drawer")
        .expect("the history drawer");
    assert!(
        restore.bottom() <= drawer.top(),
        "390: Restore clears the drawer under the taller banner: {restore:?} vs {drawer:?}"
    );
    assert!(
        (ws.read_with(cx, |w, _| w.history.as_ref().expect("history").scrub_pos)).abs() < 1e-6,
        "the handle sits on the oldest tick"
    );
    // Drag to the right end: releasing on Now leaves the preview.
    let y = track.center().y;
    cx.simulate_mouse_down(
        point(track.right() - px(30.), y),
        gpui::MouseButton::Left,
        gpui::Modifiers::none(),
    );
    cx.simulate_mouse_move(
        point(track.right() - px(6.), y),
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    cx.run_until_parked();
    draw(cx, &ws, (390., 844.));
    cx.simulate_mouse_up(
        point(track.right() - px(6.), y),
        gpui::MouseButton::Left,
        gpui::Modifiers::none(),
    );
    cx.run_until_parked();
    // The release settles over at most 160 ms (slice 2): draw until it lands.
    for _ in 0..24 {
        draw(cx, &ws, (390., 844.));
        if ws.read_with(cx, |w, _| w.preview.is_none()) {
            break;
        }
        crate::clock::advance(std::time::Duration::from_millis(25));
    }
    draw(cx, &ws, (390., 844.));
    assert!(
        ws.read_with(cx, |w, _| w.preview.is_none()),
        "releasing on Now returns to the live note"
    );
    assert!(
        ws.read_with(cx, |w, _| w.history.as_ref().expect("history").scrub_pos
            - 1.)
            .abs()
            < 1e-6,
        "the handle rests on Now"
    );
}

/// P11: a touch drag that starts anywhere on the phone track (not on the
/// thumb) moves it — the press claims the gesture (`prevent_default`), so
/// the recognizer resolves a drag instead of a scroll pan and the moves
/// reach the scrubber. Without the claim the swipe resolved as scroll and
/// the thumb never moved on Android.
#[gpui::test]
fn a_touch_drag_on_the_track_moves_the_thumb(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, "# Parking\n\nFirst marker alpha.\n");
    let id = ws
        .read_with(cx, |w, _| w.current.clone())
        .expect("the note is open");
    draw(cx, &ws, (390., 844.));
    ws.update(cx, |w, _| {
        assert!(
            w.store
                .save_version_now(&w.store.key(&id))
                .expect("v1 saves")
        );
    });
    cx.simulate_input(" beta");
    cx.run_until_parked();
    ws.update(cx, |w, cx| w.flush(cx));
    ws.update(cx, |w, _| {
        assert!(
            w.store
                .save_version_now(&w.store.key(&id))
                .expect("v2 saves")
        );
    });
    let versions = ws.read_with(cx, |w, _| w.store.versions(&w.store.key(&id)));
    assert_eq!(versions.len(), 2, "two versions: {versions:?}");
    let older = versions[1].name.clone();
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| {
            w.open_history(&id, window, cx);
            w.preview_version(&older, window, cx);
        })
    });
    draw(cx, &ws, (390., 844.));
    let track = cx.debug_bounds("history-scrub").expect("the track");
    assert!(
        (ws.read_with(cx, |w, _| w.history.as_ref().expect("history").scrub_pos)).abs() < 1e-6,
        "the thumb starts on the oldest tick"
    );
    let y = track.center().y;
    let start = point(track.center().x, y);
    let mid = point(track.right() - px(60.), y);
    let touch = |phase: gpui::TouchPhase, position: gpui::Point<gpui::Pixels>| gpui::TouchEvent {
        id: gpui::TouchId(7),
        phase,
        position,
        predicted_position: None,
        force: None,
    };
    cx.simulate_event(touch(gpui::TouchPhase::Started, start));
    draw(cx, &ws, (390., 844.));
    let after_press = ws.read_with(cx, |w, _| w.history.as_ref().expect("history").scrub_pos);
    assert!(
        after_press > 0.3,
        "a press anywhere on the track jumps there (pos {after_press})"
    );
    cx.simulate_event(touch(gpui::TouchPhase::Moved, mid));
    draw(cx, &ws, (390., 844.));
    let after_move = ws.read_with(cx, |w, _| w.history.as_ref().expect("history").scrub_pos);
    assert!(
        after_move > after_press,
        "the moves reach the scrubber (pos {after_press} -> {after_move})"
    );
    cx.simulate_event(touch(gpui::TouchPhase::Ended, mid));
    cx.run_until_parked();
    for _ in 0..24 {
        draw(cx, &ws, (390., 844.));
        if ws.read_with(cx, |w, _| w.preview.is_none()) {
            break;
        }
        crate::clock::advance(std::time::Duration::from_millis(25));
    }
    draw(cx, &ws, (390., 844.));
    assert!(
        ws.read_with(cx, |w, _| w.preview.is_none()),
        "releasing near the right end settles on Now"
    );
}

/// Title travels slice 2: a drawer tap seeds the travel from the row's label at
/// the tap; the drawer slides away under the copy and the note opens a frame
/// after it, typable, with the title landing at `--dur-medium`.
#[gpui::test]
fn a_phone_row_open_carries_the_title(cx: &mut TestAppContext) {
    use super::title_travel::{playful, title_glyphs, travelling, unfreeze};
    let files: Vec<(String, String)> = (0..2)
        .map(|i| (format!("Note {i}"), format!("# Note {i}\n\nWords {i}.\n")))
        .collect();
    let (ws, cx) = open_files(cx, &files);
    draw(cx, &ws, (390., 844.));
    let here = ws
        .read_with(cx, |w, _| w.current.clone())
        .expect("a note is open");
    let other = ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .find(|e| e.id != here)
            .map(|e| e.id.clone())
            .expect("another note")
    });
    ws.update_in(cx, |w, window, cx| w.toggle_drawer(window, cx));
    crate::clock::advance(std::time::Duration::from_millis(450));
    draw(cx, &ws, (390., 844.));
    playful(cx);
    let other_title = ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .find(|e| e.id == other)
            .map(|e| e.title.clone())
            .expect("the other note")
    });
    let (_, box_) = super::title_travel::row_box(&ws, cx, &other_title);
    let at = box_.center();
    cx.simulate_click(at, gpui::Modifiers::none());
    cx.run_until_parked();
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    assert_eq!(
        ws.read_with(cx, |w, _| w.current.clone()),
        Some(other.clone()),
        "the picked note opened"
    );
    assert_eq!(
        travelling(&ws, cx),
        Some(other),
        "the travel runs from the drawer row"
    );
    assert!(
        title_glyphs(&ws, cx).is_empty(),
        "the editor hides the travelling title at t=0"
    );
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(240)));
    assert!(
        title_glyphs(&ws, cx).len() >= 4,
        "at 240 ms the phone title is painted in place"
    );
    draw(cx, &ws, (390., 844.));
    assert_eq!(travelling(&ws, cx), None, "the travel ended at landing");
    unfreeze();
}

/// Owner, 12 Dec 2026: the phone bar shows a Back chevron right after the library
/// button only when history holds a place to step back to, named as the desktop
/// arrow names it, and the tap runs the same step as the system Back.
#[gpui::test]
fn phone_back_appears_only_with_history_and_steps_back(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let files = [
        (
            "Parking".to_owned(),
            "# Parking\n\nSee [[Newsletter]].\n".to_owned(),
        ),
        (
            "Newsletter".to_owned(),
            "# Newsletter\n\nWords.\n".to_owned(),
        ),
    ];
    let (ws, cx) = open_files(cx, &files);
    // a window that opened on the note: one place, nothing behind it
    ws.update(cx, |w, cx| {
        w.nav = Default::default();
        w.nav_here(cx);
    });
    draw(cx, &ws, (390., 844.));
    assert!(
        cx.debug_bounds("phone-back").is_none(),
        "no Back control with nothing behind it (no disabled one either)"
    );
    assert_eq!(ws.read_with(cx, |w, _| w.back_entry_label()), None);
    let (first, first_title, other) = ws.read_with(cx, |w, _| {
        let first = w.current.clone().expect("a note is open");
        let title = crate::settings::display_title(
            &w.entries
                .iter()
                .find(|e| e.id == first)
                .expect("the open note")
                .title,
        );
        let other = w
            .entries
            .iter()
            .find(|e| e.id != first)
            .map(|e| e.id.clone())
            .expect("another note");
        (first, title, other)
    });
    ws.update_in(cx, |w, window, cx| w.open(&other, window, cx));
    draw(cx, &ws, (390., 844.));
    let back = cx
        .debug_bounds("phone-back")
        .expect("Back with history behind it");
    let toggle = cx
        .debug_bounds("sidebar-toggle")
        .expect("the library button");
    assert!(
        back.origin.x >= toggle.right() - px(0.5),
        "Back sits right after the library button: {back:?} after {toggle:?}"
    );
    assert_eq!(
        ws.read_with(cx, |w, _| w.back_entry_label()),
        Some(format!("Back to {first_title}")),
        "the label names the note Back returns to"
    );
    cx.simulate_click(back.center(), gpui::Modifiers::none());
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    assert_eq!(
        ws.read_with(cx, |w, _| w.current.clone()),
        Some(first.clone()),
        "the tap stepped back to the first note"
    );
    // From the Graph into a note and back: the label names the Graph, and the
    // step lands on the Graph view (its zoom plays in reverse).
    ws.update(cx, |w, cx| w.gx_open(Mode::Graph, cx));
    draw_graph_until_ready(cx, &ws, (390., 844.));
    ws.update_in(cx, |w, window, cx| w.open(&other, window, cx));
    draw(cx, &ws, (390., 844.));
    assert_eq!(
        ws.read_with(cx, |w, _| w.back_entry_label()),
        Some("Back to Graph".into()),
        "the label names the Graph as the desktop arrow does"
    );
    let back = cx.debug_bounds("phone-back").expect("Back to the Graph");
    cx.simulate_click(back.center(), gpui::Modifiers::none());
    draw_graph_until_ready(cx, &ws, (390., 844.));
    assert_eq!(
        ws.read_with(cx, |w, _| w.view),
        View::Graph,
        "the tap stepped back to the Graph"
    );
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// Sanity P10: on the phone the palette's Commands list (the `>` chip's tab)
/// carries the shared "Move to folder" command for the open note, and running
/// it opens the Move dialog for that note.
#[gpui::test]
fn phone_palette_commands_list_move_to_folder(cx: &mut TestAppContext) {
    use crate::delu_palette::{COMMANDS, Row};
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let files = [
        ("Parking".to_owned(), "# Parking\n\nCars.\n".to_owned()),
        (
            "Essays/Newsletter".to_owned(),
            "# Newsletter\n\nWords.\n".to_owned(),
        ),
    ];
    let (ws, cx) = open_files(cx, &files);
    let parking = ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .find(|e| e.title == "Parking")
            .map(|e| e.id.clone())
            .expect("Parking is listed")
    });
    ws.update_in(cx, |w, window, cx| w.open(&parking, window, cx));
    draw(cx, &ws, (390., 844.));
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| {
            w.open_search(window, cx);
            w.search.update(cx, |f, cx| f.set_text(">", cx));
            let rows = w.palette_rows(cx).to_vec();
            let ix = rows
                .iter()
                .position(
                    |r| matches!(r, Row::Command(c) if COMMANDS[*c].title == "Move to folder"),
                )
                .expect("Move to folder is in the phone palette's Commands list");
            w.run_palette_row(ix, window, cx);
        })
    });
    cx.run_until_parked();
    assert!(
        ws.read_with(cx, |w, _| w.move_dlg.is_some()),
        "the command opened the Move dialog for the open note"
    );
    draw(cx, &ws, (390., 844.));
    assert!(
        cx.debug_bounds("dialog-card").is_some(),
        "the Move dialog is drawn at phone width"
    );
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// Item 37: the Move dialog makes a folder, keeps the dialog open, and selects
/// the new folder as the destination.
#[gpui::test]
fn move_dialog_makes_a_folder_and_selects_it(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let files = [
        ("Parking".to_owned(), "# Parking\n\nCars.\n".to_owned()),
        (
            "Essays/Newsletter".to_owned(),
            "# Newsletter\n\nWords.\n".to_owned(),
        ),
    ];
    let (ws, cx) = open_files(cx, &files);
    let parking = ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .find(|e| e.title == "Parking")
            .map(|e| e.id.clone())
            .expect("Parking is listed")
    });
    ws.update_in(cx, |w, window, cx| w.open_move(vec![parking], window, cx));
    cx.run_until_parked();
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    let nf = cx
        .debug_bounds("move-new-folder")
        .expect("New folder in the Move dialog");
    cx.simulate_click(nf.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    ws.read_with(cx, |w, _| {
        let dlg = w.move_dlg.as_ref().expect("the dialog stays open");
        let new_id = dlg
            .target
            .clone()
            .flatten()
            .expect("the new folder is the chosen destination");
        let folder = w
            .entries
            .iter()
            .find(|e| e.key() == new_id)
            .expect("the new folder is listed");
        assert!(
            folder.meta.folder.is_some(),
            "the destination is a folder: {folder:?}"
        );
    });
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// Sanity P10: the editor ⋯ menu's "Move to…" row opens the Move dialog
/// for the open note; at phone widths (390 and 360) the dialog fits the window
/// with 48 px targets, and choosing a folder moves the note there.
#[gpui::test]
fn phone_move_to_folder_from_the_more_menu_moves_the_note(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let files = [
        ("Parking".to_owned(), "# Parking\n\nCars.\n".to_owned()),
        (
            "Essays/Newsletter".to_owned(),
            "# Newsletter\n\nWords.\n".to_owned(),
        ),
        ("Ideas/Ines".to_owned(), "# Ines\n\nA friend.\n".to_owned()),
    ];
    let (ws, cx) = open_files(cx, &files);
    let (parking, essays) = ws.read_with(cx, |w, _| {
        let parking = w
            .entries
            .iter()
            .find(|e| e.title == "Parking")
            .map(|e| e.id.clone())
            .expect("Parking is listed");
        let essays = w
            .entries
            .iter()
            .find(|e| e.meta.folder.is_some() && e.title == "Essays")
            .map(|e| e.id.clone())
            .expect("the Essays folder is listed");
        (parking, essays)
    });
    ws.update_in(cx, |w, window, cx| w.open(&parking, window, cx));
    draw(cx, &ws, (390., 844.));
    // ⋯ menu -> Move to…
    let more = cx.debug_bounds("doc-more").expect("the More button");
    cx.simulate_click(more.center(), gpui::Modifiers::none());
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    let mv = cx.debug_bounds("dm-move").expect("Move to… in the ⋯ menu");
    cx.simulate_click(mv.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    assert!(
        ws.read_with(cx, |w, _| w.move_dlg.is_some()),
        "the row opened the Move dialog"
    );
    let card = cx
        .debug_bounds("dialog-card")
        .expect("the Move dialog card");
    assert!(
        card.left() >= px(0.) && card.right() <= px(390.) && card.top() >= px(0.),
        "the dialog fits 390 wide: {card:?}"
    );
    let row = cx
        .update(|window, _| window.debug_bounds(&format!("move-{essays}")))
        .expect("the Essays folder row");
    assert!(
        row.size.height >= px(48.),
        "folder rows are 48 px targets on the phone: {row:?}"
    );
    let ok = cx.debug_bounds("move-ok").expect("the Move button");
    assert!(
        ok.size.height >= px(48.),
        "the Move button is a 48 px target on the phone: {ok:?}"
    );
    // choose Essays and move
    cx.simulate_click(row.center(), gpui::Modifiers::none());
    draw(cx, &ws, (390., 844.));
    cx.simulate_click(ok.center(), gpui::Modifiers::none());
    let mut moved = false;
    for _ in 0..20 {
        cx.run_until_parked();
        draw(cx, &ws, (390., 844.));
        moved = ws.read_with(cx, |w, _| {
            w.entries
                .iter()
                .any(|e| e.title == "Parking" && e.meta.rel == "Essays/Parking.md")
        });
        if moved {
            break;
        }
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(100));
    }
    assert!(moved, "Parking moved into Essays (rel Essays/Parking.md)");
    // at 360 the dialog still fits, with the same targets
    let current = ws.read_with(cx, |w, _| w.current.clone().expect("a note is open"));
    ws.update_in(cx, |w, window, cx| w.open_move(vec![current], window, cx));
    cx.run_until_parked();
    draw(cx, &ws, (360., 640.));
    draw(cx, &ws, (360., 640.));
    let card = cx
        .debug_bounds("dialog-card")
        .expect("the Move dialog at 360");
    assert!(
        card.left() >= px(0.) && card.right() <= px(360.) && card.bottom() <= px(640.),
        "the dialog fits 360x640: {card:?}"
    );
    let ok = cx.debug_bounds("move-ok").expect("the Move button at 360");
    assert!(
        ok.size.height >= px(48.),
        "the Move button stays a 48 px target at 360: {ok:?}"
    );
    let cancel = cx
        .debug_bounds("move-cancel")
        .expect("the Cancel button at 360");
    // B1: while the dialog is open the toast sits at the top, never over
    // its buttons.
    if let Some(toast) = cx.debug_bounds("toaster") {
        assert!(
            toast.bottom() <= cancel.top()
                || toast.top() >= cancel.bottom()
                || toast.right() <= cancel.left()
                || toast.left() >= cancel.right(),
            "the toast clears Cancel while the dialog is open: toast {toast:?}, cancel {cancel:?}"
        );
    }
    cx.simulate_click(cancel.center(), gpui::Modifiers::none());
    draw(cx, &ws, (360., 640.));
    assert!(
        ws.read_with(cx, |w, _| w.move_dlg.is_none()),
        "Cancel closed the dialog"
    );
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// Sanity P5: a real touch tap on a wikilink chip opens the linked note on the
/// phone, the Back chevron appears in the top bar naming the note the chip was
/// in, and tapping it returns there. System Back repeated past the first note
/// never goes forward to the linked note again.
#[gpui::test]
fn phone_chevron_shows_after_a_chip_tap_and_returns(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let files = [
        (
            "Parking".to_owned(),
            "# Parking\n\nSee [[Newsletter]].\n".to_owned(),
        ),
        (
            "Newsletter".to_owned(),
            "# Newsletter\n\nWords.\n".to_owned(),
        ),
    ];
    let (ws, cx) = open_files(cx, &files);
    let (parking, newsletter) = ws.read_with(cx, |w, _| {
        let find = |title: &str| {
            w.entries
                .iter()
                .find(|e| e.title == title)
                .map(|e| e.id.clone())
                .expect("the note is listed")
        };
        (find("Parking"), find("Newsletter"))
    });
    // a window that opened on Parking: one place, nothing behind it
    ws.update_in(cx, |w, window, cx| {
        w.open(&parking, window, cx);
        w.nav = Default::default();
        w.nav_here(cx);
    });
    draw(cx, &ws, (390., 844.));
    assert!(
        cx.debug_bounds("phone-back").is_none(),
        "no chevron with nothing behind it"
    );
    // a real touch tap on the chip: started and ended on it
    let block = block_with_text(&ws, cx, "Newsletter");
    let at = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("the note")
            .read(cx)
            .core
            .text_of(block)
            .and_then(|t| t.text.find("Newsletter"))
            .expect("the chip's words")
    });
    let press = caret_point(&ws, cx, block, at + 2) + point(px(1.), px(6.));
    phone_touch(cx, 700, gpui::TouchPhase::Started, press);
    phone_touch(cx, 700, gpui::TouchPhase::Ended, press);
    cx.run_until_parked();
    draw(cx, &ws, (390., 844.));
    assert_eq!(
        ws.read_with(cx, |w, _| w.current.clone()),
        Some(newsletter.clone()),
        "the chip tap opened the linked note"
    );
    assert_eq!(
        ws.read_with(cx, |w, _| w.back_entry_label()),
        Some("Back to Parking".into()),
        "history names the note the chip was in"
    );
    let back = cx
        .debug_bounds("phone-back")
        .expect("the chevron after the chip tap");
    cx.simulate_click(back.center(), gpui::Modifiers::none());
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    assert_eq!(
        ws.read_with(cx, |w, _| w.current.clone()),
        Some(parking.clone()),
        "the chevron returned to the note the chip was in"
    );
    // system Back past the first note: the library, then unhandled — never
    // forward to the linked note again.
    ws.update_in(cx, |w, window, cx| {
        w.android_back(window, cx);
        assert_eq!(
            w.view,
            View::Default,
            "the first system Back past Parking: the library"
        );
        w.android_back(window, cx);
        assert_eq!(
            w.view,
            View::Default,
            "the next system Back leaves the app in place"
        );
        assert_ne!(
            w.current.as_deref(),
            Some(newsletter.as_str()),
            "a repeated system Back went forward to the linked note"
        );
    });
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// Owner, 12 Dec 2026: every phone top-bar control is a 48 px target (the reader
/// count pill keeps its 36 px look inside a 48 px wrapper), the Links slot holds
/// its place with and without links so the count and More never shift, and at
/// 360 the title gives way before any control shrinks or leaves the bar.
#[gpui::test]
fn phone_top_bar_controls_are_48_and_the_links_slot_never_moves(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let files = [
        ("One".to_owned(), "# One\n\nSee [[Two]].\n".to_owned()),
        ("Two".to_owned(), "# Two\n\nWords.\n".to_owned()),
    ];
    let (ws, cx) = open_files(cx, &files);
    let (one, two) = ws.read_with(cx, |w, _| {
        let find = |title: &str| {
            w.entries
                .iter()
                .find(|e| e.title == title)
                .map(|e| e.id.clone())
                .expect("the note is listed")
        };
        (find("One"), find("Two"))
    });
    // the reader count pill appears once a read has run (as the count-chip test primes it)
    let prime_count = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| {
        ws.update(cx, |w, _| w.reader.window_active = true);
        ws.update(cx, |w, cx| w.reader_check_me(cx));
        for _ in 0..6 {
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(400));
            cx.run_until_parked();
        }
        draw(cx, ws, (390., 844.));
    };
    let spots = |cx: &mut VisualTestContext| {
        let conn = cx.debug_bounds("phone-conn").expect("the Links slot");
        let count = cx.debug_bounds("phone-count").expect("the reader count");
        let more = cx.debug_bounds("doc-more").expect("More");
        (conn.origin.x, count.origin.x, more.origin.x)
    };
    // One, linked to Two: build the graph so the chip counts the link.
    ws.update_in(cx, |w, window, cx| w.open(&one, window, cx));
    ws.update(cx, |w, cx| w.gx_open(Mode::Graph, cx));
    draw_graph_until_ready(cx, &ws, (390., 844.));
    ws.update_in(cx, |w, window, cx| {
        w.open(&one, window, cx);
        w.gx.note_connections = false;
    });
    // the bar is at its fullest while the keyboard is up: the count is in it only then
    crate::delu_mobile::set_keyboard(320.);
    draw(cx, &ws, (390., 844.));
    prime_count(&ws, cx);
    let with_links = spots(cx);
    for name in [
        "sidebar-toggle",
        "phone-back",
        "phone-conn",
        "phone-count",
        "doc-more",
    ] {
        let b = cx
            .debug_bounds(name)
            .unwrap_or_else(|| panic!("{name} is drawn"));
        assert!(
            b.size.width >= px(47.5) && b.size.height >= px(47.5),
            "{name} is a 48 px target: {b:?}"
        );
    }
    // Two neighbours, one look (owner, 2026-12-16): the paint is the count pill's
    // 36 px shape; the 48 px box is only the hit area.
    let conn = cx
        .debug_bounds("phone-conn-paint")
        .expect("the Links paint");
    let count = cx
        .debug_bounds("phone-count-paint")
        .expect("the count paint");
    assert_eq!(
        conn.size.height,
        px(36.),
        "the Links paint is the chip's height"
    );
    assert_eq!(count.size.height, px(36.), "the count paint is 36");
    assert_eq!(
        conn.size.height, count.size.height,
        "the two neighbours are one height"
    );
    assert!(
        conn.size.width > conn.size.height,
        "the Links control is a pill, not a circle: {conn:?}"
    );
    // Two has no links: the slot stays, enabled (its empty panel is useful), in place.
    ws.update_in(cx, |w, window, cx| w.open(&two, window, cx));
    draw(cx, &ws, (390., 844.));
    prime_count(&ws, cx);
    let without_links = spots(cx);
    for (label, a, b) in [
        ("Links", with_links.0, without_links.0),
        ("count", with_links.1, without_links.1),
        ("More", with_links.2, without_links.2),
    ] {
        assert!(
            (f32::from(a) - f32::from(b)).abs() <= 0.5,
            "{label} holds its x with and without links: {a:?} vs {b:?}"
        );
    }
    crate::delu_mobile::set_keyboard(0.);
    draw(cx, &ws, (390., 844.));
    let slot = cx
        .debug_bounds("phone-conn")
        .expect("the slot with no links");
    cx.simulate_click(slot.center(), gpui::Modifiers::none());
    draw(cx, &ws, (390., 844.));
    assert!(
        ws.read_with(cx, |w, _| w.gx.note_connections),
        "with no links the slot still opens the panel's empty state"
    );
    ws.update(cx, |w, cx| {
        w.gx.note_connections = false;
        cx.notify();
    });
    // At 360 with Back, links, count and More all present: nothing leaves the
    // bar, no control shrinks, and the right group never meets the left one.
    ws.update_in(cx, |w, window, cx| w.open(&one, window, cx));
    crate::delu_mobile::set_keyboard(320.);
    draw(cx, &ws, (360., 844.));
    draw(cx, &ws, (360., 844.));
    let bar = cx.debug_bounds("top-bar").expect("the top bar");
    assert!(
        bar.origin.x >= px(-0.5) && bar.right() <= px(360.5),
        "the bar stays in the window: {bar:?}"
    );
    let back = cx.debug_bounds("phone-back").expect("Back at 360");
    let conn = cx
        .debug_bounds("phone-conn")
        .expect("the Links slot at 360");
    for name in ["sidebar-toggle", "phone-back", "phone-conn", "doc-more"] {
        let b = cx
            .debug_bounds(name)
            .unwrap_or_else(|| panic!("{name} is drawn at 360"));
        assert!(
            b.size.width >= px(47.5) && b.size.height >= px(47.5),
            "{name} never shrinks at 360: {b:?}"
        );
    }
    // The render-test host is native macOS, whose traffic-light inset (92) rides
    // in `lead()`; a phone or the web build leads with the 12 px margin instead,
    // and a native window never narrows to 360 (`DOC_MIN_W` is 480). So the fit
    // is asserted phone-equivalent: past the lights' room, nothing passes 360,
    // and on a non-mac host the excess is 0, a strict fit.
    let excess = (crate::design::chrome::leading_inset() - 12.).max(0.);
    let more = cx.debug_bounds("doc-more").expect("More at 360");
    assert!(
        more.right() - px(excess) <= px(360.5),
        "the bar fits 360 once the macOS lights' room is removed: {more:?} excess {excess}"
    );
    assert!(
        conn.origin.x >= back.right() - px(0.5),
        "the title gave way between Back and Links: {back:?} vs {conn:?}"
    );
    crate::delu_mobile::set_keyboard(0.);
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// The line under the open note in the phone's drawer says how many comments it holds
/// and no more, and where it does not fit it ends with an ellipsis, never mid-letter.
#[gpui::test]
fn the_drawers_second_line_ends_with_an_ellipsis(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_note(cx);
    super::seed_comments(&ws, cx, 5);
    let lines = |cx: &mut VisualTestContext, w: f32| {
        draw(cx, &ws, (w, 800.));
        ws.update(cx, |w, cx| {
            w.mobile.drawer = true;
            w.mobile.notify_layer(cx);
            cx.notify();
        });
        draw(cx, &ws, (w, 800.));
        crate::delu_mobile::shell::SUB_LINES.with_borrow_mut(Vec::clear);
        ws.update(cx, |w, cx| {
            w.mobile.notify_layer(cx);
            cx.notify();
        });
        draw(cx, &ws, (w, 800.));
        crate::delu_mobile::shell::SUB_LINES
            .with_borrow(|l| l.iter().map(gpui::TextLayout::text).collect::<Vec<_>>())
    };
    let wide = lines(cx, 390.);
    assert!(
        wide.last()
            .is_some_and(|l| l.ends_with(" \u{b7} 5 comments")),
        "the whole line where it fits: {wide:?}"
    );
    let narrow = lines(cx, 280.);
    assert!(
        narrow.last().is_some_and(|l| l.ends_with('\u{2026}')),
        "cut with an ellipsis where it does not: {narrow:?}"
    );
}

/// Android's predictive Back: the progress of a gesture in flight, set as the platform reports
/// it, and a frame drawn with it.
fn back_gesture(ws: &Entity<Workspace>, cx: &mut VisualTestContext, progress: Option<f32>) {
    ws.update(cx, |w, cx| {
        w.mobile.test_back_progress = progress;
        cx.notify();
    });
    draw(cx, ws, (390., 844.));
}

/// An edge swipe on a note starts a Back gesture. With the drawer shut it draws nothing, at any
/// point of the gesture, cancelled or committed: the edge never opens the drawer.
#[gpui::test]
fn a_back_gesture_never_draws_the_shut_drawer(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (390., 844.));
    let shut = |ws: &Entity<Workspace>, cx: &mut VisualTestContext, when: &str| {
        assert!(cx.debug_bounds("mobile-drawer").is_none(), "{when}");
        assert!(!ws.read_with(cx, |w, _| w.mobile.drawer), "{when}");
    };
    // started, moved both ways, cancelled
    for progress in [Some(0.), Some(0.4), Some(1.), Some(0.1), None] {
        back_gesture(&ws, cx, progress);
        shut(&ws, cx, &format!("at {progress:?}"));
    }
    // and committed
    back_gesture(&ws, cx, Some(0.3));
    cx.update(|window, app| ws.update(app, |w, cx| w.android_back(window, cx)));
    back_gesture(&ws, cx, None);
    shut(&ws, cx, "after the commit");
}

/// The open drawer is the layer Back closes: it follows the gesture, comes back when the gesture
/// is cancelled, and closes when it is committed. A menu over it is the layer instead.
#[gpui::test]
fn the_open_drawer_follows_the_back_gesture(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (390., 844.));
    ws.update_in(cx, |w, window, cx| w.toggle_drawer(window, cx));
    let settle = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| {
        for _ in 0..3 {
            crate::clock::advance(std::time::Duration::from_millis(500));
            draw(cx, ws, (390., 844.));
        }
    };
    let p = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| {
        ws.read_with(cx, |w, _| w.mobile.drawer_flow.p())
    };
    settle(&ws, cx);
    assert_eq!(p(&ws, cx), 1.);

    back_gesture(&ws, cx, Some(0.25));
    assert_eq!(p(&ws, cx), 0.75, "it follows");
    back_gesture(&ws, cx, None);
    settle(&ws, cx);
    assert_eq!(p(&ws, cx), 1., "cancelled, it comes back");

    // a menu over the drawer is what Back closes first: the drawer holds still
    ws.update(cx, |w, _| w.shell.lib_open = true);
    back_gesture(&ws, cx, Some(0.5));
    assert_eq!(p(&ws, cx), 1., "the layer under the menu does not move");
    ws.update(cx, |w, _| w.shell.lib_open = false);

    back_gesture(&ws, cx, Some(0.6));
    cx.update(|window, app| ws.update(app, |w, cx| w.android_back(window, cx)));
    back_gesture(&ws, cx, None);
    settle(&ws, cx);
    assert!(
        !ws.read_with(cx, |w, _| w.mobile.drawer),
        "committed, it closes"
    );
    assert!(cx.debug_bounds("mobile-drawer").is_none());
}

/// The link panel fits a phone: 320 wide, at a large system text size and with the keyboard up,
/// its fields and OK stay on screen.
#[gpui::test]
fn the_link_panel_fits_a_narrow_phone(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_text(cx, "# Parking\n\nCities copy the same parking quota.\n");
    draw(cx, &ws, (320., 640.));
    let (block, _) = text_block(&ws, cx);
    ws.update_in(cx, |w, window, cx| {
        let ed = w.editor.clone().expect("the note is open");
        ed.update(cx, |e, cx| {
            e.open_link_panel(block, 0..6, false, window, cx)
        });
    });
    crate::delu_mobile::set_keyboard(300.);
    for scale in [1.0, 1.3] {
        crate::themes::set_system_text_scale(scale);
        draw(cx, &ws, (320., 640.));
        draw(cx, &ws, (320., 640.));
        for part in ["link-panel", "link-ok"] {
            let b = cx
                .debug_bounds(part)
                .unwrap_or_else(|| panic!("{scale}: {part} is drawn"));
            assert!(
                b.left() >= px(0.) && b.right() <= px(320.),
                "{scale}: {part} runs off the screen: {b:?}"
            );
            assert!(
                b.bottom() <= px(340.),
                "{scale}: {part} is under the keyboard: {b:?}"
            );
        }
    }
    crate::themes::set_system_text_scale(1.0);
    crate::delu_mobile::set_keyboard(0.);
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// The dock's pill never shows a bare number or a cut word: Delu's face stands beside whatever
/// fits, on a small phone and at a large system text size too.
#[gpui::test]
fn the_dock_pill_keeps_delus_face_and_whole_words(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_a_tension(cx);
    for (width, scale) in [(320., 1.0), (411., 1.0), (411., 1.3)] {
        crate::themes::set_system_text_scale(scale);
        draw(cx, &ws, (width, 844.));
        draw(cx, &ws, (width, 844.));
        let pill = cx.debug_bounds("bb-notes").expect("the notes pill");
        for part in ["bb-notes-mark", "bb-notes-label"] {
            let b = cx
                .debug_bounds(part)
                .unwrap_or_else(|| panic!("{width} at {scale}: {part} is drawn"));
            assert!(
                b.left() >= pill.left() && b.right() <= pill.right(),
                "{width} at {scale}: {part} is cut: {b:?} in {pill:?}"
            );
        }
    }
    crate::themes::set_system_text_scale(1.0);
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// The open comment card follows a sideways swipe: right is Fair point, left is Dismiss with its
/// Undo line (design-notes 11.6).
#[gpui::test]
fn swiping_a_comment_card_answers_it(cx: &mut TestAppContext) {
    use delu_annot::State;
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    for (reach, answered) in [(-100., State::Dismissed), (100., State::Accepted)] {
        let (ws, cx) = open_with_a_tension(cx);
        draw(cx, &ws, (390., 844.));
        let card = ws.read_with(cx, |w, _| w.reader.cards[0].id.clone());
        ws.update_in(cx, |w, window, cx| w.reader_show(card.clone(), window, cx));
        draw(cx, &ws, (390., 844.));
        // the sheet rises by its own height before it can be swiped
        crate::clock::advance(std::time::Duration::from_millis(400));
        draw(cx, &ws, (390., 844.));
        let at = cx
            .debug_bounds("card-swipe")
            .expect("the sheet's card")
            .center();
        let (x, y) = (f32::from(at.x), f32::from(at.y));
        drawer_swipe(
            cx,
            1,
            x - reach,
            x + reach,
            y,
            std::time::Duration::from_millis(20),
        );
        draw(cx, &ws, (390., 844.));
        let state = ws.read_with(cx, |w, _| {
            w.reader
                .cards
                .iter()
                .find(|c| c.id == card)
                .map(|c| c.state)
        });
        assert_eq!(state, Some(answered), "swiped {reach}");
    }
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// A finger's phone over a note in the folder Essays, and that folder's id.
fn open_phone_folder(
    cx: &mut TestAppContext,
) -> (Entity<Workspace>, &mut VisualTestContext, String) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx, _) = open_in_subfolder(cx);
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    let folder = ws.read_with(cx, |w, _| {
        w.entries
            .iter()
            .find(|e| e.meta.folder.is_some() && e.title == "Essays")
            .map(|e| e.id.clone())
            .expect("the folder is listed")
    });
    (ws, cx, folder)
}

fn click_named(cx: &mut VisualTestContext, ws: &Entity<Workspace>, name: &str) {
    let at = cx
        .update(|window, _| window.debug_bounds(name))
        .unwrap_or_else(|| panic!("{name} is drawn"))
        .center();
    cx.simulate_click(at, gpui::Modifiers::none());
    draw(cx, ws, (390., 844.));
    draw(cx, ws, (390., 844.));
}

/// The field is drawn, has the keys and asked for the phone's keyboard.
fn assert_rename_field(cx: &mut VisualTestContext, ws: &Entity<Workspace>) {
    assert!(
        cx.debug_bounds("touch-rename").is_some(),
        "no field in a row"
    );
    ws.update_in(cx, |w, window, cx| {
        let r = w.rename.as_ref().expect("renaming");
        assert!(
            r.field.read(cx).focus_handle(cx).is_focused(window),
            "the field lost the keys"
        );
    });
    assert!(
        crate::editor::view::take_keyboard_requests() > 0,
        "no keyboard was asked for"
    );
}

fn type_name(cx: &mut VisualTestContext, ws: &Entity<Workspace>, name: &str) {
    let field = ws.read_with(cx, |w, _| {
        w.rename.as_ref().expect("renaming").field.clone()
    });
    field.update(cx, |f, cx| f.set_text(name, cx));
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    draw(cx, ws, (390., 844.));
}

/// 24 Dec, on a phone: Rename in the drawer's row menu showed no field to type in.
#[gpui::test]
fn a_phone_rename_from_the_drawer_has_a_field_in_the_row(cx: &mut TestAppContext) {
    let (ws, cx, folder) = open_phone_folder(cx);
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(500)));
    click_named(cx, &ws, "sidebar-toggle");
    click_named(cx, &ws, &format!("tr-more-{folder}"));
    crate::editor::view::take_keyboard_requests();
    click_named(cx, &ws, "rm-rename");
    assert_rename_field(cx, &ws);
    type_name(cx, &ws, "Letters");
    assert!(ws.read_with(cx, |w, _| w.rename.is_none()));
    assert!(
        ws.read_with(cx, |w, _| w.entries.iter().any(|e| e.title == "Letters")),
        "the folder has its new name"
    );
    crate::design::motion::freeze(None);
}

/// The same from the folder page, where no list is on screen: the drawer opens on the row and
/// does not take the keys from the field. Closing the drawer keeps what was typed.
#[gpui::test]
fn a_phone_rename_from_the_folder_page_opens_the_drawer_on_the_row(cx: &mut TestAppContext) {
    let (ws, cx, folder) = open_phone_folder(cx);
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(500)));
    ws.update_in(cx, |w, window, cx| {
        w.open_folder(&w.store.key(&folder), window, cx);
    });
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    let more = ws
        .read_with(cx, |w, _| w.folder_page.anchor("tb-more"))
        .expect("the header's menu");
    cx.simulate_click(more.center(), gpui::Modifiers::none());
    draw(cx, &ws, (390., 844.));
    crate::editor::view::take_keyboard_requests();
    click_named(cx, &ws, "rm-rename");
    assert!(ws.read_with(cx, |w, _| w.mobile.drawer));
    assert_rename_field(cx, &ws);
    let field = ws.read_with(cx, |w, _| {
        w.rename.as_ref().expect("renaming").field.clone()
    });
    field.update(cx, |f, cx| f.set_text("Drafts", cx));
    ws.update(cx, |w, cx| {
        w.mobile.drawer = false;
        cx.notify();
    });
    draw(cx, &ws, (390., 844.));
    cx.run_until_parked();
    assert!(ws.read_with(cx, |w, _| w.rename.is_none()));
    assert!(ws.read_with(cx, |w, _| w.entries.iter().any(|e| e.title == "Drafts")));
    crate::design::motion::freeze(None);
}

/// 24 Dec, on the phone: a note at the top of the second library had the first library's name
/// in the top bar.
#[gpui::test]
fn the_phone_top_bar_names_the_library_the_note_is_in(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    let second = delu_doc::test_dir::test_dir("delu-second-library").join("QA library");
    std::fs::create_dir_all(&second).expect("a second library");
    std::fs::write(second.join("Trip.md"), "Words.\n").expect("its note");
    cx.update(|_, cx| {
        cx.global::<crate::shared_store::SharedStore>()
            .add_folder(&second)
            .expect("added");
    });
    ws.update_in(cx, |w, window, cx| {
        let rows = w.store.list();
        w.entries.set(rows);
        let id = w
            .entries
            .iter()
            .find(|e| e.meta.rel == "Trip.md")
            .map(|e| e.id.clone())
            .expect("the note is listed");
        w.open(&id, window, cx);
    });
    cx.run_until_parked();
    draw(cx, &ws, (390., 844.));
    assert_eq!(ws.read_with(cx, |w, _| w.crumb_folder().0), "QA library");
}

/// 24 Dec, on the phone: an open heading had no arrow, since only a pointer brought one. The line
/// the caret is on has it, with a target beside the text, while there is something under it.
#[gpui::test]
fn a_phone_can_fold_the_line_the_caret_is_on(cx: &mut TestAppContext) {
    use delu_doc::editor::core::{Pos, Selection};
    let (ws, cx) = open_with_text(cx, "# Parking\n\n## Head one\n\nUnder one\n\n## Head two\n");
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, true));
    draw(cx, &ws, (360., 780.));
    let head = block_with_text(&ws, cx, "Head one");
    let under = block_with_text(&ws, cx, "Under one");
    let last = block_with_text(&ws, cx, "Head two");
    let caret_on = |cx: &mut VisualTestContext, block| {
        ws.update_in(cx, |w, window, cx| {
            let ed = w.editor.clone().expect("the note is open");
            ed.update(cx, |e, cx| {
                window.focus(&e.focus, cx);
                e.core.sel = Selection::caret(Pos::new(block, 0));
                cx.notify();
            });
        });
        draw(cx, &ws, (360., 780.));
        draw(cx, &ws, (360., 780.));
    };
    let folded = |cx: &mut VisualTestContext| {
        ws.read_with(cx, |w, cx| {
            let ed = w.editor.as_ref().expect("the note is open").read(cx);
            ed.core.block(head).is_some_and(|b| b.folded)
        })
    };
    caret_on(cx, under);
    assert!(
        cx.debug_bounds("fold-arrow").is_none(),
        "no arrow away from a heading"
    );
    caret_on(cx, head);
    let arrow = cx
        .debug_bounds("fold-arrow")
        .expect("the caret's heading has its arrow");
    let text = cx.debug_bounds("page-text").expect("the text column");
    assert!(
        arrow.size.height >= px(44.) && arrow.size.width >= px(32.),
        "{arrow:?}"
    );
    assert!(
        arrow.left() >= px(0.) && arrow.right() <= text.left() + px(0.5),
        "{arrow:?} {text:?}"
    );
    cx.simulate_click(arrow.center(), gpui::Modifiers::none());
    draw(cx, &ws, (360., 780.));
    assert!(folded(cx), "a tap on the arrow folds");
    caret_on(cx, last);
    let arrow = cx
        .debug_bounds("fold-arrow")
        .expect("a folded heading keeps its arrow");
    cx.simulate_click(arrow.center(), gpui::Modifiers::none());
    draw(cx, &ws, (360., 780.));
    assert!(!folded(cx), "and opens by touch");
    caret_on(cx, last);
    assert!(
        cx.debug_bounds("fold-arrow").is_none(),
        "nothing under it, no arrow"
    );

    // a long press and a drag that start on the arrow are not presses of it
    caret_on(cx, head);
    let at = cx.debug_bounds("fold-arrow").expect("the arrow").center();
    phone_touch(cx, 3, gpui::TouchPhase::Started, at);
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(600));
    cx.run_until_parked();
    phone_touch(cx, 3, gpui::TouchPhase::Ended, at);
    draw(cx, &ws, (360., 780.));
    assert!(!folded(cx), "a long press does not fold");
    let moved = point(at.x, at.y + px(80.));
    phone_touch(cx, 4, gpui::TouchPhase::Started, at);
    phone_touch(cx, 4, gpui::TouchPhase::Moved, moved);
    phone_touch(cx, 4, gpui::TouchPhase::Ended, moved);
    draw(cx, &ws, (360., 780.));
    assert!(!folded(cx), "a drag does not fold");

    // with a hover, as a mouse on a tablet leaves, the block handle shares the narrow gutter: the
    // arrow is over it, and a tap there folds without opening the block menu
    caret_on(cx, head);
    ws.update(cx, |w, cx| {
        let ed = w.editor.clone().expect("the note is open");
        ed.update(cx, |e, cx| {
            e.hover = Some(head);
            e.typing = false;
            cx.notify();
        });
    });
    draw(cx, &ws, (360., 780.));
    let handle = cx.debug_bounds("block-handle").expect("the handle");
    let at = cx.debug_bounds("fold-arrow").expect("the arrow").center();
    assert!(handle.contains(&at), "they overlap: {handle:?} {at:?}");
    cx.simulate_click(at, gpui::Modifiers::none());
    draw(cx, &ws, (360., 780.));
    assert!(folded(cx), "the tap folds");
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note is open").read(cx);
        assert!(e.menu.is_none(), "and opens no block menu");
    });
}

/// 24 Dec, on the phone: Undo sat past the right edge, behind the move keys, and was not found.
/// It is pinned, and on a narrow bar the keys draw narrower so that Link is still whole.
#[gpui::test]
fn the_phone_keyboard_bar_pins_undo_and_keeps_link_whole(cx: &mut TestAppContext) {
    use delu_doc::editor::core::{Pos, Selection};
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    crate::delu_mobile::set_keyboard(300.);
    let (ws, cx) = open_with_text(cx, "# Parking\n\nhello\n");
    let body = block_with_text(&ws, cx, "hello");
    ws.update_in(cx, |w, window, cx| {
        let ed = w.editor.clone().expect("the note is open");
        ed.update(cx, |e, cx| {
            window.focus(&e.focus, cx);
            e.core.sel = Selection::caret(Pos::new(body, 5));
            cx.notify();
        });
    });
    for width in [360., 390., 412.] {
        draw(cx, &ws, (width, 780.));
        draw(cx, &ws, (width, 780.));
        let row = cx.debug_bounds("tb-scroll").expect("the scrolling keys");
        let link = cx.debug_bounds("tb-link").expect("Link");
        let undo = cx.debug_bounds("tb-undo").expect("Undo");
        let hide = cx.debug_bounds("tb-hide").expect("Hide keyboard");
        assert!(
            link.left() >= row.left() && link.right() <= row.right(),
            "{width}: {link:?}"
        );
        // the edge fade lies over the last 24 of the row: not over Link's drawing
        assert!(
            link.center().x + px(12.) <= row.right() - px(24.),
            "{width}: {link:?} {row:?}"
        );
        if width < 380. {
            assert!(
                link.right() <= row.right() - px(23.5),
                "{width}: {link:?} {row:?}"
            );
        }
        assert!(
            undo.left() >= row.right(),
            "{width}: Undo is pinned: {undo:?} {row:?}"
        );
        assert!(undo.right() <= hide.left(), "{width}: {undo:?} {hide:?}");
    }
    cx.simulate_input("x");
    draw(cx, &ws, (412., 780.));
    assert_eq!(body_text(&ws, cx, body), "hellox");
    let undo = cx.debug_bounds("tb-undo").expect("Undo");
    cx.simulate_click(undo.center(), gpui::Modifiers::none());
    draw(cx, &ws, (412., 780.));
    assert_eq!(body_text(&ws, cx, body), "hello");
    crate::delu_mobile::set_keyboard(0.);
}

/// The title is typed in like the text under it, so the bar over the keyboard is there too, and
/// its Undo takes back what was typed in the title.
#[gpui::test]
fn phone_the_title_has_the_bar_over_the_keyboard(cx: &mut TestAppContext) {
    use crate::editor::core::{Pos, Selection, TITLE};
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_text(cx, "# Parking\n\nA line under the title.\n");
    draw(cx, &ws, (390., 844.));
    let title = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| body_text(ws, cx, TITLE);
    let before = title(&ws, cx);
    ws.update_in(cx, |w, window, cx| {
        let ed = w.editor.clone().expect("the note is open");
        ed.update(cx, |e, cx| {
            e.core.sel = Selection::caret(Pos::new(TITLE, 0));
            window.focus(&e.focus, cx);
            cx.notify();
        });
    });
    crate::delu_mobile::set_keyboard(320.);
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    assert!(
        cx.debug_bounds("kb-toolbar").is_some(),
        "the bar is there with the caret in the title"
    );
    cx.simulate_input("New ");
    cx.run_until_parked();
    assert_ne!(title(&ws, cx), before, "the title was typed in");
    draw(cx, &ws, (390., 844.));
    let undo = cx.debug_bounds("tb-undo").expect("with Undo").center();
    cx.simulate_click(undo, gpui::Modifiers::none());
    cx.run_until_parked();
    assert_eq!(title(&ws, cx), before, "Undo takes the title's typing back");
    crate::delu_mobile::set_keyboard(0.);
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// The bar over the keyboard follows the field being typed in: in a reply it is undo, redo and
/// Done, its keys act on the reply and never on the note behind it, and Done sends nothing.
#[gpui::test]
fn phone_a_reply_has_its_bar_and_the_keys_act_on_the_reply(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_text(
        cx,
        "# Parking\n\nEveryone always loves this idea and nobody disagrees with it at all.\n",
    );
    draw(cx, &ws, (390., 844.));
    let card = super::a_card(&ws, cx);
    ready_remote(&ws, cx);
    let mock = super::ai::fake_bridge(&ws, cx);
    ws.update(cx, |w, _| w.reader.window_active = true);
    // the note has a step of its own to take back
    ws.update_in(cx, |w, window, cx| {
        let ed = w.editor.clone().expect("the note is open");
        let focus = ed.read(cx).focus.clone();
        window.focus(&focus, cx);
    });
    draw(cx, &ws, (390., 844.));
    cx.simulate_input("Truly. ");
    cx.run_until_parked();
    let (block, _) = text_block(&ws, cx);
    let note = body_text(&ws, cx, block);
    crate::delu_mobile::set_keyboard(320.);
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(500)));
    ws.update_in(cx, |w, window, cx| w.reader_begin_reply(&card, window, cx));
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    let bar = cx.debug_bounds("kb-toolbar").expect("a reply has the bar");
    assert!(cx.debug_bounds("tb-done").is_some(), "with Done");
    assert!(cx.debug_bounds("tb-check").is_none(), "and no note keys");
    assert!(cx.debug_bounds("tb-link").is_none(), "nor any format");
    let sheet = cx.debug_bounds("touch-sheet").expect("the reply's sheet");
    assert!(
        sheet.bottom() <= bar.top() + px(1.),
        "the sheet stands on the bar: {sheet:?} {bar:?}"
    );
    // and its shadow does not fall on it: the bar is painted after the sheet
    let done = cx.debug_bounds("tb-done").expect("with Done");
    let painted = cx.update(|window, cx| {
        window.debug_record_paint();
        window.draw(cx).clear(cx);
        window.debug_paint_records().to_vec()
    });
    let at = |b: gpui::Bounds<gpui::Pixels>| painted.iter().position(|r| r.bounds == b);
    assert!(
        at(sheet).is_some() && at(done) > at(sheet),
        "Done {:?} is painted after the sheet {:?}",
        at(done),
        at(sheet)
    );
    cx.simulate_input("seats matter");
    cx.run_until_parked();
    let reply = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| {
        ws.read_with(cx, |w, cx| w.reader.reply_field.read(cx).text.to_string())
    };
    let press = |cx: &mut VisualTestContext, ws: &Entity<Workspace>, key: &'static str| {
        draw(cx, ws, (390., 844.));
        let at = cx.debug_bounds(key).expect("the key").center();
        cx.simulate_click(at, gpui::Modifiers::none());
        cx.run_until_parked();
    };
    press(cx, &ws, "tb-undo");
    assert_eq!(reply(&ws, cx), "", "undo takes back the reply's typing");
    // with nothing left in the reply, the key still never reaches the note
    press(cx, &ws, "tb-undo");
    assert_eq!(body_text(&ws, cx, block), note, "the note is as it was");
    press(cx, &ws, "tb-redo");
    assert_eq!(reply(&ws, cx), "seats matter", "redo puts it again");
    press(cx, &ws, "tb-done");
    draw(cx, &ws, (390., 844.));
    ws.read_with(cx, |w, _| {
        assert!(w.reader.replying.is_none(), "Done leaves the reply");
        assert_eq!(
            w.reader.drafts.get(&card).map(String::as_str),
            Some("seats matter"),
            "its words wait as the draft"
        );
    });
    assert_eq!(mock.calls(), 0, "Done sends nothing");
    assert_eq!(body_text(&ws, cx, block), note);
    assert!(cx.debug_bounds("kb-toolbar").is_none(), "the bar goes");
    crate::design::motion::freeze(None);
    crate::delu_mobile::set_keyboard(0.);
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// Your own margin note has the same short bar; Done saves it, as the card's Done does.
#[gpui::test]
fn phone_own_note_bar_undoes_the_field_and_done_saves(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_text(cx, "# N\n\none two three four five six\n");
    draw(cx, &ws, (390., 844.));
    let (block, _) = text_block(&ws, cx);
    select_text(&ws, cx, block, 4, 7);
    let note = body_text(&ws, cx, block);
    crate::delu_mobile::set_keyboard(320.);
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(500)));
    ws.update_in(cx, |w, window, cx| w.reader_margin_note(window, cx));
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    assert!(cx.debug_bounds("tb-done").is_some(), "the short bar");
    assert!(cx.debug_bounds("tb-check").is_none(), "no note keys");
    cx.simulate_input("my margin words");
    cx.run_until_parked();
    let field = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| {
        ws.read_with(cx, |w, cx| w.reader.note_field.read(cx).text.to_string())
    };
    let press = |cx: &mut VisualTestContext, ws: &Entity<Workspace>, key: &'static str| {
        draw(cx, ws, (390., 844.));
        let at = cx.debug_bounds(key).expect("the key").center();
        cx.simulate_click(at, gpui::Modifiers::none());
        cx.run_until_parked();
    };
    press(cx, &ws, "tb-undo");
    assert_eq!(field(&ws, cx), "");
    press(cx, &ws, "tb-redo");
    assert_eq!(field(&ws, cx), "my margin words");
    press(cx, &ws, "tb-done");
    draw(cx, &ws, (390., 844.));
    ws.read_with(cx, |w, _| {
        assert!(w.reader.editing.is_none(), "Done leaves the field");
        assert!(
            w.reader
                .cards
                .iter()
                .any(|c| c.is_own() && !c.is_draft() && c.body == "my margin words"),
            "and saves the note"
        );
    });
    assert_eq!(
        body_text(&ws, cx, block),
        note,
        "the note's words are untouched"
    );
    crate::design::motion::freeze(None);
    crate::delu_mobile::set_keyboard(0.);
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// Only the note, your own note and a reply keep a bar: search's field has none.
#[gpui::test]
fn phone_search_field_has_no_writing_bar(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_text(cx, "# N\n\none two three\n");
    draw(cx, &ws, (390., 844.));
    crate::delu_mobile::set_keyboard(320.);
    ws.update_in(cx, |w, window, cx| w.open_search(window, cx));
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    assert!(cx.debug_bounds("kb-toolbar").is_none());
    crate::delu_mobile::set_keyboard(0.);
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// A finger never hovers, so a folder card's "+" is unseen on a phone, and takes no tap. The "…" is
/// drawn there, and opens the card's menu. A tap anywhere else on the card opens the folder.
#[gpui::test]
fn a_tap_on_a_folder_card_opens_the_folder_or_its_menu(cx: &mut TestAppContext) {
    const PHONE: (f32, f32) = (412., 915.);
    let _held = super::Held::new().touch_app(cx);
    let files = [
        ("Parking".to_owned(), "# Parking\n".to_owned()),
        ("Essays/Drafts/One".to_owned(), "# One\n".to_owned()),
    ];
    let (ws, cx) = open_files(cx, &files);
    let (essays, drafts) = ws.read_with(cx, |w, _| {
        let folder = |title: &str| {
            w.entries
                .iter()
                .find(|e| e.meta.folder.is_some() && e.title == title)
                .map(|e| e.id.clone())
                .expect("the folder's row")
        };
        (folder("Essays"), folder("Drafts"))
    });
    let notes = ws.read_with(cx, |w, _| w.entries.iter().count());
    let on_essays = |cx: &mut VisualTestContext| {
        ws.update_in(cx, |w, window, cx| {
            w.open_folder(&w.store.key(&essays), window, cx);
        });
        draw(cx, &ws, PHONE);
    };
    on_essays(cx);
    let card = ws
        .read_with(cx, |w, _| {
            w.folder_page.folders.slots.borrow().get(&drafts).copied()
        })
        .expect("the Drafts card is laid out");
    // where a finger finds the "…" now, for a card sinks a little under a tap: 48 round its middle
    let more = |cx: &mut VisualTestContext| {
        let more = ws.read_with(cx, |w, _| {
            let slot = format!("page-fmore-{drafts}");
            w.more_bounds.borrow().get(&slot).copied()
        });
        gpui::Bounds::centered_at(
            more.expect("the card's …").center(),
            gpui::size(px(48.), px(48.)),
        )
    };
    let mut menus = 0;
    // every 20 px over the card: finer than the smallest button on it
    let steps = |len: gpui::Pixels| {
        (0..)
            .map(|i| 10. + 20. * i as f32)
            .take_while(move |v| px(*v) < len)
    };
    for dy in steps(card.size.height) {
        for dx in steps(card.size.width) {
            on_essays(cx);
            let at = card.origin + point(px(dx), px(dy));
            let menu = more(cx).contains(&at);
            cx.simulate_click(at, gpui::Modifiers::none());
            cx.run_until_parked();
            ws.update(cx, |w, _| {
                assert_eq!(
                    w.entries.iter().count(),
                    notes,
                    "a note was made at {dx},{dy}"
                );
                assert_eq!(w.row_menu.take().is_some(), menu, "a menu at {dx},{dy}");
                assert_eq!(
                    w.folder_current.as_ref(),
                    Some(if menu { &essays } else { &drafts }),
                    "the folder at {dx},{dy}"
                );
            });
            menus += usize::from(menu);
        }
    }
    assert!(menus > 0, "the … was pressed");
}
