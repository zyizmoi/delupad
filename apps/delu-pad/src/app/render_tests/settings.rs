//! Settings entry, pages, appearance, fades and hit-testing.
//!
//! Tests moved verbatim from `app::render_tests`; library data is temporary.

use super::{
    SIZES, consent_open, draw, editor_focused, long_note, note_place, open_files,
    open_in_subfolder, open_with_note, open_with_text, ready_remote, set_note_place,
};
use crate::app::{View, Workspace};
use crate::delu_graph::ui::Mode;
use crate::settings::Page;
use gpui::{Entity, TestAppContext, VisualTestContext, point, px};

/// Draw until the workspace shows `view`, bounded. A surface's close is a Back deferred to after
/// the event (navigation spec 9.2 and 9.3), so one frame is not a guarantee on a loaded machine
/// (QA 56 follow-up: the Graph close was still one step behind under CI load).
pub(super) fn draw_until_view(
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
            .or_else(|| {
                // Phone: the page's leading control goes to the list first; the
                // one exit (Back to note) lives on the list's bar.
                let back = cx
                    .debug_bounds("settings-back")
                    .unwrap_or_else(|| panic!("phone page back at {at}"));
                cx.simulate_click(back.center(), gpui::Modifiers::none());
                draw(cx, &ws, (w, h));
                cx.debug_bounds("settings-close")
            })
            .unwrap_or_else(|| panic!("the exit at {at}"));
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
        w.open_settings(Page::General, cx);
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

/// F07 (desktop audit): at 900 wide (the Linux floating size) Settings has no section rail;
/// the bar's toggle is the way to the sections, and it must be there and open the list.
#[gpui::test]
fn settings_sections_are_reachable_at_900_wide(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    ws.update(cx, |w, cx| {
        w.open_settings(Page::General, cx);
    });
    draw(cx, &ws, (900., 700.));
    assert!(
        cx.debug_bounds("settings-page-General").is_some(),
        "the General page drew at 900"
    );
    let b = cx
        .debug_bounds("sidebar-toggle")
        .expect("the sections toggle at 900");
    cx.simulate_click(b.center(), gpui::Modifiers::none());
    draw(cx, &ws, (900., 700.));
    assert!(
        cx.update(|_, cx| crate::delu_settings::pages_popup_open(cx)),
        "the toggle opens the section list at 900"
    );
}

/// F12 (desktop audit): the global shortcut rows show on every platform, and where the
/// system cannot register the key (Wayland) the reason stands under its row in one line.
#[gpui::test]
fn the_global_shortcut_row_carries_its_failure_reason(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    ws.update(cx, |w, cx| {
        w.open_settings(Page::Shortcuts, cx);
        w.shortcut_error = Some((
            "global".to_owned(),
            "Global shortcuts are not supported on this platform yet".to_owned(),
        ));
        cx.notify();
    });
    draw(cx, &ws, (1200., 900.));
    assert!(
        cx.debug_bounds("shortcut-error-global").is_some(),
        "the reason stands under the Quick note row"
    );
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

/// The Trash's and the Graph's close, and a folder page's Back, are on screen on a phone too, not
/// pushed past the right edge by the controls that keep their place.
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
        ("folder", "phone-back"),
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

/// QA3: at 390 the Shortcuts title wrapped as "Shortcut s" beside its search box. The
/// title stays whole on one line; the search field beside it shrinks instead.
#[gpui::test]
fn phone_shortcuts_title_stays_on_one_line(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (390., 844.));
    ws.update(cx, |w, cx| w.open_settings(Page::Shortcuts, cx));
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    let title = cx
        .debug_bounds("settings-title")
        .expect("the Shortcuts title");
    assert!(
        title.size.height <= px(32.),
        "one line, not wrapped mid-word: {title:?}"
    );
    assert!(
        title.size.width >= px(120.),
        "the whole word at 28px: {title:?}"
    );
    assert!(
        title.right() <= px(390.),
        "the title stays inside the phone width: {title:?}"
    );
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// At a large system text size on a narrow phone, a shortcut's name keeps room for its words
/// and the search field for its own: each takes a line of its own rather than being cut, and
/// starts at the left edge of what it dropped under.
#[gpui::test]
fn shortcut_names_and_search_keep_their_words_at_large_text(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_note(cx);
    crate::themes::set_system_text_scale(1.3);
    for width in [320., 360.] {
        draw(cx, &ws, (width, 844.));
        ws.update(cx, |w, cx| w.open_settings(Page::Shortcuts, cx));
        draw(cx, &ws, (width, 844.));
        draw(cx, &ws, (width, 844.));
        let name = cx.debug_bounds("shortcut-name").expect("a command's name");
        // 60 at the text's size: the longest word of a command's name
        assert!(name.size.width >= px(78.), "{width}: {name:?}");
        let search = cx.debug_bounds("shortcuts-search-box").expect("the search");
        assert!(search.size.width >= px(170.), "{width}: {search:?}");
        let title = cx.debug_bounds("settings-title").expect("the title");
        assert!(search.top() >= title.bottom(), "{width}: {search:?}");
        assert_eq!(search.left(), title.left(), "{width}: {search:?}");
        // at 360 a row with no key set can still hold its field beside the name
        let keys = cx.debug_bounds("shortcut-keys").expect("a command's keys");
        let dropped = keys.top() >= name.bottom();
        assert!(dropped || width >= 360., "{keys:?} under {name:?}");
        // the hidden bin takes its own place: the keys themselves start under the name
        if dropped {
            assert_eq!(keys.left(), name.left(), "{keys:?} under {name:?}");
        }
    }
    crate::themes::set_system_text_scale(1.0);
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// A stacked choice beside two miniature pages asks for the whole row: it gives way to them.
#[gpui::test]
fn sample_pages_and_their_choice_stay_in_the_row_at_large_text(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_note(cx);
    crate::themes::set_system_text_scale(1.3);
    for width in [320., 360.] {
        ws.update(cx, |w, cx| w.open_settings(Page::Appearance, cx));
        draw(cx, &ws, (width, 844.));
        draw(cx, &ws, (width, 844.));
        let row = cx.debug_bounds("settings-group").expect("a group of rows");
        for name in ["dark-style", "paper-mode"] {
            let choice = cx.debug_bounds(name).expect("the choice");
            assert!(
                choice.right() <= row.right() + px(0.5),
                "{width}: {name} {choice:?} in {row:?}"
            );
        }
    }
    crate::themes::set_system_text_scale(1.0);
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// PO: the title stands on the same left edge as the rows below it.
#[gpui::test]
fn the_page_title_lines_up_with_its_rows(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    for size in [(1440., 900.), (390., 844.)] {
        for page in [Page::General, Page::Sync, Page::About] {
            ws.update(cx, |w, cx| w.open_settings(page, cx));
            draw(cx, &ws, size);
            draw(cx, &ws, size);
            let title = cx.debug_bounds("settings-title-text").expect("the title");
            let group = cx.debug_bounds("settings-group").expect("a group of rows");
            assert_eq!(title.left(), group.left(), "{page:?} at {size:?}");
        }
    }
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
        Page::Appearance,
        Page::Sync,
        Page::Shortcuts,
        Page::About,
        #[cfg(feature = "voice")]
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
/// F14: the sync row uses the same settings row geometry as its neighbours, so its title starts
/// on the same left edge (264 vs 248 before the fix).
#[gpui::test]
fn settings_sync_rows_start_at_the_column_edge(cx: &mut TestAppContext) {
    crate::delu_sync::gate::set_for_test(Some(false));
    let (ws, cx) = open_with_note(cx);
    ws.update(cx, |w, cx| w.open_settings(Page::General, cx));
    draw(cx, &ws, (1440., 900.));
    let neighbour = cx
        .debug_bounds("settings-row-title")
        .expect("a normal settings row title is drawn");
    ws.update(cx, |w, cx| w.open_settings(Page::Sync, cx));
    draw(cx, &ws, (1440., 900.));
    crate::delu_sync::gate::set_for_test(None);
    let sync = cx
        .debug_bounds("sync-row-title")
        .expect("the sync row title is drawn");
    assert!(
        (sync.left() - neighbour.left()).abs() <= px(0.5),
        "the sync row is indented: {sync:?} beside {neighbour:?}"
    );
}

/// M1: while the gate holds (beta builds, and Delu Sync on the web), the Sync page draws
/// greyed Coming soon rows and no live sync control: no enabled switches, and none of
/// the Delu Sync buttons the live group always draws. The gate is forced, so this runs
/// under both feature sets.
#[gpui::test]
fn gated_sync_rows_are_coming_soon_with_no_live_control(cx: &mut TestAppContext) {
    crate::delu_sync::gate::set_for_test(Some(true));
    let (ws, cx) = open_with_note(cx);
    for (page, coming) in [(Page::General, 0), (Page::Sync, 2)] {
        ws.update(cx, |w, cx| w.open_settings(page, cx));
        draw(cx, &ws, (1440., 900.));
        let badges = cx.update(|window, _| {
            window
                .debug_bounds_all()
                .iter()
                .filter(|(name, _)| name == "sync-coming-soon")
                .count()
        });
        assert_eq!(
            badges, coming,
            "{page:?}: Delu Sync and git sync, both on Sync"
        );
        for selector in [
            "sync-enabled",
            "delu-sync-enabled",
            "delu-turn-on",
            "delu-join-open",
            "delu-advanced",
        ] {
            assert!(
                cx.debug_bounds(selector).is_none(),
                "{page:?}: {selector} must not be drawn while sync is gated"
            );
        }
    }
    crate::delu_sync::gate::set_for_test(None);
}

/// N7: Appearance is 460 + rest at 1440; the framed sample is to the right of the rows, with its
/// caption, and fully in view. Before the fix it sits below the groups in the 620 column.
#[gpui::test]
fn appearance_preview_sits_beside_the_rows(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    ws.update(cx, |w, cx| w.open_settings(Page::Appearance, cx));
    draw(cx, &ws, (1440., 900.));
    let column = cx
        .debug_bounds("settings-column")
        .expect("Appearance draws its content column");
    assert!(
        f32::from(column.size.width) > 620.5,
        "Appearance is still capped at the one-list measure: {column:?}"
    );
    let group = cx
        .debug_bounds("settings-group")
        .expect("the Document group is drawn");
    let preview = cx
        .debug_bounds("settings-preview-page")
        .expect("the sample page is drawn");
    assert!(
        preview.left() > group.right(),
        "the sample sits below the rows instead of beside them: {preview:?} after {group:?}"
    );
    assert!(
        preview.bottom() <= px(900.5),
        "the sample is cut off at the bottom of the window: {preview:?}"
    );
    assert!(
        cx.debug_bounds("settings-preview-caption").is_none(),
        "no caption under the sample (PO-FINDINGS 5): the controls beside it say the same"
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

    // an inner page's address, as Back and Forward reach it. The Editor
    // address is the retired page's: it lands on General now (slice 10).
    ws.update(cx, |w, cx| {
        w.web_apply_settings_hash("#/settings/editor", cx)
    });
    draw(cx, &ws, (390., 844.));
    assert!(
        cx.debug_bounds("settings-phone-list").is_none(),
        "a page, not the list"
    );
    assert!(
        cx.debug_bounds("settings-page-General").is_some(),
        "the page the address names is drawn"
    );
    assert_eq!(
        ws.read_with(cx, |w, _| w.settings_page),
        Page::General,
        "the retired Editor address opens General"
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

/// PO point 2: the status line's Review and Replace key are the page's one button face too.
#[gpui::test]
fn the_status_line_buttons_are_the_add_key_button(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    use crate::delu_settings::{KeyCheck, Provider};
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1360., 900.));
    ready_remote(&ws, cx);
    ws.update(cx, |w, cx| {
        w.open_settings(crate::settings::Page::Reader, cx)
    });
    let height = |cx: &mut VisualTestContext, id: &'static str| {
        draw(cx, &ws, (1360., 900.));
        cx.debug_bounds(id)
            .unwrap_or_else(|| panic!("{id}"))
            .size
            .height
    };
    assert_eq!(height(cx, "reader-status-review"), gpui::px(30.));
    cx.update(|_, app| {
        crate::delu_settings::seed_test_key_check(app, Provider::Anthropic, KeyCheck::Refused);
    });
    ws.update(cx, |_, cx| cx.notify());
    assert_eq!(height(cx, "reader-status-replace"), gpui::px(30.));
}

#[gpui::test]
fn the_settings_cadence_reads_held_and_offers_review(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1360., 900.));
    ready_remote(&ws, cx);
    ws.update(cx, |w, cx| {
        w.open_settings(crate::settings::Page::Reader, cx)
    });
    for s in SIZES {
        draw(cx, &ws, s);
        assert!(
            cx.debug_bounds("reader-status-review").is_some(),
            "{s:?}: the hold line is drawn"
        );
        // While held, the lock sits on the saved cadence segment (the default
        // here: After each paragraph), not on "Only when I ask".
        let lock = cx.debug_bounds("cadence-lock").expect("the lock is drawn");
        let saved = cx
            .debug_bounds("reader-cadence-paragraph")
            .expect("the saved segment is drawn");
        let ask = cx
            .debug_bounds("reader-cadence-ask")
            .expect("the OnAsk segment is drawn");
        let inside = |b: gpui::Bounds<gpui::Pixels>| {
            lock.center().x >= b.origin.x
                && lock.center().x <= b.origin.x + b.size.width
                && lock.center().y >= b.origin.y
                && lock.center().y <= b.origin.y + b.size.height
        };
        assert!(inside(saved), "{s:?}: the lock is on the saved segment");
        assert!(!inside(ask), "{s:?}: the lock is not on Only when I ask");
    }
}

/// One state of the Delu AI page at 320, in one look: after `setup`, every
/// element the page paints (each debug selector, in paint order) must lie
/// inside the page column. The test platform's fallback text is wider than
/// the app's fonts, so this is the stricter case; a text that cannot wrap
/// runs past the column even there.
fn ai_page_fits_320(
    cx: &mut TestAppContext,
    look: &str,
    setup: &dyn Fn(&Entity<Workspace>, &mut VisualTestContext),
) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (320., 844.));
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.appearance = look.into(), cx);
        w.open_settings(crate::settings::Page::Reader, cx);
    });
    draw(cx, &ws, (320., 844.));
    setup(&ws, cx);
    for _ in 0..2 {
        draw(cx, &ws, (320., 844.));
    }
    let column = cx
        .debug_bounds("reader-column")
        .unwrap_or_else(|| panic!("{look}: the AI page column is drawn"));
    let records = cx.update(|window, _| window.debug_bounds_all().to_vec());
    let start = records
        .iter()
        .position(|(s, _)| s == "reader-page")
        .unwrap_or_else(|| panic!("{look}: the AI page is painted"));
    for (selector, b) in &records[start + 1..] {
        assert!(
            b.left() >= column.left() - px(0.5) && b.right() <= column.right() + px(0.5),
            "{look}: {selector} at {b:?} runs past the column {column:?}"
        );
    }
}

/// The page approves picture 1: nothing connected.
#[gpui::test]
fn the_delu_ai_page_fits_320_nothing_connected(cx: &mut TestAppContext) {
    for look in ["light", "dark"] {
        ai_page_fits_320(cx, look, &|_, _| {});
    }
}

/// Picture 2: a provider connected and in use.
#[gpui::test]
fn the_delu_ai_page_fits_320_connected(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    use crate::delu_settings::{KeyCheck, Provider};
    for look in ["light", "dark"] {
        ai_page_fits_320(cx, look, &|ws, cx| {
            ready_remote(ws, cx);
            ws.update(cx, |w, cx| w.set_pref(|p| p.reader.consent_once = true, cx));
            cx.update(|_, app| {
                crate::delu_settings::seed_test_key_check(
                    app,
                    Provider::Anthropic,
                    KeyCheck::Works("claude-sonnet-5-5".into()),
                )
            });
        });
    }
}

/// Picture 3: the OpenAI row open before it has a key.
#[gpui::test]
fn the_delu_ai_page_fits_320_row_open_no_key(cx: &mut TestAppContext) {
    use crate::delu_settings::{Provider, ReaderUi};
    for look in ["light", "dark"] {
        ai_page_fits_320(cx, look, &|_, cx| {
            cx.update(|_, app| {
                let ui = app.global_mut::<ReaderUi>();
                ui.viewed = Some(Provider::OpenAi);
                ui.editing = true;
                ui.key_provider = Some(Provider::OpenAi);
            });
        });
    }
}

/// Picture 4: a refused key, its row open.
#[gpui::test]
fn the_delu_ai_page_fits_320_key_refused(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000"]);
    use crate::delu_settings::{KeyCheck, Provider, ReaderUi};
    for look in ["light", "dark"] {
        ai_page_fits_320(cx, look, &|_, cx| {
            cx.update(|_, app| {
                crate::delu_settings::save_test_key(app, Provider::OpenAi, "sk-test-000000000");
                crate::delu_settings::seed_test_key_check(app, Provider::OpenAi, KeyCheck::Refused);
                let ui = app.global_mut::<ReaderUi>();
                ui.viewed = Some(Provider::OpenAi);
            });
        });
    }
}

/// Picture 5: a key and a remote provider, the permission not given.
#[gpui::test]
fn the_delu_ai_page_fits_320_permission_missing(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    for look in ["light", "dark"] {
        ai_page_fits_320(cx, look, &|ws, cx| ready_remote(ws, cx));
    }
}

/// Picture 6: More open.
#[gpui::test]
fn the_delu_ai_page_fits_320_more_open(cx: &mut TestAppContext) {
    for look in ["light", "dark"] {
        ai_page_fits_320(cx, look, &|_, cx| {
            cx.update(|_, app| crate::delu_settings::set_reader_advanced_open(app, true));
        });
    }
}

/// Picture 7: the remove-key confirmation.
#[gpui::test]
fn the_delu_ai_page_fits_320_remove_sheet(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    use crate::delu_settings::{Provider, ReaderUi};
    for look in ["light", "dark"] {
        ai_page_fits_320(cx, look, &|ws, cx| {
            ready_remote(ws, cx);
            ws.update(cx, |w, cx| w.set_pref(|p| p.reader.consent_once = true, cx));
            cx.update(|_, app| {
                let ui = app.global_mut::<ReaderUi>();
                ui.viewed = Some(Provider::Anthropic);
                ui.removing = true;
            });
        });
    }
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

// ---- a control must hit where it is painted (QA 54)

/// After a width change the Settings page must still answer a click at the painted center of a
/// control.
#[gpui::test]
fn a_settings_control_hits_where_it_is_painted_after_a_resize(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["g-test-1"]);
    let (ws, cx) = open_with_text(cx, &long_note());
    draw(cx, &ws, (390., 844.));
    ws.update(cx, |w, cx| {
        w.open_settings(crate::settings::Page::Reader, cx)
    });
    for _ in 0..2 {
        draw(cx, &ws, (390., 844.));
    }
    super::ai_page::connect(&ws, cx);
    for _ in 0..3 {
        draw(cx, &ws, (1440., 1500.));
    }
    let b = cx
        .debug_bounds("reader-cadence-five")
        .expect("the segment is drawn");
    cx.simulate_click(b.center(), gpui::Modifiers::none());
    draw(cx, &ws, (1440., 1500.));
    let cadence = crate::settings::prefs().reader.cadence;
    assert_eq!(
        cadence,
        crate::delu_settings::Cadence::FiveMinutes,
        "the click at the painted segment reached it"
    );
}

/// A model its provider withdrew says so on the row in use and in the model menu, which opens at
/// the models that are offered; a model offered again loses the mark.
#[gpui::test]
fn a_withdrawn_model_is_marked_on_the_row_and_in_the_menu(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    use crate::delu_settings::Provider;
    let (ws, cx) = open_with_text(cx, &long_note());
    draw(cx, &ws, (1440., 900.));
    super::ready_remote(&ws, cx);
    use_a_keyring(cx);
    // the first recommended model, so unmarked it would head the menu
    let model = "claude-haiku-5-5";
    ws.update(cx, |w, cx| {
        w.set_pref(
            |p| {
                p.reader.set_model_for(Provider::Anthropic, model);
                p.reader.stops = vec![delu_ai::Stop::new(
                    delu_ai::ProviderKind::Anthropic,
                    model.to_owned(),
                    String::new(),
                    delu_ai::StopReason::ModelGone,
                    u64::MAX,
                    crate::delu_reader::clock::now_ms(),
                )];
            },
            cx,
        );
        // the list is already read, so nothing here goes out to fetch one
        crate::delu_settings::seed_test_live_models(
            cx,
            Provider::Anthropic,
            &["claude-sonnet-5-5"],
        );
        w.open_settings(crate::settings::Page::Reader, cx)
    });
    for _ in 0..3 {
        draw(cx, &ws, (1440., 900.));
    }
    assert!(
        cx.debug_bounds("Connected \u{b7} Claude Haiku 5.5 \u{b7} No longer offered")
            .is_some(),
        "the row in use says so"
    );
    assert!(
        cx.debug_bounds("Claude Haiku 5.5 \u{b7} No longer offered")
            .is_some(),
        "and the model face"
    );
    let face = cx.debug_bounds("reader-model-face").expect("the face");
    cx.simulate_click(face.center(), gpui::Modifiers::none());
    // frames without a resize: a resize closes the menu
    let frames = |cx: &mut gpui::VisualTestContext| {
        for _ in 0..3 {
            ws.update(cx, |_, cx| cx.notify());
            cx.run_until_parked();
        }
    };
    frames(cx);
    let menu = cx.debug_bounds("reader-model-menu").expect("the menu");
    let mark = cx
        .debug_bounds("menu-desc-No longer offered")
        .expect("the row in the menu says so");
    assert!(
        menu.bottom() - mark.bottom() < gpui::px(24.),
        "it sits after the offered models: {mark:?} in {menu:?}"
    );
    ws.update(cx, |_, cx| {
        crate::delu_settings::seed_test_live_models(cx, Provider::Anthropic, &[model])
    });
    frames(cx);
    assert!(
        cx.debug_bounds("menu-desc-No longer offered").is_none()
            && cx
                .debug_bounds("Claude Haiku 5.5 \u{b7} No longer offered")
                .is_none(),
        "offered again, unmarked"
    );
}

/// The shared key check's answer shows once in the key field: Works has no
/// retry, a refusal does, and neither appears on the provider row.
#[gpui::test]
fn key_check_status_shows_in_the_field_with_retry_on_failure(cx: &mut TestAppContext) {
    use crate::delu_settings::{KeyCheck, Provider};
    let (ws, cx) = open_with_text(cx, &long_note());
    draw(cx, &ws, (1440., 900.));
    ws.update(cx, |w, cx| {
        w.open_settings(crate::settings::Page::Reader, cx)
    });
    draw(cx, &ws, (1440., 900.));
    draw(cx, &ws, (1440., 900.));
    draw(cx, &ws, (1440., 900.));
    // Pick OpenAI, then plant the check answers (the test transport fails fast,
    // so the answer under test is seeded, not awaited).
    let row = cx.debug_bounds("OpenAI").expect("the OpenAI row is drawn");
    cx.simulate_click(row.center(), gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    draw(cx, &ws, (1440., 900.));
    draw(cx, &ws, (1440., 900.));
    ws.update(cx, |_, cx| {
        crate::delu_settings::seed_test_key_check(
            cx,
            Provider::OpenAi,
            KeyCheck::Works("gpt-x".into()),
        );
    });
    draw(cx, &ws, (1440., 900.));
    draw(cx, &ws, (1440., 900.));
    assert!(
        cx.debug_bounds("reader-check-status").is_none(),
        "Works shows no line in the field: the row already reads Connected"
    );
    assert!(
        cx.debug_bounds("reader-check-retry").is_none(),
        "no retry after Works"
    );
    ws.update(cx, |_, cx| {
        crate::delu_settings::seed_test_key_check(cx, Provider::OpenAi, KeyCheck::Refused);
    });
    draw(cx, &ws, (1440., 900.));
    draw(cx, &ws, (1440., 900.));
    assert!(
        cx.debug_bounds("reader-check-status").is_some(),
        "the refusal shows in the field"
    );
    assert!(
        cx.debug_bounds("OpenAI refused this key.").is_some(),
        "the refusal names the provider on screen"
    );
    assert!(
        cx.debug_bounds("reader-check-retry").is_none(),
        "a refused key offers Replace, never Try again (that is for could-not-reach)"
    );
    // An unchecked key (the web's opaque refusal) also offers Try again,
    // beside a status that does not blame the connection.
    ws.update(cx, |_, cx| {
        crate::delu_settings::seed_test_key_check(cx, Provider::OpenAi, KeyCheck::Unchecked);
    });
    draw(cx, &ws, (1440., 900.));
    draw(cx, &ws, (1440., 900.));
    assert!(
        cx.debug_bounds("reader-check-status").is_some(),
        "an unchecked key shows its status in the field"
    );
    assert!(
        cx.debug_bounds("reader-check-retry").is_some(),
        "an unchecked key offers Try again"
    );
    assert!(
        cx.debug_bounds("Couldn't check it from the browser.")
            .is_some(),
        "an unchecked key says it could not be checked from the browser"
    );
    assert!(
        cx.debug_bounds("No internet.").is_none(),
        "an unchecked key never reads as no internet"
    );
}

/// A check's answer claims a save only where a key outlives the app: held in
/// memory, the line beside "Key kept until you quit" drops the claim.
#[gpui::test]
fn a_key_held_only_in_memory_is_never_called_saved(cx: &mut TestAppContext) {
    use crate::delu_settings::{KeyCheck, Provider};
    const AT: (f32, f32) = (1440., 900.);
    const LINES: [(KeyCheck, &str, &str); 3] = [
        (
            KeyCheck::NoNetwork,
            "No internet.",
            "No internet. The key is saved.",
        ),
        (
            KeyCheck::Unconfirmed,
            "Delupad could not confirm this key.",
            "Saved, but Delupad could not confirm this key.",
        ),
        (
            KeyCheck::Unchecked,
            "Couldn't check it from the browser.",
            "Saved. Couldn't check it from the browser.",
        ),
    ];
    let (ws, cx) = open_with_text(cx, &long_note());
    ws.update(cx, |w, cx| {
        w.open_settings(crate::settings::Page::Reader, cx)
    });
    draw(cx, &ws, AT);
    click_and_draw(cx, &ws, "OpenAI", AT);
    for saved_store in [false, true] {
        if saved_store {
            use_a_keyring(cx);
        }
        for (check, held, saved) in LINES {
            ws.update(cx, |_, cx| {
                crate::delu_settings::seed_test_key_check(cx, Provider::OpenAi, check);
                cx.notify();
            });
            draw(cx, &ws, AT);
            let (shown, hidden) = if saved_store {
                (saved, held)
            } else {
                (held, saved)
            };
            assert!(cx.debug_bounds(shown).is_some(), "{shown}");
            assert!(cx.debug_bounds(hidden).is_none(), "{hidden}");
        }
    }
}

/// More at 390: a line that wraps keeps the padding of its one-line
/// neighbours, so it never touches the hairline above it (owner review,
/// 16 Dec).
#[gpui::test]
fn a_wrapped_more_row_keeps_its_padding(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, &long_note());
    draw(cx, &ws, (390., 844.));
    ws.update(cx, |w, cx| {
        w.open_settings(crate::settings::Page::Reader, cx)
    });
    cx.update(|_, app| crate::delu_settings::set_reader_advanced_open(app, true));
    for _ in 0..2 {
        draw(cx, &ws, (390., 844.));
    }
    let row = cx
        .debug_bounds("reader-max-notes-row")
        .expect("the max-notes row is drawn");
    let line = cx
        .debug_bounds("reader-max-notes-text")
        .expect("its text is drawn");
    assert!(
        line.size.height > px(30.),
        "the line wraps at phone width: {line:?}"
    );
    assert!(
        line.top() - row.top() >= px(12.),
        "the wrapped line keeps the top padding of its neighbours: row {row:?}, line {line:?}"
    );
    assert!(
        row.bottom() - line.bottom() >= px(12.),
        "and the bottom padding: row {row:?}, line {line:?}"
    );
}

/// A phone's model menu draws at the touch size (44, the same as the other
/// controls), not a small field inside a large invisible target; a mouse
/// keeps the small field (owner review, 16 Dec).
#[gpui::test]
fn the_model_menu_draws_at_touch_size_on_a_phone(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    let (ws, cx) = open_with_text(cx, &long_note());
    draw(cx, &ws, (390., 844.));
    ws.update(cx, |w, cx| {
        w.open_settings(crate::settings::Page::Reader, cx)
    });
    ready_remote(&ws, cx);
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, true));
    for _ in 0..2 {
        draw(cx, &ws, (390., 844.));
    }
    let target = cx
        .debug_bounds("reader-model")
        .expect("the model menu is drawn");
    let face = cx
        .debug_bounds("reader-model-face")
        .expect("its face is drawn");
    assert!(
        target.size.height >= px(44.),
        "the touch target is 44: {target:?}"
    );
    assert_eq!(
        face.size.height,
        px(44.),
        "the face is drawn at 44: {face:?}"
    );
    // A mouse at a width that is not the phone shell: the small field stays.
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
    for _ in 0..2 {
        draw(cx, &ws, (1000., 800.));
    }
    let face = cx
        .debug_bounds("reader-model-face")
        .expect("its face is drawn");
    assert!(
        face.size.height < px(44.),
        "a mouse keeps the small field: {face:?}"
    );
}

/// A failed key is said once, with one face: under the name while its row is
/// closed, and in the field beside the key while it is open (owner review,
/// 16 Dec).
#[gpui::test]
fn a_refused_key_is_said_once(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000"]);
    use crate::delu_settings::{KeyCheck, Provider, ReaderUi};
    let (ws, cx) = open_with_text(cx, &long_note());
    use_a_keyring(cx);
    draw(cx, &ws, (1440., 900.));
    ws.update(cx, |w, cx| {
        w.open_settings(crate::settings::Page::Reader, cx)
    });
    draw(cx, &ws, (1440., 900.));
    cx.update(|_, app| {
        crate::delu_settings::save_test_key(app, Provider::OpenAi, "sk-test-000000000");
        crate::delu_settings::seed_test_key_check(app, Provider::OpenAi, KeyCheck::Refused);
        app.global_mut::<ReaderUi>().viewed = Some(Provider::OpenAi);
    });
    for _ in 0..2 {
        draw(cx, &ws, (1440., 900.));
    }
    assert!(
        cx.debug_bounds("Key refused").is_none(),
        "the open row leaves the refusal to the field"
    );
    assert!(
        cx.debug_bounds("OpenAI refused this key.").is_some(),
        "the field says it once"
    );
    ws.update(cx, |_, cx| cx.global_mut::<ReaderUi>().viewed = None);
    for _ in 0..2 {
        draw(cx, &ws, (1440., 900.));
    }
    assert!(
        cx.debug_bounds("Key refused").is_some(),
        "the closed row carries it"
    );
    assert!(
        cx.debug_bounds("OpenAI refused this key.").is_none(),
        "the closed row has no field line"
    );
}

/// F3 (addendum E): a saved key is never fully readable again — the rendered
/// settings page shows only its hint, and the full secret appears in none of
/// the page's observable text: not the face, not preferences (Debug or saved
/// JSON), not the accessibility tree.
#[gpui::test]
fn the_saved_secret_never_reaches_the_rendered_settings_page(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-ant-api03-fake-render-secret-7q7q"]);
    use crate::delu_settings::Provider;
    const SECRET: &str = "sk-ant-api03-fake-render-secret-7q7q";
    let (ws, cx) = open_with_text(cx, &long_note());
    draw(cx, &ws, (1440., 900.));
    ws.update(cx, |w, cx| {
        w.open_settings(crate::settings::Page::Reader, cx)
    });
    draw(cx, &ws, (1440., 900.));
    draw(cx, &ws, (1440., 900.));
    cx.update(|_, app| {
        crate::delu_settings::save_test_key(app, Provider::Anthropic, SECRET);
    });
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.reader.provider = Provider::Anthropic, cx)
    });
    for _ in 0..3 {
        draw(cx, &ws, (1440., 900.));
    }
    // The key face is drawn for the saved-key provider.
    assert!(
        cx.debug_bounds("reader-key").is_some(),
        "the saved-key face is drawn"
    );
    assert!(
        cx.debug_bounds(SECRET).is_none(),
        "the secret is not a rendered selector"
    );
    let prefs = crate::settings::prefs();
    let hint = prefs.reader.key_hint(Provider::Anthropic);
    assert_eq!(hint, Some("sk-ant-\u{2026}7q7q"), "only the hint is stored");
    let shown =
        crate::delu_settings::shown_key_text(true, hint).expect("a keyed provider shows its hint");
    assert!(
        !shown.contains(SECRET) && !shown.contains("fake-render-secret"),
        "the face shows the hint, never the secret: {shown}"
    );
    let dbg = format!("{:?}", prefs.reader);
    assert!(
        !dbg.contains(SECRET) && !dbg.contains("fake-render-secret"),
        "preferences Debug carries no secret"
    );
    let saved = serde_json::to_string(&prefs).expect("prefs serialize");
    assert!(
        !saved.contains(SECRET) && !saved.contains("fake-render-secret"),
        "saved preferences carry no secret"
    );
    if let Some(tree) = cx.update(|window, _| window.debug_a11y_tree_json()) {
        assert!(
            !tree.contains(SECRET) && !tree.contains("fake-render-secret"),
            "the rendered accessibility tree carries no secret"
        );
    }
}

/// B1: an unconfirmed check (the provider answered with an empty model list)
/// reads as "could not confirm" with Try again — never "Works" — and keeps
/// the wrong-service possibility on the OpenCode rows.
#[gpui::test]
fn an_unconfirmed_check_shows_could_not_confirm_with_the_wrong_service_hint(
    cx: &mut TestAppContext,
) {
    use crate::delu_settings::{KeyCheck, Provider};
    let (ws, cx) = open_with_text(cx, &long_note());
    draw(cx, &ws, (1440., 900.));
    ws.update(cx, |w, cx| {
        w.open_settings(crate::settings::Page::Reader, cx)
    });
    for _ in 0..3 {
        draw(cx, &ws, (1440., 900.));
    }
    // Pick OpenCode Zen (picking makes no call), then plant the answer.
    let row = cx
        .debug_bounds("OpenCode Zen")
        .expect("the OpenCode Zen row is drawn");
    cx.simulate_click(row.center(), gpui::Modifiers::none());
    for _ in 0..2 {
        draw(cx, &ws, (1440., 900.));
    }
    ws.update(cx, |_, cx| {
        crate::delu_settings::seed_test_key_check(cx, Provider::OpenCode, KeyCheck::Unconfirmed);
    });
    for _ in 0..2 {
        draw(cx, &ws, (1440., 900.));
    }
    assert!(
        cx.debug_bounds("reader-check-status").is_some(),
        "the unconfirmed status shows in the field"
    );
    assert!(
        cx.debug_bounds("reader-check-retry").is_some(),
        "an unconfirmed key offers Try again"
    );
    assert!(
        cx.debug_bounds("reader-wrong-service").is_some(),
        "the wrong-service possibility is offered for an unconfirmed key"
    );
    assert!(
        cx.debug_bounds("reader-wrong-service-switch").is_some(),
        "offered with the switch to the other OpenCode row"
    );
}

/// The Delu page's top line grows when the provider starts holding (the sentence with Review),
/// moving every control below it down. A click at the painted segment must still reach it.
#[gpui::test]
fn settings_controls_hit_where_they_are_painted_after_the_held_hint_grows(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    let (ws, cx) = open_with_text(cx, &long_note());
    draw(cx, &ws, (1440., 1500.));
    ws.update(cx, |w, cx| {
        w.open_settings(crate::settings::Page::Reader, cx)
    });
    for _ in 0..2 {
        draw(cx, &ws, (1440., 1500.));
    }
    ready_remote(&ws, cx);
    for _ in 0..2 {
        draw(cx, &ws, (1440., 1500.));
    }
    if consent_open(&ws, cx) {
        ws.update(cx, |w, cx| w.consent_dismiss(cx));
        draw(cx, &ws, (1440., 1500.));
    }
    let b = cx
        .debug_bounds("reader-cadence-five")
        .expect("the segment is drawn");
    assert!(
        cx.debug_bounds("reader-status-review").is_some(),
        "the page shows the hold line after the key is saved"
    );
    cx.simulate_click(b.center(), gpui::Modifiers::none());
    draw(cx, &ws, (1440., 1500.));
    assert!(
        consent_open(&ws, cx),
        "the click at the painted segment reached it (held: Review)"
    );
}

/// The picked segment sits inside its track by the track padding on every side (owner,
/// 14 Dec 2026: the Playful pill pressed against the track's right edge, no gap). For each
/// pick in the Motion row, the segment element (whose bounds are the pill's art) is
/// `seg_pad` from the track's top and bottom; the first segment is `seg_pad` from the left
/// edge and the last from the right. (The segments are as wide as their labels, per
/// DESIGN.md's Settings rows; only the inset is asserted.)
#[gpui::test]
fn selected_segment_sits_inside_the_track_by_the_inset(cx: &mut TestAppContext) {
    use crate::design::paper::{PaperPref, PowerSignals};
    crate::design::paper::set(PaperPref::Off, PowerSignals::NONE);
    let (ws, cx) = open_with_note(cx);
    ws.update(cx, |w, cx| w.open_settings(Page::Appearance, cx));
    draw(cx, &ws, (1280., 900.));
    let pad = crate::design::geo().seg_pad;
    let near = |a: f32, b: f32| (a - b).abs() <= 1.;
    let track = cx
        .debug_bounds("motion")
        .expect("the Motion segmented track is drawn");
    let sels = ["motion-0", "motion-1", "motion-2"];
    let segs: Vec<_> = sels
        .iter()
        .map(|s| cx.debug_bounds(s).expect("a Motion segment is drawn"))
        .collect();
    assert!(
        near(
            f32::from(segs[0].size.height),
            f32::from(track.size.height) - 2. * pad
        ),
        "the segment height leaves the padding top and bottom: {track:?} {segs:?}"
    );
    for (i, sel) in sels.iter().enumerate() {
        // The bounds are re-read each round: picking a segment can move the rows below
        // the picked one (its hint changes), so a bound from an earlier frame is stale.
        let target = cx.debug_bounds(sel).expect("a Motion segment is drawn");
        cx.simulate_click(target.center(), gpui::Modifiers::none());
        draw(cx, &ws, (1280., 900.));
        assert_eq!(
            crate::settings::prefs().motion,
            ["off", "low", ""][i],
            "the click at segment {i} picked it"
        );
        let track = cx
            .debug_bounds("motion")
            .expect("the Motion segmented track is drawn");
        let picked = cx.debug_bounds(sel).expect("the picked segment is drawn");
        let top = f32::from(picked.origin.y - track.origin.y);
        let bottom = f32::from(track.bottom() - picked.bottom());
        assert!(
            near(top, pad) && near(bottom, pad),
            "picked #{i} sits {pad} from the track's top and bottom: track {track:?} picked {picked:?}"
        );
        if i == 0 {
            let left = f32::from(picked.origin.x - track.origin.x);
            assert!(
                near(left, pad),
                "the first segment sits {pad} from the track's left edge: track {track:?} picked {picked:?}"
            );
        }
        if i == sels.len() - 1 {
            let right = f32::from(track.right() - picked.right());
            assert!(
                near(right, pad),
                "the last segment sits {pad} from the track's right edge: track {track:?} picked {picked:?}"
            );
        }
    }
    cx.update(|_, _cx| {
        let mut p = crate::settings::prefs();
        p.motion = String::new();
        crate::settings::save(&p).ok();
    });
    crate::design::paper::set(PaperPref::Auto, PowerSignals::NONE);
    crate::delu_reader::env::set_power_for_test(None);
    crate::settings::reset_paper_refresh_for_test();
}

/// UX slice 7 (A), moved by slice 10 (F): Typewriter scrolling's Settings home
/// (General › Editing, first row): the switch is there at both widths and
/// turns the global preference both ways.
#[gpui::test]
fn typewriter_scrolling_has_a_settings_switch(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    let before = crate::settings::typewriter();
    // Taller than the usual phone/desktop heights: General's Editing group
    // sits past one screen (after Network and privacy), and the switch must
    // be inside the window to click. The widths are the usual ones.
    for (w, h) in [(1440., 1400.), (390., 2400.)] {
        ws.update(cx, |x, cx| {
            x.open_settings(Page::General, cx);
            x.settings_scroll.set_offset(point(px(0.), px(0.)));
            cx.notify();
        });
        draw(cx, &ws, (w, h));
        draw(cx, &ws, (w, h));
        let b = cx
            .debug_bounds("pref-typewriter")
            .unwrap_or_else(|| panic!("the Typewriter scrolling switch at {w}"));
        assert!(
            b.origin.x >= px(0.) && b.right() <= px(w) + px(0.5),
            "the switch stays in the window at {w}: {b:?}"
        );
        cx.simulate_click(b.center(), gpui::Modifiers::none());
        draw(cx, &ws, (w, h));
        cx.run_until_parked();
        assert_eq!(
            crate::settings::typewriter(),
            !before,
            "the switch at {w} turns typewriter off/on"
        );
        let b = cx.debug_bounds("pref-typewriter").expect("still drawn");
        cx.simulate_click(b.center(), gpui::Modifiers::none());
        draw(cx, &ws, (w, h));
        cx.run_until_parked();
        assert_eq!(crate::settings::typewriter(), before, "and back at {w}");
    }
}

/// UX slice 10 (F): the settings nav is the pages in order (General absorbs
/// Editor and Vault and files; Voice rides the `voice` feature); About leaves
/// the nav for the footer row.
#[gpui::test]
fn settings_nav_pages_with_about_as_the_footer(cx: &mut TestAppContext) {
    let pages: Vec<Page> = crate::settings::NAV.iter().flatten().copied().collect();
    #[cfg(feature = "voice")]
    let expected = [
        Page::General,
        Page::Appearance,
        Page::Reader,
        Page::Sync,
        Page::Sharing,
        Page::Voice,
        Page::Shortcuts,
    ];
    #[cfg(not(feature = "voice"))]
    let expected = [
        Page::General,
        Page::Appearance,
        Page::Reader,
        Page::Sync,
        Page::Sharing,
        Page::Shortcuts,
    ];
    assert_eq!(&pages[..expected.len()], &expected, "the pages, in order");
    assert!(!pages.contains(&Page::About), "About is not a nav page");
    let (ws, cx) = open_with_note(cx);
    ws.update(cx, |w, cx| w.open_settings(Page::General, cx));
    draw(cx, &ws, (1440., 900.));
    let general = cx
        .debug_bounds("settings-nav-General")
        .expect("the General nav row");
    let about = cx
        .debug_bounds("settings-nav-About")
        .expect("the About footer row");
    assert!(
        about.origin.y > general.origin.y,
        "the footer row sits below the pages: {about:?} under {general:?}"
    );
    cx.simulate_click(about.center(), gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        ws.read_with(cx, |w, _| w.settings_page),
        Page::About,
        "the footer row opens About"
    );
}

/// UX slice 10 (F): Delu's Advanced disclosure is closed by default at both
/// widths — no kinds, no caps steppers — with the daily line and the privacy
/// line on screen; opening it reveals kinds, caps and battery, closing hides
/// them again. The frames are taller than the usual 900/844 so the whole
/// scroll page is painted (bounds only exist for painted elements); the
/// widths are the desktop and phone ones.
#[gpui::test]
fn delu_advanced_is_closed_by_default_and_opens_the_caps_and_kinds(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    for (w, h) in [(1440., 1800.), (390., 2400.)] {
        ws.update(cx, |x, cx| {
            x.open_settings(Page::Reader, cx);
            cx.notify();
        });
        draw(cx, &ws, (w, h));
        assert!(
            !cx.update(|_, cx| crate::delu_settings::reader_advanced_open(cx)),
            "Advanced starts closed at {w}"
        );
        assert!(
            cx.debug_bounds("reader-advanced").is_some(),
            "the Advanced row at {w}"
        );
        assert!(
            cx.debug_bounds("reader-usage-line").is_some(),
            "the daily line is Tier 1 at {w}"
        );
        assert!(
            cx.debug_bounds("No AI set up yet").is_some(),
            "the heading is Tier 1 at {w}"
        );
        assert!(
            cx.debug_bounds("reader-privacy-block").is_none(),
            "the privacy block hides behind More at {w}"
        );
        assert!(
            cx.debug_bounds("reader-kind-0").is_none(),
            "no kinds while closed at {w}"
        );
        assert!(
            cx.debug_bounds("reader-less").is_none(),
            "no caps stepper while closed at {w}"
        );
        assert!(
            cx.debug_bounds("reader-battery").is_none(),
            "no battery row while closed at {w}"
        );
        let b = cx
            .debug_bounds("reader-advanced")
            .unwrap_or_else(|| panic!("the Advanced row at {w}"));
        cx.simulate_click(b.center(), gpui::Modifiers::none());
        draw(cx, &ws, (w, h));
        assert!(
            cx.update(|_, cx| crate::delu_settings::reader_advanced_open(cx)),
            "the click opens Advanced at {w}"
        );
        assert!(
            cx.debug_bounds("reader-kind-0").is_some(),
            "the kinds are revealed at {w}"
        );
        assert!(
            cx.debug_bounds("reader-less").is_some(),
            "the caps stepper is revealed at {w}"
        );
        assert!(
            cx.debug_bounds("reader-battery").is_some(),
            "the battery row is revealed at {w}"
        );
        // The daily line is Tier 1's only copy (slice 10 review): with
        // Advanced open its recorded bounds still sit above the disclosure.
        // The bounds map keeps the last-painted entry per selector, so a
        // second copy under Daily limit would move it below Advanced.
        let line = cx
            .debug_bounds("reader-usage-line")
            .unwrap_or_else(|| panic!("the daily line, Advanced open, at {w}"));
        let adv = cx
            .debug_bounds("reader-advanced")
            .unwrap_or_else(|| panic!("the Advanced row, open, at {w}"));
        assert!(
            line.origin.y < adv.origin.y,
            "the usage line appears once, in Tier 1, at {w}: {line:?} vs {adv:?}"
        );
        let b = cx
            .debug_bounds("reader-advanced")
            .unwrap_or_else(|| panic!("the Advanced row, open, at {w}"));
        cx.simulate_click(b.center(), gpui::Modifiers::none());
        draw(cx, &ws, (w, h));
        assert!(
            !cx.update(|_, cx| crate::delu_settings::reader_advanced_open(cx)),
            "the click closes Advanced at {w}"
        );
        assert!(
            cx.debug_bounds("reader-kind-0").is_none(),
            "the kinds hide again at {w}"
        );
    }
}

/// Releases an Enter GPUI activates on key-up (a focused button's Enter/Space): the
/// test platform's keystroke dispatch sends only the press (as in getting_started.rs).
fn key_up_enter(cx: &mut VisualTestContext) {
    let keystroke = gpui::Keystroke::parse("enter").expect("a named key");
    cx.update(|window, cx| {
        use gpui::InputEvent as _;
        window.dispatch_event(gpui::KeyUpEvent { keystroke }.to_platform_input(), cx);
    });
    cx.run_until_parked();
}

/// Review B2: a one-choice provider's model line is plain text (no menu,
/// no input-shaped box) at both widths; review B3's full-height box is
/// gone by decision.
#[gpui::test]
fn static_model_line_is_plain_text_not_a_box(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["g-test-1"]);
    let (ws, cx) = open_with_note(cx);
    // A one-choice provider: its model line is plain text (exactly one
    // choice, nothing to press), never an input-shaped box. The model
    // section shows once a key is saved (no model control before a key).
    cx.update(|_, app| {
        crate::delu_settings::save_test_key(
            app,
            crate::delu_settings::Provider::OpenAi,
            "g-test-1",
        );
    });
    ws.update(cx, |w, cx| {
        w.set_pref(
            |p| p.reader.provider = crate::delu_settings::Provider::OpenAi,
            cx,
        );
    });
    for (w, h) in [(1440., 1500.), (390., 2100.)] {
        ws.update(cx, |x, cx| {
            x.open_settings(Page::Reader, cx);
            cx.notify();
        });
        draw(cx, &ws, (w, h));
        let b = cx
            .debug_bounds("reader-model-static")
            .unwrap_or_else(|| panic!("the static model line at {w}"));
        assert!(
            b.size.height < px(34.),
            "the static model line is plain text, not a full-height input box at {w}: {b:?}"
        );
        assert!(
            cx.debug_bounds("reader-model").is_none(),
            "one choice: no model menu trigger at {w}"
        );
        if let Some(tree) = cx.update(|window, _| window.debug_a11y_tree_json()) {
            assert!(
                tree.contains(&crate::delu_settings::Provider::OpenAi.label_for("gpt-6.1-terra")),
                "the one model's name is shown as text at {w}: {tree}"
            );
        }
        assert!(
            b.origin.x >= px(0.) && b.origin.x + b.size.width <= px(w),
            "the static model line fits the width at {w}: {b:?}"
        );
    }
}

/// Review B2: an upgraded OpenAI pick the provider no longer has. The
/// effective list now holds two choices (the bundled model and the saved
/// legacy pick), so OpenAI gets the menu like Anthropic; the row says in
/// plain words that the saved model is not found, and the name shown
/// everywhere is the saved pick (shown_model == choice_model), never the
/// bundled model dressed as the pick. (That nothing is sent under the
/// gone model is the client build's pick_missing refusal, pinned in the
/// delu_settings unit tests.)
#[gpui::test]
fn a_legacy_openai_pick_gets_a_menu_and_says_not_found(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-openai-0000000000"]);
    use crate::delu_settings::Provider;
    let (ws, cx) = open_with_note(cx);
    cx.update(|_, app| {
        crate::delu_settings::save_test_key(app, Provider::OpenAi, "sk-openai-0000000000");
    });
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.reader.provider = Provider::OpenAi, cx);
        w.open_settings(Page::Reader, cx);
    });
    draw(cx, &ws, (1440., 1200.));
    // Seed first: the Works answer stamps its model as the pick, then the
    // legacy saved pick goes back on top of it (the upgrade state).
    cx.update(|_, app| {
        crate::delu_settings::seed_test_key_check(
            app,
            Provider::OpenAi,
            crate::delu_settings::KeyCheck::Works("gpt-6.1-terra".into()),
        );
    });
    ws.update(cx, |w, cx| {
        w.set_pref(
            |p| p.reader.set_model_for(Provider::OpenAi, "gpt-legacy-1"),
            cx,
        );
    });
    draw(cx, &ws, (1440., 1200.));
    draw(cx, &ws, (1440., 1200.));
    assert!(
        cx.debug_bounds("reader-model").is_some(),
        "two choices (bundled + saved legacy): OpenAI gets the model menu"
    );
    assert!(
        cx.debug_bounds("reader-model-static").is_none(),
        "not the static one-choice line"
    );
    assert!(
        cx.debug_bounds("Delu uses OpenAI with gpt-legacy-1 \u{b7} not found")
            .is_some(),
        "the sentence names the saved pick and says it is gone"
    );
    assert!(
        cx.debug_bounds("gpt-legacy-1 \u{b7} not found").is_some(),
        "the menu face names the saved pick and says it is gone"
    );
}

/// M7: a long model list (>24) scrolls inside the window and filters as you
/// type, at desktop and phone widths.
#[gpui::test]
fn a_long_model_list_scrolls_and_filters_at_both_widths(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["or-test-1"]);
    let (ws, cx) = open_with_note(cx);
    ws.update(cx, |w, cx| w.open_settings(Page::Reader, cx));
    draw(cx, &ws, (1440., 900.));
    let list = crate::delu_settings::Provider::OpenRouter.effective_models(None, "");
    // The model control shows once a key is saved (none before a key);
    // seeding its answer also plants the live list, so no fetch spawns.
    cx.update(|_, app| {
        crate::delu_settings::save_test_key(
            app,
            crate::delu_settings::Provider::OpenRouter,
            "or-test-1",
        );
        crate::delu_settings::seed_test_key_check(
            app,
            crate::delu_settings::Provider::OpenRouter,
            crate::delu_settings::KeyCheck::Works(list[0].clone()),
        );
    });
    ws.update(cx, |w, cx| {
        w.set_pref(
            |p| p.reader.provider = crate::delu_settings::Provider::OpenRouter,
            cx,
        );
    });
    assert!(list.len() > 24, "the snapshot list is long: {}", list.len());
    let needle = list
        .iter()
        .find(|id| !id.to_lowercase().contains("claude"))
        .expect("a non-claude model")
        .clone();
    // The phone window is taller than a handset's: the in-use provider's
    // detail (and its model face) sits low on the page, past an 844 fold.
    for (wd, ht) in [(1440., 900.), (390., 1150.)] {
        ws.update(cx, |x, cx| {
            x.open_settings(Page::Reader, cx);
            cx.notify();
        });
        // One resize, then frames without it: a resize closes the model
        // menu (`close_model_menu`), as `second_press_closes_by` notes.
        draw(cx, &ws, (wd, ht));
        let frame = |cx: &mut gpui::VisualTestContext| {
            // Frames without a resize (which would close the menu), but
            // delivering next-frame callbacks (the filter's focus) as
            // `draw` does.
            ws.update(cx, |_, cx| cx.notify());
            for _ in 0..16 {
                let ran = cx.update(|window, cx| window.simulate_next_frame(cx));
                cx.run_until_parked();
                if ran == 0 {
                    break;
                }
            }
        };
        let face = cx.debug_bounds("reader-model").expect("the model field");
        cx.simulate_click(face.center(), gpui::Modifiers::none());
        frame(cx);
        frame(cx);
        let filter = cx
            .debug_bounds("reader-model-filter")
            .unwrap_or_else(|| panic!("the filter row at {wd}"));
        assert!(
            filter.origin.y >= px(0.) && filter.bottom() <= px(ht),
            "the filter row is inside the window at {wd}: {filter:?}"
        );
        // Type the whole id: only the needle row remains, first under the
        // filter row. Clicking it picks it (menu rows carry no debug
        // selector, so the pick is the assertion).
        for ch in needle.chars() {
            cx.simulate_keystrokes(&ch.to_string());
            frame(cx);
        }
        // The filter row may have grown (typed text wrapping): aim from
        // its current bounds, not the pre-typing ones.
        let filter = cx
            .debug_bounds("reader-model-filter")
            .unwrap_or_else(|| panic!("the filter row after typing at {wd}"));
        let tap = gpui::point(filter.center().x, filter.bottom() + px(10.));
        assert!(
            tap.y < px(ht),
            "the first filtered row is inside the window at {wd}: {tap:?}"
        );
        cx.simulate_click(tap, gpui::Modifiers::none());
        frame(cx);
        assert_eq!(
            crate::settings::prefs().reader.model,
            needle,
            "filtering narrowed the list to the needle at {wd}"
        );
        cx.simulate_click(face.center(), gpui::Modifiers::none());
        frame(cx);
    }
}

/// More holds the single switches, kinds, caps, battery, the full privacy block and
/// Forget consent: absent closed and present open. The page itself keeps the rows, When
/// and the daily limit with its stepper.
#[gpui::test]
fn more_holds_what_moved(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    ws.update(cx, |x, cx| {
        x.open_settings(Page::Reader, cx);
        cx.notify();
    });
    draw(cx, &ws, (1440., 2100.));
    for sel in [
        "reader-battery",
        "reader-kind-0",
        "privacy-guide",
        "reader-similar-topic",
        "reader-compare",
        "reader-privacy-block",
    ] {
        assert!(
            cx.debug_bounds(sel).is_none(),
            "{sel} hides behind More while closed"
        );
    }
    for sel in [
        "reader-sentence",
        "reader-usage-line",
        "reader-cadence-paragraph",
        "reader-cap-less",
        "reader-cap-more",
        "reader-similar",
    ] {
        assert!(cx.debug_bounds(sel).is_some(), "{sel} stays in tier 1");
    }
    let b = cx.debug_bounds("reader-advanced").expect("the More row");
    cx.simulate_click(b.center(), gpui::Modifiers::none());
    draw(cx, &ws, (1440., 2100.));
    for sel in [
        "reader-battery",
        "reader-kind-0",
        "privacy-guide",
        "reader-similar-topic",
        "reader-compare",
    ] {
        assert!(
            cx.debug_bounds(sel).is_some(),
            "{sel} is present under More once open"
        );
    }
}

/// Spec §9.13: the Delu AI page fits inside the window at 1280 and 390 (bounds of the
/// painted controls stay within the frame; compact controls are full touch height).
#[gpui::test]
fn screen_fits_1280_and_390(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["g-test-1"]);
    let (ws, cx) = open_with_note(cx);
    // A one-model provider, so the static model line the bounds check names exists (the default
    // no-provider state has no model line at all). The model section shows
    // once a key is saved (no model control before a key).
    cx.update(|_, app| {
        crate::delu_settings::save_test_key(
            app,
            crate::delu_settings::Provider::OpenAi,
            "g-test-1",
        );
    });
    ws.update(cx, |w, cx| {
        w.set_pref(
            |p| p.reader.provider = crate::delu_settings::Provider::OpenAi,
            cx,
        );
    });
    for (w, h) in [(1280., 2400.), (390., 3200.), (320., 3200.)] {
        ws.update(cx, |x, cx| {
            x.open_settings(Page::Reader, cx);
            cx.notify();
        });
        draw(cx, &ws, (w, h));
        draw(cx, &ws, (w, h));
        // More open: the steppers, kinds and rows are in the same frame.
        cx.update(|_, cx| crate::delu_settings::set_reader_advanced_open(cx, true));
        draw(cx, &ws, (w, h));
        for sel in [
            "reader-model-static",
            "reader-advanced",
            "reader-usage-line",
            "reader-battery",
            "reader-kind-0",
            "reader-cap-less",
            "reader-cap-more",
            "reader-less",
            "reader-more",
            "reader-similar",
            "privacy-guide",
        ] {
            let b = cx
                .debug_bounds(sel)
                .unwrap_or_else(|| panic!("{sel} at {w}"));
            // The page scrolls down, never sideways: every control keeps its
            // left and right edge inside the window.
            assert!(
                b.origin.x >= px(0.) && b.origin.x + b.size.width <= px(w),
                "{sel} fits across {w}x{h}: {b:?}"
            );
        }
        for sel in [
            "reader-model-static",
            "reader-advanced",
            "reader-usage-line",
        ] {
            let b = cx.debug_bounds(sel).expect(sel);
            assert!(
                b.origin.y >= px(0.) && b.origin.y + b.size.height <= px(h),
                "{sel} fits down inside {w}x{h}: {b:?}"
            );
        }
        if w <= 390. {
            // Every control the phone touches keeps a 44 px target: the
            // steppers, the switches, More and the rows.
            for sel in [
                "reader-advanced",
                "reader-cap-less",
                "reader-cap-more",
                "reader-less",
                "reader-more",
            ] {
                let b = cx.debug_bounds(sel).expect(sel);
                assert!(
                    b.size.height >= px(44.),
                    "{sel} keeps a 44 px target at {w}: {b:?}"
                );
            }
            // Switches keep their painted track; the 44 px target is a hit
            // area (the tap test proves it), not a bigger box.
            for sel in ["reader-battery", "reader-kind-0", "reader-similar"] {
                let b = cx.debug_bounds(sel).expect(sel);
                assert!(
                    b.size.width <= px(44.) && b.size.height <= px(26.),
                    "{sel} paints at the shared switch size at {w}: {b:?}"
                );
            }
        }
        // The static model line is plain text now (review B2), not a
        // compact control: no 48px height applies to it (bounds fit above).
    }
}

/// Spec §9.14: the keyboard-only connect path — arrows move between the Connect rows
/// without picking, Enter picks the focused row, Tab moves on without picking, and
/// Esc leaves Settings from the page (desktop).
#[gpui::test]
fn keyboard_only_connect_path(cx: &mut TestAppContext) {
    use crate::delu_settings::{Cadence, Provider};
    let (ws, cx) = open_with_note(cx);
    // Isolate from shared on-disk preferences (review H3): other suites in the same
    // process leave a provider and cadence saved, which changes the roving group's
    // picked stop and the probe's starting row. Reset both here and restore below.
    let reset = |w: &mut Workspace, cx: &mut gpui::Context<Workspace>| {
        w.set_pref(
            |p| {
                p.reader.provider = Provider::NotConnected;
                p.reader.model.clear();
                p.reader.cadence = Cadence::Paragraph;
            },
            cx,
        );
    };
    ws.update(cx, |x, cx| {
        reset(x, cx);
        x.open_settings(Page::Reader, cx);
        cx.notify();
    });
    draw(cx, &ws, (1440., 1200.));
    let picked = || crate::settings::prefs().reader.provider;
    let viewed = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| {
            crate::delu_settings::viewed_provider(cx, &crate::settings::prefs().reader)
        })
    };
    assert_eq!(picked(), Provider::NotConnected, "no row chosen yet");
    // Tab through the stops; whenever focus is on the Connect list, Down + Enter
    // views the row below the stop (viewing an unconnected row never activates
    // it). Other stops (cadence) ignore the provider, so the loop walks on
    // until OpenAI is viewed. No click is used. The window's own buttons are
    // stops too (Close, Back, the sidebar's): they are passed, not pressed.
    let probe =
        |ws: &gpui::Entity<Workspace>, cx: &mut VisualTestContext, key: &str, want: Provider| {
            for _ in 0..48 {
                // An Add key / Sign in stop opens the detail with the key
                // field focused; Escape closes the field so Tab walks on.
                if cx.update(|_, app| Workspace::reader_typed_key_state(app)).0 {
                    cx.simulate_keystrokes("escape");
                    cx.run_until_parked();
                }
                cx.simulate_keystrokes("tab");
                cx.run_until_parked();
                draw(cx, ws, (1440., 1200.));
                let page = cx.debug_bounds("reader-page").expect("the Delu AI page");
                let at = cx.update(|window, app| {
                    window
                        .focused(app)
                        .and_then(|h| crate::design::focus::bounds_of(&h))
                });
                if at.is_none_or(|b| b.left() < page.left())
                    || at.is_some_and(|b| b.bottom() < page.top())
                {
                    continue;
                }
                cx.simulate_keystrokes(key);
                cx.run_until_parked();
                cx.simulate_keystrokes("enter");
                key_up_enter(cx);
                draw(cx, ws, (1440., 1200.));
                if viewed(cx) == want {
                    return true;
                }
                if ws.read_with(cx, |w, _| w.view != View::Settings) {
                    ws.update(cx, |x, cx| {
                        x.open_settings(Page::Reader, cx);
                        cx.notify();
                    });
                    draw(cx, ws, (1440., 1200.));
                }
            }
            false
        };
    assert!(
        probe(&ws, cx, "down", Provider::OpenAi),
        "Tab + arrows + Enter reached and viewed OpenAI"
    );
    assert_eq!(
        picked(),
        Provider::NotConnected,
        "viewing OpenAI without a key did not activate it"
    );
    #[cfg(not(target_family = "wasm"))]
    assert!(
        probe(&ws, cx, "up", Provider::ChatGpt),
        "Tab + Up + Enter reached and viewed the row above OpenAI"
    );
    let before_tab = picked();
    cx.simulate_keystrokes("tab");
    cx.run_until_parked();
    draw(cx, &ws, (1440., 1200.));
    assert_eq!(picked(), before_tab, "Tab moves on without picking");
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    draw(cx, &ws, (1440., 1200.));
    assert!(
        ws.read_with(cx, |w, _| w.view != View::Settings),
        "Esc leaves Settings from the Delu AI page"
    );
    // Restore the shared defaults so later tests in this process start clean.
    ws.update(cx, reset);
}

/// 关于's last row opens the data-removal sheet: it lists the real note folders, offers the
/// `.delu` option unchecked, fits a phone, and Cancel leaves without removing anything.
#[gpui::test]
fn about_remove_data_sheet_lists_the_note_folders(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    // A library keeps its index and annotations in `.delu`: the option to remove it is offered
    // only when there is one.
    let note = ws
        .read_with(cx, |w, _| {
            w.store.top_folders().first().map(|r| r.2.clone())
        })
        .expect("the open note folder");
    std::fs::create_dir_all(note.join(".delu")).unwrap();
    ws.update(cx, |w, cx| {
        w.open_settings(Page::About, cx);
        // The row is the page's last: paint the end of the column.
        w.settings_scroll.set_offset(point(px(0.), px(4000.)));
        cx.notify();
    });
    draw(cx, &ws, (1440., 1400.));
    let b = cx
        .debug_bounds("remove-data")
        .expect("the remove data button");
    cx.simulate_click(b.center(), gpui::Modifiers::none());
    draw(cx, &ws, (1440., 1400.));
    assert!(cx.debug_bounds("dialog-card").is_some(), "the sheet is up");
    assert!(
        cx.debug_bounds("remove-data-note-0").is_some(),
        "the first note folder is listed"
    );
    assert!(
        cx.debug_bounds("remove-data-sidecars").is_some(),
        "the .delu option is offered"
    );
    let ask = ws
        .read_with(cx, |w, _| match &w.confirm {
            Some(crate::app::Confirm::RemoveData(ask)) => Some(ask.clone()),
            _ => None,
        })
        .expect("the confirm is the data removal");
    assert!(!ask.sidecars, "the .delu option starts unchecked");
    let tops: Vec<std::path::PathBuf> = ws.read_with(cx, |w, _| {
        w.store.top_folders().into_iter().map(|r| r.2).collect()
    });
    for top in tops {
        let resolved = delu_doc::top_folders::plain(
            std::fs::canonicalize(&top).unwrap_or_else(|_| top.clone()),
        );
        assert!(
            ask.plan.note_folders.contains(&resolved),
            "the sheet lists {top:?}: {:?}",
            ask.plan.note_folders
        );
    }
    // A phone draws the same shared sheet inside its window.
    draw(cx, &ws, (390., 844.));
    let card = cx
        .debug_bounds("dialog-card")
        .expect("the sheet on a phone");
    assert!(
        card.left() >= px(0.) && card.right() <= px(390.5),
        "the sheet runs off the phone: {card:?}"
    );
    // Cancel is the default: it closes the sheet and nothing is removed.
    let cancel = cx
        .debug_bounds("confirm-cancel")
        .expect("the cancel button");
    cx.simulate_click(cancel.center(), gpui::Modifiers::none());
    draw(cx, &ws, (390., 844.));
    assert!(
        ws.read_with(cx, |w, _| w.confirm.is_none()),
        "Cancel closes the sheet"
    );
}

/// The removal test's keychain: nothing to delete, and never the real one.
struct NoCredentials;

impl crate::remove_data::Credentials for NoCredentials {
    fn delete_service(&self, _service: &str) -> Result<usize, String> {
        Ok(0)
    }
}

/// Removing the data empties the keychain past the sync store: what that store had read
/// goes too.
#[gpui::test]
fn remove_data_drops_the_sync_keys_read(cx: &mut TestAppContext) {
    use delu_ports::{MemorySecretStore, SecretStore as _, SecretValue};
    let (ws, cx) = open_with_note(cx);
    let store = std::sync::Arc::new(MemorySecretStore::new());
    futures::executor::block_on(store.set("sync/a", SecretValue::new("one"))).expect("set");
    let under = store.clone();
    cx.update(|_, cx| {
        crate::delu_sync::native::Secrets::set_for_test(
            crate::delu_settings::Keychain::for_sync_over(under),
            cx,
        );
    });
    let secrets = cx.update(|_, cx| crate::delu_sync::native::shared_secrets(cx).store_arc());
    let held = futures::executor::block_on(secrets.get("sync/a")).expect("get");
    assert!(held.is_some());
    futures::executor::block_on(store.delete("sync/a")).expect("emptied");
    let ask = ws.update(cx, |w, _| {
        crate::remove_data::Ask::new(w.remove_data_plan())
    });
    assert!(ws.update(cx, |w, cx| w.remove_data_now(ask, &NoCredentials, cx)));
    let held = futures::executor::block_on(secrets.get("sync/a")).expect("get");
    assert!(held.is_none(), "a removed key is still held");
}

/// Removing the data flushes first (the open note beside itself, with the
/// `.delu` option on), so the quit-time writers afterwards have nothing to
/// write: the data folder and the `.delu` folder stay gone.
#[gpui::test]
fn remove_data_flushes_first_and_nothing_writes_it_back(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    let (note_file, note_folder) = ws.read_with(cx, |w, _| {
        let id = w.current.clone().expect("a note is open");
        let path = w
            .store
            .file_path(&w.store.key(&id))
            .expect("the open note's file");
        (
            path.clone(),
            path.parent().expect("the note folder").to_path_buf(),
        )
    });
    // A `.delu` sentinel the sidecars-on removal must take with it.
    let sidecar_file = note_folder.join(".delu/graph/relations.jsonl");
    std::fs::create_dir_all(sidecar_file.parent().unwrap()).unwrap();
    std::fs::write(&sidecar_file, b"{}\n").unwrap();
    let data_root = delu_doc::app_dirs::data_dir();
    std::fs::create_dir_all(&data_root).unwrap();
    std::fs::write(data_root.join("sentinel"), b"x").unwrap();
    // A dirty open note: its save is what used to recreate the data folder.
    cx.simulate_keystrokes("x");
    cx.run_until_parked();
    assert!(ws.read_with(cx, |w, _| w.unsaved), "the edit is pending");
    ws.update(cx, |w, cx| {
        w.open_settings(Page::About, cx);
        w.settings_scroll.set_offset(point(px(0.), px(4000.)));
        cx.notify();
    });
    draw(cx, &ws, (1440., 1400.));
    let b = cx
        .debug_bounds("remove-data")
        .expect("the remove data button");
    cx.simulate_click(b.center(), gpui::Modifiers::none());
    draw(cx, &ws, (1440., 1400.));
    let ask = ws
        .read_with(cx, |w, _| match &w.confirm {
            Some(crate::app::Confirm::RemoveData(ask)) => {
                let mut ask = ask.clone();
                ask.sidecars = true;
                Some(ask)
            }
            _ => None,
        })
        .expect("the confirm is the data removal");
    assert!(
        ws.update(cx, |w, cx| w.remove_data_now(ask, &NoCredentials, cx)),
        "the removal runs"
    );
    cx.run_until_parked();
    let saved = std::fs::read_to_string(&note_file).expect("the note still saves beside itself");
    assert!(saved.contains('x'), "the pending edit landed: {saved}");
    assert!(!data_root.exists(), "the data folder is removed");
    assert!(
        !note_folder.join(".delu").exists(),
        "the .delu folder is removed with the option on"
    );
    // The quit-time writers, run again as the quit hooks would: pending view
    // state after the removal, tree writes, sync, the note flush, the quit
    // hook's history writer and the window-close path's Trash writer.
    let id = ws.read_with(cx, |w, _| w.current.clone().expect("the note is open"));
    ws.update(cx, |w, cx| {
        w.remember_scroll(cx);
        assert!(w.flush_view_state(cx), "view state is gated, not failed");
        w.settle_tree_writes(cx);
        assert!(w.sync_on_quit(cx), "the sync commit is gated, not failed");
        assert!(w.flush(cx), "the clean note flushes without writing");
        w.forget_loaded(&id, cx);
        w.drop_blank_quick_note(cx);
    });
    cx.run_until_parked();
    assert!(!data_root.exists(), "nothing writes the data folder back");
    assert!(
        !note_folder.join(".delu").exists(),
        "nothing writes the .delu folder back"
    );
}

/// About's Acknowledgements row opens the bundled third-party notices in the page itself:
/// hidden at first, shown under the row on Show, hidden again on Hide, and inside a phone
/// window too. The text is the repo's notices file, including the upstream MIT licence.
#[gpui::test]
fn about_acknowledgements_shows_the_third_party_notices(cx: &mut TestAppContext) {
    let notices = crate::settings::THIRD_PARTY_NOTICES;
    assert!(
        notices.contains("MIT License"),
        "the upstream licence is kept"
    );
    assert!(notices.contains("s1dashu"), "the upstream author is named");
    let paragraphs = crate::settings::plain_notices(notices);
    assert!(
        paragraphs[0].starts_with("Delupad is a fork of"),
        "the first paragraph credits the fork: {}",
        paragraphs[0]
    );
    assert!(
        !paragraphs.iter().any(|p| p.contains("](")),
        "no markdown link syntax reaches the page"
    );
    let (ws, cx) = open_with_note(cx);
    ws.update(cx, |w, cx| {
        w.open_settings(Page::About, cx);
        w.settings_scroll.set_offset(point(px(0.), px(4000.)));
        cx.notify();
    });
    draw(cx, &ws, (1440., 1400.));
    let b = cx
        .debug_bounds("about-acknowledgements")
        .expect("the Acknowledgements row's button");
    assert!(
        cx.debug_bounds("about-notices").is_none(),
        "the notices start hidden"
    );
    cx.simulate_click(b.center(), gpui::Modifiers::none());
    draw(cx, &ws, (1440., 1400.));
    assert!(
        cx.debug_bounds("about-notices").is_some(),
        "Show opens the notices under the row"
    );
    let b = cx
        .debug_bounds("about-acknowledgements")
        .expect("the Acknowledgements row's button");
    cx.simulate_click(b.center(), gpui::Modifiers::none());
    draw(cx, &ws, (1440., 1400.));
    assert!(
        cx.debug_bounds("about-notices").is_none(),
        "Hide closes the notices again"
    );
    let b = cx
        .debug_bounds("about-acknowledgements")
        .expect("the Acknowledgements row's button");
    cx.simulate_click(b.center(), gpui::Modifiers::none());
    draw(cx, &ws, (1440., 1400.));
    assert!(
        cx.debug_bounds("about-notices").is_some(),
        "Show opens the notices again"
    );
    // A phone draws the same shared page inside its window.
    draw(cx, &ws, (390., 844.));
    let shown = cx
        .debug_bounds("about-notices")
        .expect("the notices on a phone");
    assert!(
        shown.left() >= px(0.) && shown.right() <= px(390.5),
        "the notices run off the phone: {shown:?}"
    );
}

/// A touch tap in the switch's 48dp ring (outside its painted 30x18 box) flips it on touch
/// input and misses on pointer input: the hit area grows, the painting does not.
#[gpui::test]
fn a_touch_tap_in_the_switchs_wide_ring_flips_it(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, false));
    let (ws, cx) = open_with_note(cx);
    ws.update(cx, |w, cx| w.open_settings(Page::General, cx));
    draw(cx, &ws, (1360., 1000.));
    let painted = cx.debug_bounds("pref-remote").expect("the switch is drawn");
    assert!(
        painted.size.width <= px(31.) && painted.size.height <= px(19.),
        "the switch paints at its own size: {painted:?}"
    );
    let ring = painted.center() + point(px(0.), px(-20.));
    let tap = |cx: &mut VisualTestContext, at: gpui::Point<gpui::Pixels>| {
        for phase in [gpui::TouchPhase::Started, gpui::TouchPhase::Ended] {
            cx.simulate_event(gpui::TouchEvent {
                id: gpui::TouchId(41),
                phase,
                position: at,
                predicted_position: None,
                force: None,
            });
            cx.run_until_parked();
        }
    };
    tap(cx, ring);
    assert!(
        !crate::settings::prefs().remote_images,
        "a pointer tap in the ring misses the painted switch"
    );
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, true));
    draw(cx, &ws, (1360., 1000.));
    let b = cx.debug_bounds("pref-remote").expect("the switch is drawn");
    assert!(
        b.size.width <= px(44.) && b.size.height <= px(26.),
        "touch mode still paints the shared switch, not a bigger box: {b:?}"
    );
    tap(cx, b.center() + point(px(0.), px(-20.)));
    assert!(
        crate::settings::prefs().remote_images,
        "a touch tap in the 48dp ring flips the switch"
    );
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// A finger that rolls past the touch slop and settles back within it before lifting still
/// taps (the pan steps net out; GPUI's recognizer, Android's scaled touch slop).
#[gpui::test]
fn a_touch_that_wanders_off_and_ends_home_still_taps(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_note(cx);
    ws.update(cx, |w, cx| w.open_settings(Page::General, cx));
    draw(cx, &ws, (1360., 1000.));
    let c = cx
        .debug_bounds("pref-remote")
        .expect("the switch is drawn")
        .center();
    let touch = |phase: gpui::TouchPhase, at: gpui::Point<gpui::Pixels>| gpui::TouchEvent {
        id: gpui::TouchId(42),
        phase,
        position: at,
        predicted_position: None,
        force: None,
    };
    cx.simulate_event(touch(gpui::TouchPhase::Started, c));
    cx.simulate_event(touch(gpui::TouchPhase::Moved, c + point(px(0.), px(16.))));
    cx.simulate_event(touch(gpui::TouchPhase::Moved, c + point(px(0.), px(3.))));
    cx.simulate_event(touch(gpui::TouchPhase::Ended, c + point(px(0.), px(3.))));
    cx.run_until_parked();
    assert!(
        crate::settings::prefs().remote_images,
        "the wander-and-end-home tap flips the switch"
    );
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// The once-ever consent answered yes, before a test saves its first key.
/// The key store as a release build with a keyring has it: a debug build's keeps keys until
/// quit, and its rows say so.
fn use_a_keyring(cx: &mut VisualTestContext) {
    cx.update(|_, app| {
        let ring = std::sync::Arc::new(delu_ports::MemorySecretStore::new());
        crate::delu_settings::use_secrets_for_test(app, crate::delu_settings::Secrets::over(ring));
    });
}

fn confirm_consent() {
    let mut prefs = crate::settings::prefs();
    prefs.reader.confirm();
    crate::settings::set_prefs_for_test(prefs);
}

fn click_and_draw(
    cx: &mut VisualTestContext,
    ws: &Entity<Workspace>,
    selector: &'static str,
    at: (f32, f32),
) {
    let b = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is drawn"));
    cx.simulate_click(b.center(), gpui::Modifiers::none());
    draw(cx, ws, at);
}

/// A press that opens the key field asks for the keyboard: focus alone does not bring back one
/// that was put down on a phone, and keys that then raise it lose their first letters.
#[gpui::test]
fn a_press_that_opens_the_key_field_asks_for_the_keyboard(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_text(cx, &long_note());
    draw(cx, &ws, (1440., 1200.));
    ws.update(cx, |w, cx| w.open_settings(Page::Reader, cx));
    draw(cx, &ws, (1440., 1200.));
    draw(cx, &ws, (1440., 1200.));
    // the row's button, then the closed field itself
    for press in ["reader-right-OpenAi", "reader-key"] {
        ws.update(cx, |_, cx| {
            cx.global_mut::<crate::delu_settings::ReaderUi>().editing = false;
            cx.notify();
        });
        draw(cx, &ws, (1440., 1200.));
        crate::editor::view::take_keyboard_requests();
        click_and_draw(cx, &ws, press, (1440., 1200.));
        assert!(crate::editor::view::take_keyboard_requests() > 0, "{press}");
    }
}

/// The sentence names the provider in use as plain text (a screen-reader
/// line, not a control), looking at another row changes nothing, Use
/// switches with Undo, and the switch is announced in the sentence.
#[gpui::test]
fn sentence_names_in_use_and_use_switches_with_undo(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-openai-0000000000", "sk-test-000000000000"]);
    use crate::delu_settings::{KeyCheck, Provider};
    let (ws, cx) = open_with_text(cx, &long_note());
    draw(cx, &ws, (1440., 1200.));
    ready_remote(&ws, cx);
    // Consent given, so the cloud-fine line shows (not the held one).
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.reader.consent_once = true, cx);
    });
    cx.update(|_, app| {
        crate::delu_settings::save_test_key(app, Provider::OpenAi, "sk-openai-0000000000");
    });
    ws.update(cx, |w, cx| w.open_settings(Page::Reader, cx));
    draw(cx, &ws, (1440., 1200.));
    draw(cx, &ws, (1440., 1200.));
    // The person's own pick (the check's answer writes none).
    ws.update(cx, |w, cx| {
        w.set_pref(
            |p| {
                p.reader
                    .set_model_for(Provider::Anthropic, "claude-sonnet-5-5")
            },
            cx,
        );
    });
    // Seeded only once the page (and its ReaderUi) exists.
    cx.update(|_, app| {
        crate::delu_settings::seed_test_key_check(
            app,
            Provider::Anthropic,
            KeyCheck::Works("claude-sonnet-5-5".into()),
        );
        crate::delu_settings::seed_test_key_check(
            app,
            Provider::OpenAi,
            KeyCheck::Works("gpt-6.1-terra".into()),
        );
    });
    draw(cx, &ws, (1440., 1200.));
    assert!(
        cx.debug_bounds("reader-sentence").is_some(),
        "the sentence is drawn"
    );
    assert!(
        cx.debug_bounds("Delu uses Anthropic with Claude Sonnet 5.5")
            .is_some(),
        "the sentence reads Anthropic with its model"
    );
    assert!(
        cx.debug_bounds("It sends the paragraphs it checks to Anthropic.")
            .is_some(),
        "the cloud status line follows the provider in use"
    );
    click_and_draw(cx, &ws, "OpenAI", (1440., 1200.));
    assert_eq!(
        crate::settings::prefs().reader.provider,
        Provider::Anthropic,
        "looking at OpenAI switched nothing"
    );
    // An open row carries no button of its own: close it, then Use.
    click_and_draw(cx, &ws, "OpenAI", (1440., 1200.));
    click_and_draw(cx, &ws, "reader-right-OpenAi", (1440., 1200.));
    assert_eq!(
        crate::settings::prefs().reader.provider,
        Provider::OpenAi,
        "Use switched to OpenAI"
    );
    let titles = cx.update(|_, app| crate::design::toast::titles(app));
    assert!(
        titles
            .iter()
            .any(|t| t == "Delu now uses OpenAI with GPT-6.1 Terra."),
        "the switch toast names provider and model: {titles:?}"
    );
    assert!(
        cx.debug_bounds("Delu uses OpenAI with GPT-6.1 Terra")
            .is_some(),
        "after the switch the sentence reads OpenAI"
    );
    let clicked = cx.update(|window, cx| crate::design::toast::click_action(window, cx, "Undo"));
    assert!(clicked, "the Undo action is up");
    cx.run_until_parked();
    draw(cx, &ws, (1440., 1200.));
    assert_eq!(
        crate::settings::prefs().reader.provider,
        Provider::Anthropic,
        "Undo returned to Anthropic"
    );
    assert!(
        cx.debug_bounds("Delu uses Anthropic with Claude Sonnet 5.5")
            .is_some(),
        "after Undo the sentence reads Anthropic again"
    );
}

/// Nothing in use: the heading and its line; Ollama found offers Use,
/// which comes into use with its shown model, and the status line turns
/// local.
#[gpui::test]
fn nothing_in_use_then_ready_ollama_comes_into_use(cx: &mut TestAppContext) {
    use crate::delu_settings::Provider;
    let (ws, cx) = open_with_text(cx, &long_note());
    // a model on this computer sends only after the yes, like every provider
    confirm_consent();
    draw(cx, &ws, (1440., 1200.));
    ws.update(cx, |w, cx| w.open_settings(Page::Reader, cx));
    draw(cx, &ws, (1440., 1200.));
    draw(cx, &ws, (1440., 1200.));
    assert!(
        cx.debug_bounds("No AI set up yet").is_some(),
        "the nothing-in-use heading is drawn"
    );
    assert!(
        cx.debug_bounds("Choose a provider. Until then, nothing is sent.")
            .is_some(),
        "the nothing-sends line is drawn"
    );
    cx.update(|_, app| found_ollama(app));
    draw(cx, &ws, (1440., 1200.));
    assert!(
        cx.debug_bounds("Ollama is ready on this computer.")
            .is_some(),
        "the found-Ollama line replaces the choose line"
    );
    // The finished look saved the shown model as the local pick (as the
    // probe's finish does); Use then activates with it.
    ws.update(cx, |w, cx| {
        w.set_pref(
            |p| p.reader.set_model_for(Provider::OnThisComputer, "qwen3:4b"),
            cx,
        );
    });
    click_and_draw(cx, &ws, "reader-right-OnThisComputer", (1440., 1200.));
    let p = crate::settings::prefs().reader;
    eprintln!(
        "PROBE ollama2 sentence={:?}",
        cx.update(|_, app| crate::delu_settings::in_use_sentence(
            app,
            &crate::settings::prefs().reader
        ))
    );
    assert_eq!(p.provider, Provider::OnThisComputer, "Ollama came into use");
    assert_eq!(p.model, "qwen3:4b", "with the shown model");
    assert!(
        cx.debug_bounds("Delu uses Ollama with qwen3:4b").is_some(),
        "the sentence reads Ollama and its model"
    );
    assert!(
        cx.debug_bounds("It sends the paragraphs it checks to Ollama, on this computer.")
            .is_some(),
        "the local status line follows the provider in use"
    );
}

/// A refused key on the provider in use: the status line names it with
/// Replace key, which opens that row's detail for editing; the detail
/// carries the refusal sentence.
#[gpui::test]
fn refused_in_use_shows_status_and_replace_key_opens_detail(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    use crate::delu_settings::{KeyCheck, Provider};
    let (ws, cx) = open_with_text(cx, &long_note());
    draw(cx, &ws, (1440., 1200.));
    ready_remote(&ws, cx);
    ws.update(cx, |w, cx| w.open_settings(Page::Reader, cx));
    draw(cx, &ws, (1440., 1200.));
    draw(cx, &ws, (1440., 1200.));
    cx.update(|_, app| {
        crate::delu_settings::seed_test_key_check(app, Provider::Anthropic, KeyCheck::Refused);
    });
    draw(cx, &ws, (1440., 1200.));
    assert!(
        cx.debug_bounds("Anthropic refused your key.").is_some(),
        "the refused status line is drawn"
    );
    click_and_draw(cx, &ws, "reader-status-replace", (1440., 1200.));
    let (editing, key_provider) = cx.update(|_, app| {
        let ui = app.global::<crate::delu_settings::ReaderUi>();
        (ui.editing, ui.key_provider)
    });
    assert_eq!(
        (editing, key_provider),
        (true, Some(Provider::Anthropic)),
        "Replace key opened Anthropic's field"
    );
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    draw(cx, &ws, (1440., 1200.));
    click_and_draw(cx, &ws, "Anthropic", (1440., 1200.));
    assert!(
        cx.debug_bounds("Anthropic refused this key.").is_some(),
        "the detail names the refusal"
    );
    assert_eq!(
        crate::settings::prefs().reader.provider,
        Provider::Anthropic,
        "looking and replacing changed nothing in use"
    );
}

/// A missing model, cloud or local, reads "not found" on its face and is
/// never replaced by anything the page does.
#[gpui::test]
fn missing_model_reads_not_found_and_is_never_replaced(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    use crate::delu_settings::{KeyCheck, Provider};
    let (ws, cx) = open_with_text(cx, &long_note());
    draw(cx, &ws, (1440., 1200.));
    ready_remote(&ws, cx);
    ws.update(cx, |w, cx| w.open_settings(Page::Reader, cx));
    draw(cx, &ws, (1440., 1200.));
    draw(cx, &ws, (1440., 1200.));
    // Anthropic (a picker provider) answered with one model; the saved
    // pick below names another that the answer does not offer.
    cx.update(|_, app| {
        crate::delu_settings::seed_test_key_check(
            app,
            Provider::Anthropic,
            KeyCheck::Works("claude-sonnet-5-5".into()),
        );
    });
    draw(cx, &ws, (1440., 1200.));
    ws.update(cx, |w, cx| {
        w.set_pref(
            |p| p.reader.set_model_for(Provider::Anthropic, "nope-9"),
            cx,
        );
    });
    draw(cx, &ws, (1440., 1200.));
    assert!(
        cx.debug_bounds("nope-9 \u{b7} not found").is_some(),
        "the cloud model face reads not found"
    );
    assert_eq!(
        crate::settings::prefs().reader.model,
        "nope-9",
        "the missing cloud model was not replaced"
    );
    cx.update(|_, app| {
        crate::delu_settings::seed_local_probe(
            app,
            Some(delu_llm::DiscoveredLocalServer {
                kind: delu_llm::LocalServerKind::Ollama,
                root: delu_llm::OLLAMA_ROOT.into(),
                models: vec![delu_llm::LocalModelInfo {
                    id: "qwen3:4b".into(),
                    size_bytes: None,
                    context_length: None,
                    chat: None,
                }],
                online: Vec::new(),
            }),
        );
    });
    ws.update(cx, |w, cx| {
        w.set_pref(
            |p| {
                p.reader.pick_provider(Provider::OnThisComputer);
                p.reader.set_model_for(Provider::OnThisComputer, "gone:v1");
            },
            cx,
        );
    });
    draw(cx, &ws, (1440., 1200.));
    assert!(
        cx.debug_bounds("gone:v1 \u{b7} not found").is_some(),
        "the local model face reads not found"
    );
    assert_eq!(
        crate::settings::prefs().reader.model,
        "gone:v1",
        "the missing local model was not replaced"
    );
}

/// One remembered model per provider: switching away and back keeps each
/// side's model.
#[gpui::test]
fn remembered_models_survive_switching(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-openai-0000000000", "sk-test-000000000000"]);
    use crate::delu_settings::{KeyCheck, Provider};
    let (ws, cx) = open_with_text(cx, &long_note());
    draw(cx, &ws, (1440., 2400.));
    ready_remote(&ws, cx);
    cx.update(|_, app| {
        crate::delu_settings::save_test_key(app, Provider::OpenAi, "sk-openai-0000000000");
    });
    ws.update(cx, |w, cx| w.open_settings(Page::Reader, cx));
    draw(cx, &ws, (1440., 2400.));
    draw(cx, &ws, (1440., 2400.));
    cx.update(|_, app| {
        crate::delu_settings::seed_test_key_check(
            app,
            Provider::Anthropic,
            KeyCheck::Works("claude-sonnet-5-5".into()),
        );
        crate::delu_settings::seed_test_key_check(
            app,
            Provider::OpenAi,
            KeyCheck::Works("gpt-6.1-terra".into()),
        );
    });
    draw(cx, &ws, (1440., 2400.));
    // Each side's model was picked in its menu (a pick per provider).
    ws.update(cx, |w, cx| {
        w.set_pref(
            |p| {
                p.reader
                    .set_model_for(Provider::Anthropic, "claude-sonnet-5-5");
                p.reader.set_model_for(Provider::OpenAi, "gpt-6.1-terra");
            },
            cx,
        );
    });
    draw(cx, &ws, (1440., 2400.));
    assert_eq!(
        crate::settings::prefs().reader.model,
        "claude-sonnet-5-5",
        "Anthropic in use with its model"
    );
    click_and_draw(cx, &ws, "reader-right-OpenAi", (1440., 2400.));
    assert_eq!(
        crate::settings::prefs().reader.model,
        "gpt-6.1-terra",
        "OpenAI in use with its remembered model"
    );
    draw(cx, &ws, (1440., 2400.));
    draw(cx, &ws, (1440., 2400.));
    // The switch asks for permission: a press beside the sheet, once it has stood, closes it.
    super::read_the_sheet();
    click_and_draw(cx, &ws, "reader-advanced", (1440., 2400.));
    click_and_draw(cx, &ws, "reader-right-Anthropic", (1440., 2400.));
    assert_eq!(
        crate::settings::prefs().reader.model,
        "claude-sonnet-5-5",
        "back on Anthropic, its model was kept"
    );
    click_and_draw(cx, &ws, "reader-advanced", (1440., 2400.));
    click_and_draw(cx, &ws, "reader-right-OpenAi", (1440., 2400.));
    assert_eq!(
        crate::settings::prefs().reader.model,
        "gpt-6.1-terra",
        "and OpenAI kept its model too"
    );
}

/// Connect and use for a row not in use: nothing switches until the key
/// is accepted; acceptance switches once.
#[gpui::test]
fn typed_connect_and_use_switches_only_when_accepted(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000", "sk-typed-settings-7777"]);
    use crate::delu_settings::{KeyCheck, Provider};
    let (ws, cx) = open_with_text(cx, &long_note());
    draw(cx, &ws, (1440., 1200.));
    ready_remote(&ws, cx);
    ws.update(cx, |w, cx| w.open_settings(Page::Reader, cx));
    draw(cx, &ws, (1440., 1200.));
    draw(cx, &ws, (1440., 1200.));
    click_and_draw(cx, &ws, "OpenAI", (1440., 1200.));
    click_and_draw(cx, &ws, "reader-key", (1440., 1200.));
    cx.simulate_input("sk-typed-settings-7777");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    draw(cx, &ws, (1440., 1200.));
    assert_eq!(
        crate::settings::prefs().reader.provider,
        Provider::Anthropic,
        "an unaccepted key changed nothing in use"
    );
    cx.update(|_, app| {
        crate::delu_settings::seed_test_key_check(
            app,
            Provider::OpenAi,
            KeyCheck::Works("gpt-6.1-terra".into()),
        );
    });
    // Review L3: the real check's failed answer (the test transport
    // refuses) already cleared the pending switch, so this later Works
    // does not switch by itself; a deliberate Use does.
    assert_eq!(
        crate::settings::prefs().reader.provider,
        Provider::Anthropic,
        "the failed answer cleared the pending switch (L3)"
    );
    // The save opened the consent sheet over the page: dismiss it (Not
    // now) so the row clicks land.
    ws.update(cx, |w, cx| w.consent_dismiss(cx));
    draw(cx, &ws, (1440., 1200.));
    click_and_draw(cx, &ws, "OpenAI", (1440., 1200.));
    click_and_draw(cx, &ws, "reader-right-OpenAi", (1440., 1200.));
    assert_eq!(
        crate::settings::prefs().reader.provider,
        Provider::OpenAi,
        "deliberate Use switched to OpenAI"
    );
}

/// Removing the key in use leaves nothing in use (deliberately); removing
/// another provider's key keeps the provider in use, and both confirm
/// texts say so.
#[gpui::test]
fn removing_keys_follows_what_is_in_use(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-openai-0000000000", "sk-test-000000000000"]);
    use crate::delu_settings::Provider;
    let (ws, cx) = open_with_text(cx, &long_note());
    draw(cx, &ws, (1440., 1200.));
    ready_remote(&ws, cx);
    cx.update(|_, app| {
        crate::delu_settings::save_test_key(app, Provider::OpenAi, "sk-openai-0000000000");
    });
    ws.update(cx, |w, cx| w.open_settings(Page::Reader, cx));
    draw(cx, &ws, (1440., 1200.));
    draw(cx, &ws, (1440., 1200.));
    click_and_draw(cx, &ws, "OpenAI", (1440., 1200.));
    click_and_draw(cx, &ws, "reader-remove", (1440., 1200.));
    assert!(
        cx.debug_bounds("Remove your OpenAI key?").is_some(),
        "the not-in-use remove text asks about this key only"
    );
    click_and_draw(cx, &ws, "reader-remove-yes", (1440., 1200.));
    assert_eq!(
        crate::settings::prefs().reader.provider,
        Provider::Anthropic,
        "removing OpenAI's key kept Anthropic in use"
    );
    click_and_draw(cx, &ws, "Anthropic", (1440., 1200.));
    click_and_draw(cx, &ws, "reader-remove", (1440., 1200.));
    assert!(
        cx.debug_bounds("Remove your Anthropic key? Delu stops until you choose another provider.")
            .is_some(),
        "the in-use remove text warns that Delu stops"
    );
    click_and_draw(cx, &ws, "reader-remove-yes", (1440., 1200.));
    assert_eq!(
        crate::settings::prefs().reader.provider,
        Provider::NotConnected,
        "removing the key in use left nothing in use"
    );
    assert!(
        cx.debug_bounds("No AI set up yet").is_some(),
        "the nothing-in-use heading returned"
    );
}

/// Both pages share these rows: looking at every row
/// in every state (no key, unchecked, refused, connected, in use) never
/// switches; a refused row offers Replace key, an unchecked one Try
/// again, and neither has Use.
#[gpui::test]
fn looking_at_every_row_in_every_state_keeps_the_provider_in_use(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&[
        "oc-refused-2222",
        "oc-unchecked-1111",
        "sk-openai-0000000000",
        "sk-test-000000000000",
    ]);
    use crate::delu_settings::{KeyCheck, Provider};
    let (ws, cx) = open_with_text(cx, &long_note());
    draw(cx, &ws, (1440., 1200.));
    ready_remote(&ws, cx);
    cx.update(|_, app| {
        crate::delu_settings::save_test_key(app, Provider::OpenAi, "sk-openai-0000000000");
        crate::delu_settings::save_test_key(app, Provider::OpenCode, "oc-unchecked-1111");
        crate::delu_settings::save_test_key(app, Provider::OpenCodeGo, "oc-refused-2222");
    });
    ws.update(cx, |w, cx| w.open_settings(Page::Reader, cx));
    draw(cx, &ws, (1440., 1200.));
    draw(cx, &ws, (1440., 1200.));
    // The person's own pick (the check's answer writes none).
    ws.update(cx, |w, cx| {
        w.set_pref(
            |p| {
                p.reader
                    .set_model_for(Provider::Anthropic, "claude-sonnet-5-5")
            },
            cx,
        );
    });
    cx.update(|_, app| {
        crate::delu_settings::seed_test_key_check(
            app,
            Provider::Anthropic,
            KeyCheck::Works("claude-sonnet-5-5".into()),
        );
        crate::delu_settings::seed_test_key_check(
            app,
            Provider::OpenAi,
            KeyCheck::Works("gpt-6.1-terra".into()),
        );
        crate::delu_settings::seed_test_key_check(app, Provider::OpenCodeGo, KeyCheck::Refused);
    });
    draw(cx, &ws, (1440., 1200.));
    for name in [
        "ChatGPT",
        "OpenAI",
        "Anthropic",
        "OpenCode Zen",
        "On this computer",
        "OpenCode Go",
    ] {
        click_and_draw(cx, &ws, name, (1440., 1200.));
        assert_eq!(
            crate::settings::prefs().reader.provider,
            Provider::Anthropic,
            "looking at {name} switched nothing"
        );
    }
    assert!(
        cx.debug_bounds("Delu uses Anthropic with Claude Sonnet 5.5")
            .is_some(),
        "the sentence still reads Anthropic"
    );
    // Refused: Replace key on the row, no Use (its button opens the field).
    // The loop left this row open (its button gone): close it first.
    click_and_draw(cx, &ws, "OpenCode Go", (1440., 1200.));
    assert!(
        cx.debug_bounds("reader-right-OpenCodeGo").is_some(),
        "the refused row carries its right button"
    );
    click_and_draw(cx, &ws, "reader-right-OpenCodeGo", (1440., 1200.));
    let (editing, key_provider) = cx.update(|_, app| {
        let ui = app.global::<crate::delu_settings::ReaderUi>();
        (ui.editing, ui.key_provider)
    });
    assert_eq!(
        (editing, key_provider),
        (true, Some(Provider::OpenCodeGo)),
        "Replace key opened the refused row's field"
    );
    assert_eq!(
        crate::settings::prefs().reader.provider,
        Provider::Anthropic,
        "opening the refused row's field switched nothing"
    );
    // A saved key whose check never ran is ready, as its row says (Connected): the button is
    // Use, which needs nothing but the record, and it switches (Try again belongs to a check
    // that ran and could not finish).
    click_and_draw(cx, &ws, "reader-right-OpenCode", (1440., 1200.));
    cx.run_until_parked();
    draw(cx, &ws, (1440., 1200.));
    assert_eq!(
        crate::settings::prefs().reader.provider,
        Provider::OpenCode,
        "Use on the unchecked saved key switched to it"
    );
}

/// A pasted key saves at once and is never readable: the field shows
/// only the hint afterwards; the key itself is in no drawn text, no
/// accessibility tree, no Debug output and no prefs. Undo after the
/// save brings nothing back.
#[gpui::test]
fn pasted_key_saves_at_once_and_is_never_shown(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&[
        "sk-failed-save-7777",
        "sk-pasted-secret-9999",
        "sk-quoted-4321",
    ]);
    use crate::delu_settings::Provider;
    const KEY: &str = "sk-pasted-secret-9999";
    let (ws, cx) = open_with_text(cx, &long_note());
    // Consent given: a first key comes into use at once and then asks for it in a sheet, whose
    // scrim would take the click this test makes on the field.
    confirm_consent();
    draw(cx, &ws, (1440., 1200.));
    ws.update(cx, |w, cx| w.open_settings(Page::Reader, cx));
    draw(cx, &ws, (1440., 1200.));
    draw(cx, &ws, (1440., 1200.));
    click_and_draw(cx, &ws, "OpenAI", (1440., 1200.));
    click_and_draw(cx, &ws, "reader-key", (1440., 1200.));
    cx.write_to_clipboard(gpui::ClipboardItem::new_string(KEY.to_string()));
    cx.simulate_keystrokes("cmd-v");
    cx.run_until_parked();
    draw(cx, &ws, (1440., 1200.));
    let secrets = cx.update(|_, app| crate::delu_settings::secrets(app));
    assert_eq!(
        crate::delu_settings::resolve_key(&secrets, Provider::OpenAi)
            .map(|v| v.expose().to_owned())
            .as_deref(),
        Some(KEY),
        "the pasted key saved at once, for the row on screen"
    );
    assert_eq!(
        crate::settings::prefs().reader.key_hint(Provider::OpenAi),
        Some(crate::delu_settings::key_hint_for(KEY).as_str()),
        "only the hint is kept in prefs"
    );
    assert_eq!(
        ws.update(cx, |_, cx| Workspace::reader_typed_key_state(cx)),
        (false, String::new()),
        "the field closed empty behind the hint"
    );
    assert!(
        cx.debug_bounds(KEY).is_none(),
        "the key is in no drawn text"
    );
    let prefs = crate::settings::prefs();
    assert!(
        !format!("{:?}", prefs.reader).contains(KEY),
        "the key is in no Debug output"
    );
    if let Some(tree) = cx.update(|window, _| window.debug_a11y_tree_json()) {
        assert!(!tree.contains(KEY), "the key is in no accessibility tree");
    }
    // Surrounding breaks, spaces and quotes are cut off a paste.
    click_and_draw(cx, &ws, "reader-key", (1440., 1200.));
    cx.write_to_clipboard(gpui::ClipboardItem::new_string(
        "  \"sk-quoted-4321\" \n".to_string(),
    ));
    cx.simulate_keystrokes("cmd-v");
    cx.run_until_parked();
    draw(cx, &ws, (1440., 1200.));
    assert_eq!(
        crate::settings::prefs().reader.key_hint(Provider::OpenAi),
        Some(crate::delu_settings::key_hint_for("sk-quoted-4321").as_str()),
        "the quoted paste saved trimmed"
    );
    // Undo after saving brings nothing back into the field.
    click_and_draw(cx, &ws, "reader-key", (1440., 1200.));
    cx.simulate_keystrokes("cmd-z");
    cx.run_until_parked();
    draw(cx, &ws, (1440., 1200.));
    assert_eq!(
        ws.update(cx, |_, cx| Workspace::reader_typed_key_state(cx))
            .1,
        "",
        "undo after saving restored no key"
    );
}

/// Typing by hand draws dots only, and copy from the field gives
/// nothing (the clipboard keeps what it had).
#[gpui::test]
fn typed_key_is_dots_only_and_copy_gives_nothing(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-failed-save-7777", "sk-typed-dots-5555"]);
    use crate::delu_settings::Provider;
    const KEY: &str = "sk-typed-dots-5555";
    let (ws, cx) = open_with_text(cx, &long_note());
    draw(cx, &ws, (1440., 1200.));
    ws.update(cx, |w, cx| w.open_settings(Page::Reader, cx));
    draw(cx, &ws, (1440., 1200.));
    draw(cx, &ws, (1440., 1200.));
    click_and_draw(cx, &ws, "OpenAI", (1440., 1200.));
    click_and_draw(cx, &ws, "reader-key", (1440., 1200.));
    cx.simulate_input(KEY);
    cx.run_until_parked();
    draw(cx, &ws, (1440., 1200.));
    assert_eq!(
        ws.update(cx, |_, cx| Workspace::reader_typed_key_state(cx)),
        (true, KEY.to_owned()),
        "the field holds the typed key (dots on screen)"
    );
    assert!(
        cx.debug_bounds(KEY).is_none(),
        "typed characters are in no drawn text"
    );
    if let Some(tree) = cx.update(|window, _| window.debug_a11y_tree_json()) {
        assert!(!tree.contains(KEY), "typed key is in no accessibility tree");
        assert!(
            tree.contains("Key entered"),
            "the screen reader hears that a key was entered, not the key"
        );
    }
    cx.write_to_clipboard(gpui::ClipboardItem::new_string("clip-sentinel".to_string()));
    cx.simulate_keystrokes("cmd-a");
    cx.simulate_keystrokes("cmd-c");
    cx.run_until_parked();
    let clip = cx.update(|_, app| {
        app.read_from_clipboard()
            .and_then(|i| i.text())
            .unwrap_or_default()
    });
    assert_eq!(
        clip, "clip-sentinel",
        "copy from the key field gave nothing"
    );
    let secrets = cx.update(|_, app| crate::delu_settings::secrets(app));
    assert!(
        crate::delu_settings::resolve_key(&secrets, Provider::OpenAi).is_none(),
        "typing alone saved nothing"
    );
}

/// A paste that is not one key token (spaces inside, several lines) is
/// not saved and not shown: the refusal line names why.
#[gpui::test]
fn invalid_paste_is_refused_and_never_shown(cx: &mut TestAppContext) {
    use crate::delu_settings::Provider;
    let (ws, cx) = open_with_text(cx, &long_note());
    draw(cx, &ws, (1440., 1200.));
    ws.update(cx, |w, cx| w.open_settings(Page::Reader, cx));
    draw(cx, &ws, (1440., 1200.));
    draw(cx, &ws, (1440., 1200.));
    click_and_draw(cx, &ws, "OpenAI", (1440., 1200.));
    click_and_draw(cx, &ws, "reader-key", (1440., 1200.));
    cx.write_to_clipboard(gpui::ClipboardItem::new_string(
        "two words\nand a second line".to_string(),
    ));
    cx.simulate_keystrokes("cmd-v");
    cx.run_until_parked();
    draw(cx, &ws, (1440., 1200.));
    assert!(
        cx.debug_bounds("That doesn't look like a key").is_some(),
        "the refusal line is drawn"
    );
    let secrets = cx.update(|_, app| crate::delu_settings::secrets(app));
    assert!(
        crate::delu_settings::resolve_key(&secrets, Provider::OpenAi).is_none(),
        "the invalid paste saved nothing"
    );
    assert_eq!(
        ws.update(cx, |_, cx| Workspace::reader_typed_key_state(cx))
            .1,
        "",
        "the invalid paste left the field empty"
    );
}

/// A failed save keeps the key in the field as dots, with Try again;
/// the retry saves it.
#[gpui::test]
fn failed_save_keeps_the_dots_and_try_again_saves(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-failed-save-7777"]);
    use crate::delu_settings::Provider;
    const KEY: &str = "sk-failed-save-7777";
    let (ws, cx) = open_with_text(cx, &long_note());
    draw(cx, &ws, (1440., 1200.));
    ws.update(cx, |w, cx| w.open_settings(Page::Reader, cx));
    draw(cx, &ws, (1440., 1200.));
    draw(cx, &ws, (1440., 1200.));
    click_and_draw(cx, &ws, "OpenAI", (1440., 1200.));
    click_and_draw(cx, &ws, "reader-key", (1440., 1200.));
    cx.simulate_input(KEY);
    cx.run_until_parked();
    // The store refused the save (planted flag; the retry path is real):
    // the dots stay in the field with Try again.
    cx.update(|_, app| {
        app.global_mut::<crate::delu_settings::ReaderUi>()
            .store_failed = true;
    });
    draw(cx, &ws, (1440., 1200.));
    assert!(
        cx.debug_bounds("This key was not saved.").is_some(),
        "the failed-save line is drawn"
    );
    assert!(
        cx.debug_bounds("reader-paste").is_none(),
        "one save button only: the status line's Try again, not Connect and use too"
    );
    assert!(
        cx.debug_bounds("Key kept until you quit").is_none()
            && cx.debug_bounds("Key stays in the keychain").is_none(),
        "no keeping fact line contradicts the failed save"
    );
    assert_eq!(
        ws.update(cx, |_, cx| Workspace::reader_typed_key_state(cx))
            .1,
        KEY,
        "the key stayed in the field (as dots)"
    );
    assert!(
        cx.debug_bounds(KEY).is_none(),
        "…and still never drawn readable"
    );
    click_and_draw(cx, &ws, "reader-check-retry", (1440., 1200.));
    let secrets = cx.update(|_, app| crate::delu_settings::secrets(app));
    assert_eq!(
        crate::delu_settings::resolve_key(&secrets, Provider::OpenAi)
            .map(|v| v.expose().to_owned())
            .as_deref(),
        Some(KEY),
        "Try again saved the kept key"
    );
}

/// Regression test: removing a key that is not in use must not turn
/// the privacy block into a nothing-connected block while a local
/// server is in use; the block follows the provider in use.
#[gpui::test]
fn removing_another_key_keeps_the_local_privacy_line(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-openai-0000000000"]);
    use crate::delu_settings::Provider;
    let (ws, cx) = open_with_text(cx, &long_note());
    draw(cx, &ws, (1440., 2400.));
    ws.update(cx, |w, cx| w.open_settings(Page::Reader, cx));
    draw(cx, &ws, (1440., 2400.));
    draw(cx, &ws, (1440., 2400.));
    cx.update(|_, app| {
        crate::delu_settings::seed_local_probe(
            app,
            Some(delu_llm::DiscoveredLocalServer {
                kind: delu_llm::LocalServerKind::Ollama,
                root: delu_llm::OLLAMA_ROOT.into(),
                models: vec![delu_llm::LocalModelInfo {
                    id: "qwen3:4b".into(),
                    size_bytes: None,
                    context_length: None,
                    chat: None,
                }],
                online: Vec::new(),
            }),
        );
        crate::delu_settings::save_test_key(app, Provider::OpenAi, "sk-openai-0000000000");
    });
    ws.update(cx, |w, cx| {
        w.set_pref(
            |p| {
                p.reader.pick_provider(Provider::OnThisComputer);
                p.reader.set_model_for(Provider::OnThisComputer, "qwen3:4b");
                p.reader.local_kind = crate::delu_settings::LocalKind::Ollama;
            },
            cx,
        );
    });
    draw(cx, &ws, (1440., 2400.));
    click_and_draw(cx, &ws, "OpenAI", (1440., 2400.));
    click_and_draw(cx, &ws, "reader-remove", (1440., 2400.));
    click_and_draw(cx, &ws, "reader-remove-yes", (1440., 2400.));
    assert_eq!(
        crate::settings::prefs().reader.provider,
        Provider::OnThisComputer,
        "local stayed in use"
    );
    click_and_draw(cx, &ws, "reader-advanced", (1440., 2400.));
    assert!(
        cx.debug_bounds("The paragraphs Delu checks go to Ollama, on this computer.")
            .is_some(),
        "the privacy block still follows the local provider in use"
    );
    assert!(
        cx.debug_bounds("Nothing is sent.").is_none(),
        "no nothing-connected line replaced it"
    );
}

/// The header Delu mark carries the in-use sentence as its hint (and
/// screen-reader label) while a provider is in use, and none at all
/// when nothing is.
#[gpui::test]
fn header_mark_carries_the_in_use_sentence(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    use crate::delu_settings::Provider;
    let (ws, cx) = open_with_text(cx, &long_note());
    draw(cx, &ws, (1440., 1200.));
    assert!(
        cx.debug_bounds("reader-mark-tip").is_none(),
        "nothing in use: the mark carries no hint"
    );
    ready_remote(&ws, cx);
    super::mock_bridge(&ws, cx);
    cx.update(|_, app| {
        crate::delu_settings::seed_test_key_check(
            app,
            Provider::Anthropic,
            crate::delu_settings::KeyCheck::Works("claude-sonnet-5-5".into()),
        );
    });
    ws.update(cx, |w, cx| {
        w.set_pref(
            |p| {
                p.reader
                    .set_model_for(Provider::Anthropic, "claude-sonnet-5-5")
            },
            cx,
        );
    });
    draw(cx, &ws, (1440., 1200.));
    draw(cx, &ws, (1440., 1200.));
    assert!(
        cx.debug_bounds("reader-mark-tip").is_some(),
        "in use: the mark carries the hint"
    );
    if let Some(tree) = cx.update(|window, _| window.debug_a11y_tree_json()) {
        assert!(
            tree.contains("Delu uses Anthropic with Claude Sonnet 5.5"),
            "the mark's label is the sentence"
        );
    }
}

/// Review H1: the check generation never goes back. Removing a key bumps
/// it (never removes it), so a stale in-flight answer can never match the
/// next key's generation and land as its answer.
#[gpui::test]
fn removing_a_key_never_resets_the_check_generation(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-ant-test-0000", "sk-ant-test-1111"]);
    use crate::delu_settings::Provider;
    let (ws, cx) = open_with_text(cx, &long_note());
    draw(cx, &ws, (1440., 1200.));
    cx.update(|_, app| {
        crate::delu_settings::save_test_key(app, Provider::Anthropic, "sk-ant-test-0000");
    });
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.reader.provider = Provider::Anthropic, cx);
        w.open_settings(Page::Reader, cx);
    });
    draw(cx, &ws, (1440., 1200.));
    ws.update(cx, |w, cx| {
        w.reader_start_key_check(Provider::Anthropic, cx)
    });
    let gen_of = |cx: &mut VisualTestContext| {
        cx.update(|_, app| {
            app.global::<crate::delu_settings::ReaderUi>()
                .check_gens
                .get(&Provider::Anthropic)
                .copied()
        })
    };
    let before = gen_of(cx).expect("a check is running");
    // Remove the key through the row's own buttons.
    click_and_draw(cx, &ws, "reader-remove", (1440., 1200.));
    click_and_draw(cx, &ws, "reader-remove-yes", (1440., 1200.));
    let after_remove = gen_of(cx).expect("the generation survives removal");
    assert!(
        after_remove > before,
        "removing the key raised the generation ({before} -> {after_remove}), never reset it"
    );
    // A new key's check continues upward, never back to a stale answer's number.
    cx.update(|_, app| {
        crate::delu_settings::save_test_key(app, Provider::Anthropic, "sk-ant-test-1111");
    });
    ws.update(cx, |w, cx| {
        w.reader_start_key_check(Provider::Anthropic, cx)
    });
    let after_resave = gen_of(cx).expect("the new check runs");
    assert!(after_resave > after_remove, "generations only ever rise");
}

/// Review H3: Undo restores provider, model picks, consent answers and
/// pending marks exactly as they stood, and never opens the consent
/// sheet. Removing the switched-to key takes the toast offer away.
#[gpui::test]
fn undo_restores_the_exact_prior_state_and_dies_with_its_key(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-openai-0000000000", "sk-test-000000000000"]);
    use crate::delu_settings::{KeyCheck, Provider};
    let (ws, cx) = open_with_text(cx, &long_note());
    draw(cx, &ws, (1280., 1200.));
    ready_remote(&ws, cx);
    // Consent turns on below: the mock bridge must be in before any
    // automatic paragraph check can fire a real send.
    super::mock_bridge(&ws, cx);
    cx.update(|_, app| {
        crate::delu_settings::save_test_key(app, Provider::OpenAi, "sk-openai-0000000000");
    });
    ws.update(cx, |w, cx| w.open_settings(Page::Reader, cx));
    draw(cx, &ws, (1280., 1200.));
    cx.update(|_, app| {
        crate::delu_settings::seed_test_key_check(
            app,
            Provider::Anthropic,
            KeyCheck::Works("claude-sonnet-5-5".into()),
        );
        crate::delu_settings::seed_test_key_check(
            app,
            Provider::OpenAi,
            KeyCheck::Works("gpt-6.1-terra".into()),
        );
    });
    draw(cx, &ws, (1280., 1200.));
    // After the seeds (which stamp their Works models): a distinct
    // Anthropic pick to restore to, a stale-version yes, and a pending
    // mark the switch's snapshot must carry.
    ws.update(cx, |w, cx| {
        cx.global_mut::<crate::delu_settings::ReaderUi>()
            .pending_activate
            .insert(Provider::OpenAi);
        w.set_pref(
            |p| {
                p.reader.consent_once = true;
                p.reader.consent_version = 0;
                p.reader
                    .set_model_for(Provider::Anthropic, "claude-haiku-5-5");
                p.reader.set_model_for(Provider::OpenAi, "gpt-6.1-terra");
            },
            cx,
        );
    });
    draw(cx, &ws, (1280., 1200.));
    // Switch Anthropic -> OpenAI by the row's Use.
    click_and_draw(cx, &ws, "OpenAI", (1280., 1200.));
    click_and_draw(cx, &ws, "OpenAI", (1280., 1200.));
    click_and_draw(cx, &ws, "reader-right-OpenAi", (1280., 1200.));
    assert_eq!(crate::settings::prefs().reader.provider, Provider::OpenAi);
    // The toast's Undo: exact restore, no sheet.
    let clicked = cx.update(|window, cx| crate::design::toast::click_action(window, cx, "Undo"));
    assert!(clicked, "the switch toast offers Undo");
    cx.run_until_parked();
    draw(cx, &ws, (1280., 1200.));
    let prefs = crate::settings::prefs().reader;
    assert_eq!(prefs.provider, Provider::Anthropic, "provider restored");
    assert_eq!(
        prefs.remembered_model(Provider::Anthropic),
        "claude-haiku-5-5",
        "the model pick is restored exactly, not the seeded Works model"
    );
    assert_eq!(
        prefs.remembered_model(Provider::OpenAi),
        "gpt-6.1-terra",
        "the other provider's pick is untouched"
    );
    assert_eq!(prefs.consent_version, 0, "consent answers restored exactly");
    assert!(prefs.consent_once);
    assert!(
        cx.update(|_, app| app
            .global::<crate::delu_settings::ReaderUi>()
            .pending_activate
            .contains(&Provider::OpenAi)),
        "the pending mark is restored exactly"
    );
    assert!(
        cx.debug_bounds("consent-sheet").is_none(),
        "Undo never opens the consent sheet for a provider in use before"
    );
    // Switch again, then remove the switched-to key: the offer dies with it.
    click_and_draw(cx, &ws, "OpenAI", (1280., 1200.));
    click_and_draw(cx, &ws, "OpenAI", (1280., 1200.));
    click_and_draw(cx, &ws, "reader-right-OpenAi", (1280., 1200.));
    assert_eq!(crate::settings::prefs().reader.provider, Provider::OpenAi);
    let generation = cx.update(|_, app| app.global::<crate::delu_settings::ReaderUi>().switch_gen);
    click_and_draw(cx, &ws, "reader-remove", (1280., 1200.));
    click_and_draw(cx, &ws, "reader-remove-yes", (1280., 1200.));
    assert_eq!(
        crate::settings::prefs().reader.provider,
        Provider::NotConnected,
        "removing the key in use leaves nothing in use"
    );
    assert!(
        cx.update(|_, app| app
            .global::<crate::delu_settings::ReaderUi>()
            .switch_undo
            .is_none()),
        "the Undo offer died with its key"
    );
    ws.update(cx, |w, cx| w.reader_undo_switch(generation, cx));
    assert_eq!(
        crate::settings::prefs().reader.provider,
        Provider::NotConnected,
        "the dead offer cannot bring the removed key's switch back"
    );
}

/// Review round 2: while the Undo message is up, removing the previous
/// provider's key (any provider) ends the offer at once, and the new
/// provider stays in use.
#[gpui::test]
fn undo_offer_dies_when_the_previous_key_is_removed(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-openai-0000000000", "sk-test-000000000000"]);
    use crate::delu_settings::{KeyCheck, Provider};
    let (ws, cx) = open_with_text(cx, &long_note());
    draw(cx, &ws, (1280., 2400.));
    ready_remote(&ws, cx);
    // consent already given, so the switch is announced by its toast (and Undo), not the sheet
    ws.update(cx, |w, cx| w.set_pref(|p| p.reader.consent_once = true, cx));
    super::mock_bridge(&ws, cx);
    cx.update(|_, app| {
        crate::delu_settings::save_test_key(app, Provider::OpenAi, "sk-openai-0000000000");
    });
    ws.update(cx, |w, cx| w.open_settings(Page::Reader, cx));
    draw(cx, &ws, (1280., 2400.));
    cx.update(|_, app| {
        crate::delu_settings::seed_test_key_check(
            app,
            Provider::Anthropic,
            KeyCheck::Works("claude-sonnet-5-5".into()),
        );
        crate::delu_settings::seed_test_key_check(
            app,
            Provider::OpenAi,
            KeyCheck::Works("gpt-6.1-terra".into()),
        );
    });
    draw(cx, &ws, (1280., 2400.));
    click_and_draw(cx, &ws, "OpenAI", (1280., 2400.));
    click_and_draw(cx, &ws, "OpenAI", (1280., 2400.));
    click_and_draw(cx, &ws, "reader-right-OpenAi", (1280., 2400.));
    assert_eq!(crate::settings::prefs().reader.provider, Provider::OpenAi);
    assert!(
        cx.update(|_, app| app
            .global::<crate::delu_settings::ReaderUi>()
            .switch_undo
            .is_some()),
        "the Undo offer is up"
    );
    // Remove the previous provider's key (not the one in use): open its
    // row, then Remove, then yes. The first click after the switch's
    // deferred sentence focus is swallowed in the harness: prime with
    // the More row first (the pattern at the switch-back test above).
    click_and_draw(cx, &ws, "reader-advanced", (1440., 2400.));
    click_and_draw(cx, &ws, "Anthropic", (1440., 2400.));
    click_and_draw(cx, &ws, "reader-remove", (1440., 2400.));
    click_and_draw(cx, &ws, "reader-remove-yes", (1440., 2400.));
    assert!(
        cx.update(|_, app| app
            .global::<crate::delu_settings::ReaderUi>()
            .switch_undo
            .is_none()),
        "removing any key ends the Undo offer at once"
    );
    // The dismissal animates out over a few frames.
    draw(cx, &ws, (1280., 2400.));
    draw(cx, &ws, (1280., 2400.));
    assert!(
        !cx.update(|window, cx| crate::design::toast::click_action(window, cx, "Undo")),
        "the toast's Undo is gone with the offer"
    );
    assert_eq!(
        crate::settings::prefs().reader.provider,
        Provider::OpenAi,
        "the new provider stays in use"
    );
}

/// Review round 2: same rule for ChatGPT signed out behind the offer.
#[gpui::test]
fn undo_offer_dies_when_chatgpt_signs_out(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["chatgpt-token-test", "sk-ant-test-0000"]);
    use crate::delu_settings::{KeyCheck, Provider};
    let (ws, cx) = open_with_text(cx, &long_note());
    draw(cx, &ws, (1280., 1200.));
    super::mock_bridge(&ws, cx);
    cx.update(|_, app| {
        crate::delu_settings::save_test_key(app, Provider::Anthropic, "sk-ant-test-0000");
        // A token on file makes ChatGPT count as signed in / in use.
        crate::delu_settings::save_test_key(app, Provider::ChatGpt, "chatgpt-token-test");
    });
    ws.update(cx, |w, cx| {
        w.set_pref(
            |p| {
                p.reader.provider = Provider::ChatGpt;
                p.reader.consent_once = true;
                p.reader.consent_version = 1;
            },
            cx,
        );
        w.open_settings(Page::Reader, cx);
    });
    draw(cx, &ws, (1280., 1200.));
    // ReaderUi exists once the settings page has rendered.
    cx.update(|_, _| {
        let mut prefs = crate::settings::prefs();
        prefs.reader.chatgpt_signin = Some(crate::delu_settings::ChatGptSignIn {
            account: "tester@example.com".into(),
            free: false,
        });
        crate::settings::set_prefs_for_test(prefs);
    });
    draw(cx, &ws, (1280., 1200.));
    cx.update(|_, app| {
        crate::delu_settings::seed_test_key_check(
            app,
            Provider::Anthropic,
            KeyCheck::Works("claude-sonnet-5-5".into()),
        );
    });
    draw(cx, &ws, (1280., 1200.));
    // Switch ChatGPT -> Anthropic: look at its row then close it (set
    // directly; tile clicks are covered by other tests), then Use.
    cx.update(|_, app| {
        app.global_mut::<crate::delu_settings::ReaderUi>().viewed = Some(Provider::Anthropic);
    });
    draw(cx, &ws, (1280., 1200.));
    cx.update(|_, app| {
        app.global_mut::<crate::delu_settings::ReaderUi>().viewed = None;
    });
    draw(cx, &ws, (1280., 1200.));
    // Prime the harness's swallowed first click (see above), then Use.
    click_and_draw(cx, &ws, "reader-advanced", (1280., 1200.));
    click_and_draw(cx, &ws, "reader-right-Anthropic", (1280., 1200.));
    assert_eq!(
        crate::settings::prefs().reader.provider,
        Provider::Anthropic
    );
    assert!(
        cx.update(|_, app| app
            .global::<crate::delu_settings::ReaderUi>()
            .switch_undo
            .is_some()),
        "the Undo offer is up"
    );
    // Sign ChatGPT out behind the offer: look at its row (set directly).
    cx.update(|_, app| {
        app.global_mut::<crate::delu_settings::ReaderUi>().viewed = Some(Provider::ChatGpt);
    });
    draw(cx, &ws, (1280., 1200.));
    click_and_draw(cx, &ws, "reader-signin", (1280., 1200.));
    assert!(
        cx.update(|_, app| app
            .global::<crate::delu_settings::ReaderUi>()
            .switch_undo
            .is_none()),
        "signing out ends the Undo offer at once"
    );
    assert_eq!(
        crate::settings::prefs().reader.provider,
        Provider::Anthropic,
        "the new provider stays in use"
    );
}

/// Review round 2: replacing the previous provider's key behind the
/// offer ends it too.
#[gpui::test]
fn undo_offer_dies_when_the_previous_key_is_replaced(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&[
        "sk-ant-replacement-2222",
        "sk-openai-0000000000",
        "sk-test-000000000000",
    ]);
    use crate::delu_settings::{KeyCheck, Provider};
    let (ws, cx) = open_with_text(cx, &long_note());
    draw(cx, &ws, (1280., 1200.));
    ready_remote(&ws, cx);
    // consent already given, so the switch is announced by its toast (and Undo), not the sheet
    ws.update(cx, |w, cx| w.set_pref(|p| p.reader.consent_once = true, cx));
    super::mock_bridge(&ws, cx);
    cx.update(|_, app| {
        crate::delu_settings::save_test_key(app, Provider::OpenAi, "sk-openai-0000000000");
    });
    ws.update(cx, |w, cx| w.open_settings(Page::Reader, cx));
    draw(cx, &ws, (1280., 1200.));
    cx.update(|_, app| {
        crate::delu_settings::seed_test_key_check(
            app,
            Provider::Anthropic,
            KeyCheck::Works("claude-sonnet-5-5".into()),
        );
        crate::delu_settings::seed_test_key_check(
            app,
            Provider::OpenAi,
            KeyCheck::Works("gpt-6.1-terra".into()),
        );
    });
    draw(cx, &ws, (1280., 1200.));
    click_and_draw(cx, &ws, "OpenAI", (1280., 1200.));
    click_and_draw(cx, &ws, "OpenAI", (1280., 1200.));
    click_and_draw(cx, &ws, "reader-right-OpenAi", (1280., 1200.));
    assert_eq!(crate::settings::prefs().reader.provider, Provider::OpenAi);
    assert!(
        cx.update(|_, app| app
            .global::<crate::delu_settings::ReaderUi>()
            .switch_undo
            .is_some()),
        "the Undo offer is up"
    );
    ws.update(cx, |w, cx| {
        w.reader_save_key(Provider::Anthropic, "sk-ant-replacement-2222", cx)
    });
    draw(cx, &ws, (1280., 1200.));
    assert!(
        cx.update(|_, app| app
            .global::<crate::delu_settings::ReaderUi>()
            .switch_undo
            .is_none()),
        "replacing any key ends the Undo offer at once"
    );
    assert_eq!(
        crate::settings::prefs().reader.provider,
        Provider::OpenAi,
        "the new provider stays in use"
    );
}

/// Review round 2, second guard: forget() lands in the same moment as
/// the Undo press (applied straight to prefs, past the mutation sites).
/// The press must do nothing: consent stays cleared and nothing is sent.
#[gpui::test]
fn forget_then_undo_in_the_same_moment_sends_nothing(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-openai-0000000000", "sk-test-000000000000"]);
    use crate::delu_settings::{KeyCheck, Provider};
    let (ws, cx) = open_with_text(cx, &long_note());
    draw(cx, &ws, (1280., 1200.));
    ready_remote(&ws, cx);
    let mock = super::fake_bridge_http(&ws, cx).0;
    cx.update(|_, app| {
        crate::delu_settings::save_test_key(app, Provider::OpenAi, "sk-openai-0000000000");
    });
    ws.update(cx, |w, cx| {
        w.set_pref(
            |p| {
                p.reader.consent_once = true;
                p.reader.consent_version = 1;
            },
            cx,
        );
        w.open_settings(Page::Reader, cx);
    });
    draw(cx, &ws, (1280., 1200.));
    cx.update(|_, app| {
        crate::delu_settings::seed_test_key_check(
            app,
            Provider::Anthropic,
            KeyCheck::Works("claude-sonnet-5-5".into()),
        );
        crate::delu_settings::seed_test_key_check(
            app,
            Provider::OpenAi,
            KeyCheck::Works("gpt-6.1-terra".into()),
        );
    });
    draw(cx, &ws, (1280., 1200.));
    click_and_draw(cx, &ws, "OpenAI", (1280., 1200.));
    click_and_draw(cx, &ws, "OpenAI", (1280., 1200.));
    click_and_draw(cx, &ws, "reader-right-OpenAi", (1280., 1200.));
    assert_eq!(crate::settings::prefs().reader.provider, Provider::OpenAi);
    let calls_before = mock.calls();
    // forget() lands, then the Undo action is pressed in the same frame.
    ws.update(cx, |w, cx| w.set_pref(|p| p.reader.forget(), cx));
    let clicked = cx.update(|window, cx| crate::design::toast::click_action(window, cx, "Undo"));
    assert!(clicked, "the toast was still up when the press landed");
    cx.run_until_parked();
    draw(cx, &ws, (1280., 1200.));
    let prefs = crate::settings::prefs().reader;
    assert_eq!(
        prefs.provider,
        Provider::OpenAi,
        "nothing was switched back"
    );
    assert!(
        !prefs.consent_once && prefs.consent_version == 0,
        "a cleared yes is never restored by Undo"
    );
    assert_eq!(mock.calls(), calls_before, "nothing was sent");
}

/// Review L2: an empty text is never saved as a key, and the retry button
/// after a failed remove removes again (it does not save the empty field).
#[gpui::test]
fn retry_after_a_failed_remove_removes_and_empty_is_never_saved(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    use crate::delu_settings::Provider;
    let (ws, cx) = open_with_text(cx, &long_note());
    draw(cx, &ws, (1280., 1200.));
    ready_remote(&ws, cx);
    ws.update(cx, |w, cx| w.open_settings(Page::Reader, cx));
    draw(cx, &ws, (1280., 1200.));
    // An empty save is a no-op: the key on file stays.
    ws.update(cx, |w, cx| w.reader_save_key(Provider::Anthropic, "", cx));
    assert!(
        cx.update(|_, app| {
            let ui = app.global::<crate::delu_settings::ReaderUi>();
            crate::delu_settings::resolve_key(&ui.secrets, Provider::Anthropic).is_some()
        }),
        "an empty text never saves (and so never deletes) the key"
    );
    // Simulate the failed remove: store_failed stands, the field is empty
    // (a successful save cleared it), the key is still on file.
    cx.update(|_, app| {
        app.global_mut::<crate::delu_settings::ReaderUi>()
            .store_failed = true;
    });
    draw(cx, &ws, (1280., 1200.));
    assert!(
        cx.debug_bounds("reader-check-retry").is_some(),
        "the failed state offers its one retry button"
    );
    click_and_draw(cx, &ws, "reader-check-retry", (1280., 1200.));
    assert!(
        !cx.update(|_, app| {
            let ui = app.global::<crate::delu_settings::ReaderUi>();
            crate::delu_settings::resolve_key(&ui.secrets, Provider::Anthropic).is_some()
        }),
        "retry after a failed remove removed the key"
    );
    assert_eq!(
        crate::settings::prefs().reader.provider,
        Provider::NotConnected,
        "the key was in use: nothing is in use now"
    );
    assert!(
        crate::settings::prefs()
            .reader
            .key_hint(Provider::Anthropic)
            .is_none(),
        "the hint went with the key (no empty hint stored)"
    );
}

/// Review L5: the clipboard button cleans exactly like a paste into the
/// field, and says so plainly when the clipboard holds no key.
#[gpui::test]
fn the_clipboard_button_cleans_like_a_paste(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-quoted-key-9876"]);
    use crate::delu_settings::Provider;
    let (ws, cx) = open_with_text(cx, &long_note());
    // Consent given: a first key comes into use at once and then asks for it in a sheet, whose
    // scrim would take the click this test makes on the button.
    confirm_consent();
    draw(cx, &ws, (1280., 1200.));
    ws.update(cx, |w, cx| w.open_settings(Page::Reader, cx));
    draw(cx, &ws, (1280., 1200.));
    click_and_draw(cx, &ws, "OpenAI", (1280., 1200.));
    // A quoted key on the clipboard: quotes cut away, the key itself saved.
    cx.update(|_, app| {
        app.write_to_clipboard(gpui::ClipboardItem::new_string(
            "  \"sk-quoted-key-9876\"  ".to_owned(),
        ));
    });
    click_and_draw(cx, &ws, "reader-paste", (1280., 1200.));
    let hint = crate::settings::prefs()
        .reader
        .key_hint(Provider::OpenAi)
        .unwrap_or_default()
        .to_owned();
    assert!(
        hint.ends_with("9876"),
        "the cleaned key was saved (quotes cut): hint {hint:?}"
    );
    // Dirty clipboard text is not a key: refused plainly, nothing saved over.
    cx.update(|_, app| {
        app.write_to_clipboard(gpui::ClipboardItem::new_string("two words here".to_owned()));
    });
    click_and_draw(cx, &ws, "reader-paste", (1280., 1200.));
    assert!(
        cx.debug_bounds("That doesn't look like a key").is_some(),
        "a dirty clipboard is refused in plain words"
    );
    // An empty clipboard says so plainly too.
    cx.update(|_, app| {
        app.write_to_clipboard(gpui::ClipboardItem::new_string(String::new()));
    });
    click_and_draw(cx, &ws, "reader-paste", (1280., 1200.));
    assert!(
        cx.debug_bounds("Nothing to paste. Copy the key first.")
            .is_some(),
        "an empty clipboard is named plainly"
    );
}

/// Item 8: Tab reaches every control of the Delu AI page in page order, each
/// stop reports a box, and the page scrolls that box inside the fold so its
/// ring is never drawn off-screen. More is open so its controls count too.
#[gpui::test]
fn tab_walk_keeps_every_stop_in_the_fold(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    use crate::delu_settings::Provider;
    let (ws, cx) = open_with_text(cx, &long_note());
    ws.update(cx, |w, cx| {
        w.set_pref(
            |p| {
                p.reader.provider = Provider::NotConnected;
                p.reader.model.clear();
            },
            cx,
        );
        w.open_settings(Page::Reader, cx);
    });
    draw(cx, &ws, (1440., 900.));
    ready_remote(&ws, cx);
    draw(cx, &ws, (1440., 900.));
    if consent_open(&ws, cx) {
        ws.update(cx, |w, cx| w.consent_dismiss(cx));
    }
    // More open: its controls are part of the page's order.
    let more = cx.debug_bounds("reader-advanced").expect("the More row");
    cx.simulate_click(more.center(), gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    // A row's key field open: the text field is a stop too, and it must show
    // its own visible edge like every other control.
    let add = cx
        .debug_bounds("reader-right-OpenAi")
        .expect("the OpenAI row's Add key");
    cx.simulate_click(add.center(), gpui::Modifiers::none());
    draw(cx, &ws, (1440., 900.));
    let viewport = gpui::Bounds {
        origin: gpui::point(px(0.), px(0.)),
        size: gpui::size(px(1440.), px(900.)),
    };
    // The page's own stops, in order: named by the selector whose reported
    // box is theirs. Chrome outside the page comes first in the window's
    // order and is skipped until the page is reached.
    let ids: &[&str] = &[
        "reader-model",
        "reader-status-review",
        "reader-status-replace",
        "reader-status-leaves",
        "reader-right-OpenAi",
        "reader-right-Anthropic",
        "reader-right-OpenCode",
        "reader-right-OnThisComputer",
        "reader-cadence-paragraph",
        "reader-cadence-five",
        "reader-cadence-ask",
        "reader-on-save",
        "reader-advanced",
        "reader-battery",
        "reader-kind-0",
        "reader-kind-4",
        "reader-cap-less",
        "reader-cap-more",
        "reader-less",
        "reader-more",
        "privacy-guide",
        "privacy-forget",
        "search-meaning",
    ];
    let mut walk: Vec<String> = Vec::new();
    let mut on_page = false;
    for step in 0..80 {
        cx.simulate_keystrokes("tab");
        cx.run_until_parked();
        draw(cx, &ws, (1440., 900.));
        let bounds = cx.update(|window, cx| {
            let focused = window.focused(cx);
            focused.as_ref().and_then(crate::design::focus::bounds_of)
        });
        let ring = cx.debug_bounds("focus-ring");
        let named = bounds.and_then(|b| ids.iter().find(|id| cx.debug_bounds(id) == Some(b)));
        if named == Some(&"reader-model") {
            if on_page {
                break;
            }
            on_page = true;
        }
        let in_fold = bounds.is_some_and(|b| {
            b.top() >= viewport.top()
                && b.bottom() <= viewport.bottom()
                && b.left() >= viewport.left()
                && b.right() <= viewport.right()
        });
        walk.push(format!(
            "#{step} {} bounds={} in_fold={in_fold} ring={}",
            named.map_or("unnamed".to_owned(), |n| n.to_string()),
            bounds.map_or("none".to_owned(), |b| format!("{b:?}")),
            ring.is_some()
        ));
        if on_page {
            assert!(
                ring.is_some(),
                "every page Tab stop draws its ring\n{}",
                walk.join("\n")
            );
            assert!(
                bounds.is_none() || in_fold,
                "every page Tab stop with a box is inside the fold\n{}",
                walk.join("\n")
            );
        }
    }
}

/// Item 8: the named controls are in the window's Tab order, not just drawn:
/// the cadence is one stop, and the on-save switch and More follow it.
#[gpui::test]
fn tab_order_holds_the_cadence_the_save_switch_and_more(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["g-test-1"]);
    let (ws, cx) = open_with_text(cx, &long_note());
    super::ai_page::connect(&ws, cx);
    ws.update(cx, |w, cx| w.open_settings(Page::Reader, cx));
    draw(cx, &ws, (1440., 2400.));
    let stops = cx.update(|window, _| window.tab_stops());
    for sel in [
        "reader-cadence-paragraph",
        "reader-on-save",
        "reader-advanced",
    ] {
        let b = cx
            .debug_bounds(sel)
            .unwrap_or_else(|| panic!("{sel} is drawn"));
        assert!(
            stops
                .iter()
                .any(|h| crate::design::focus::bounds_of(h) == Some(b)),
            "{sel} is a Tab stop"
        );
    }
}

/// Owner, 20 Dec 2026: when a key coming into use opens the consent sheet, the sheet is the
/// announcement (it names the provider): no "Delu now uses ..." toast sits over its title, and
/// no Undo is left behind. With consent already given the toast speaks alone (the test above).
#[gpui::test]
fn the_consent_sheet_replaces_the_switch_toast(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-openai-0000000000"]);
    use crate::delu_settings::Provider;
    let (ws, cx) = open_with_text(cx, &long_note());
    draw(cx, &ws, (1440., 900.));
    cx.update(|_, app| {
        crate::delu_settings::use_test_secrets(app);
        crate::delu_settings::save_test_key(app, Provider::OpenAi, "sk-openai-0000000000");
    });
    ws.update(cx, |w, cx| w.open_settings(Page::Reader, cx));
    draw(cx, &ws, (1440., 900.));
    ws.update(cx, |w, cx| w.reader_activate(Provider::OpenAi, cx));
    draw(cx, &ws, (1440., 900.));
    assert!(consent_open(&ws, cx), "the key opens the sheet");
    assert!(
        !cx.update(|_, app| crate::design::toast::titles(app))
            .iter()
            .any(|t| t.starts_with("Delu now uses")),
        "no switch toast over the sheet's title"
    );
    assert!(
        !cx.update(|window, app| crate::design::toast::click_action(window, app, "Undo")),
        "no Undo is up"
    );
}

/// The model shown and the model that runs come from one resolver: for every provider that can
/// be in use, with no pick and with a pick, what Settings names is what `reader_choice` hands
/// the run (an empty pick there means the tier map's default, which is what is shown).
#[gpui::test]
fn the_shown_model_is_the_model_that_runs_for_every_provider(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-agree-0000000000000000"]);
    use crate::delu_settings::{Provider, reader_choice, shown_model};
    let (ws, cx) = open_with_text(cx, &long_note());
    draw(cx, &ws, (1440., 900.));
    cx.update(|_, app| crate::delu_settings::use_test_secrets(app));
    let mut covered = 0;
    for p in Provider::ALL {
        if p == Provider::NotConnected
            || p.is_local()
            || p.caps().auth != crate::delu_settings::Auth::ApiKey
        {
            continue;
        }
        cx.update(|_, app| {
            crate::delu_settings::save_test_key(app, p, "sk-agree-0000000000000000")
        });
        for pick in [None, Some("zz-picked-model")] {
            let mut prefs = crate::settings::prefs();
            prefs.reader.pick_provider(p);
            prefs.reader.set_model_for(p, pick.unwrap_or(""));
            crate::settings::set_prefs_for_test(prefs);
            let (shown, missing, choice) = cx.update(|_, app| {
                let prefs = crate::settings::prefs().reader;
                let (shown, missing) = shown_model(app, &prefs, p);
                (shown, missing, reader_choice(app))
            });
            if choice.provider != p {
                continue;
            }
            if missing {
                // A gone pick stays, flagged: the run is handed the same string and refuses it.
                assert_eq!(choice.model, shown, "{p:?}: the flagged pick is the run's");
                continue;
            }
            let run = if choice.model.is_empty() {
                p.kind()
                    .and_then(|k| k.default_model())
                    .unwrap_or_default()
                    .to_owned()
            } else {
                choice.model.clone()
            };
            assert_eq!(shown, run, "{p:?} ({pick:?}): shown and run agree");
            covered += 1;
        }
    }
    assert!(covered >= 8, "the providers covered: {covered}");
}

/// One answer to "which model is shown": the toast, the row's line, the face and the ticked
/// menu row all read `shown_model`, so with no pick it is the provider's default, else its
/// first bundled model, and a live list in another order (or one that adds models) moves it
/// nowhere. A saved pick wins over both.
#[gpui::test]
fn the_shown_model_is_one_answer_the_default_else_the_first_listed(cx: &mut TestAppContext) {
    use crate::delu_settings::{Provider, shown_model};
    let (ws, cx) = open_with_text(cx, &long_note());
    draw(cx, &ws, (1440., 900.));
    ws.update(cx, |w, cx| w.open_settings(Page::Reader, cx));
    draw(cx, &ws, (1440., 900.));
    for p in [
        Provider::Anthropic,
        Provider::OpenAi,
        Provider::OpenRouter,
        Provider::OpenCode,
        Provider::OpenCodeGo,
    ] {
        let want = p
            .kind()
            .and_then(|k| k.default_model())
            .map(str::to_owned)
            .or_else(|| p.models().first().map(|m| (*m).to_owned()))
            .unwrap_or_default();
        let mut prefs = crate::settings::prefs().reader;
        prefs.set_model_for(p, "");
        let none = cx.update(|_, app| shown_model(app, &prefs, p));
        assert_eq!(
            none,
            (want.clone(), false),
            "{p:?}: no pick shows the default"
        );
        // a live list that opens with another model, plus one more
        ws.update(cx, |_, cx| {
            crate::delu_settings::seed_test_live_models(cx, p, &["zz-other-model", "aa-new-model"]);
        });
        let live = cx.update(|_, app| shown_model(app, &prefs, p));
        assert_eq!(live.0, want, "{p:?}: a live list does not move the default");
        // a saved pick wins
        let listed = cx.update(|_, app| {
            p.effective_models(crate::delu_settings::live_models_for(app, p).as_deref(), "")
        });
        let pick = listed.last().expect("a listed model").clone();
        prefs.set_model_for(p, &pick);
        let picked = cx.update(|_, app| shown_model(app, &prefs, p));
        assert_eq!(picked.0, pick, "{p:?}: a saved pick is the one shown");
    }
}

/// Android's largest text size (200 %) on a phone, as a width: the text doubles while the paddings
/// stay, so the room per word is that of a window half as wide. A row title longer than its room goes
/// onto more lines between words (it used to run off the right edge), the version on About breaks where
/// its line ends, and every page's words stay inside the column.
const TEXTS: &[&str] = &[
    "settings-title-text",
    "settings-row-title",
    "settings-row-desc",
    "about-version-text",
];

#[gpui::test]
fn settings_pages_fit_the_largest_text_size(cx: &mut TestAppContext) {
    // the longest kind of version: a plain "0.4.0" fits any line and would prove nothing
    crate::buildinfo::set_display_for_test(Some("0.5.0-alpha.1+20261230T041200Z.0123456789ab"));
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_note(cx);
    // the window stands for the text: half as wide at the usual text size is as much room per word
    // as the phone's width at double size (the test platform cannot set a text scale)
    let phone = (206., 844.);
    draw(cx, &ws, phone);
    let mut over = vec![];
    let line = px(19.5);
    for page in [
        Page::General,
        Page::Appearance,
        Page::Reader,
        Page::Sync,
        Page::About,
    ] {
        ws.update(cx, |w, cx| w.open_settings(page, cx));
        for _ in 0..3 {
            draw(cx, &ws, phone);
        }
        let name = if page == Page::Reader {
            "reader-column"
        } else {
            "settings-column"
        };
        let column = cx
            .debug_bounds(name)
            .unwrap_or_else(|| panic!("{page:?} draws its column"));
        let records = cx.update(|window, _| window.debug_bounds_all().to_vec());
        let start = records.iter().position(|(s, _)| s == name).unwrap_or(0);
        let mut longest = px(0.);
        for (selector, b) in &records[start + 1..] {
            // the words only: a control keeps its size at any text size
            if !TEXTS.contains(&selector.as_ref()) {
                continue;
            }
            if b.left() < column.left() - px(0.5) || b.right() > column.right() + px(0.5) {
                over.push(format!("{page:?}: {selector} {b:?} past column {column:?}"));
            }
            if selector == "settings-row-title" {
                longest = longest.max(b.size.height);
            }
            if selector == "about-version-text" {
                assert!(
                    b.size.height >= px(30.),
                    "the version breaks where the line ends: {b:?}"
                );
            }
        }
        if page == Page::General {
            assert!(
                longest >= line * 2.,
                "a row title longer than its room wraps between words, longest {longest:?}"
            );
        }
    }
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
    crate::buildinfo::set_display_for_test(None);
    assert!(over.is_empty(), "{}", over.join("\n"));
}

/// A model on this computer that has not had its yes is held like any other provider: Settings
/// says so and Review opens its sheet. It said paragraphs were being sent, and offered nothing.
#[gpui::test]
#[cfg(not(target_family = "wasm"))]
fn without_a_keyring_each_key_entry_says_it_is_kept_until_quit(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-made-up-0001"]);
    use crate::delu_settings::{KeyCheck, OpenFailure, Provider, Secrets};
    const AT: (f32, f32) = (1440., 1200.);
    const MODEL: &str = "gpt-test-model";
    let (ws, cx) = open_with_note(cx);
    confirm_consent();
    cx.update(|_, app| {
        let none = Secrets::opening(|| Err(OpenFailure::NoService));
        crate::delu_settings::use_secrets_for_test(app, none);
    });
    draw(cx, &ws, AT);
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.reader.set_model_for(Provider::OpenAi, MODEL), cx);
        w.open_settings(Page::Reader, cx);
    });
    super::getting_started::set_fake_local(
        cx,
        &super::getting_started::FakeLocal::new(true, false, 0),
    );
    draw(cx, &ws, AT);
    cx.run_until_parked();
    draw(cx, &ws, AT);

    // opening the page is enough to know: nothing was typed or read
    click_and_draw(cx, &ws, "OpenAI", AT);
    assert!(
        cx.debug_bounds("Key kept until you quit \u{b7} paragraphs go to api.openai.com")
            .is_some(),
        "said before a key is typed"
    );
    click_and_draw(cx, &ws, "reader-key", AT);
    cx.write_to_clipboard(gpui::ClipboardItem::new_string("sk-made-up-0001".into()));
    cx.simulate_keystrokes("cmd-v");
    cx.run_until_parked();
    cx.update(|_, app| {
        crate::delu_settings::seed_test_key_check(
            app,
            Provider::OpenAi,
            KeyCheck::Works(MODEL.into()),
        );
    });
    ws.update(cx, |_, cx| cx.notify());
    draw(cx, &ws, AT);
    let connected: &str = format!("Connected \u{b7} {}", Provider::OpenAi.label_for(MODEL)).leak();
    let inline: &str = format!("{connected} \u{b7} kept until you quit").leak();
    assert!(
        cx.debug_bounds("Key kept until you quit").is_some(),
        "the open row says it where the next key would be typed"
    );
    assert!(cx.debug_bounds(connected).is_some());
    assert!(
        cx.debug_bounds(inline).is_none() && cx.debug_bounds("Kept until you quit").is_none(),
        "and not a second time on its own line"
    );

    click_and_draw(cx, &ws, "Anthropic", AT);
    assert!(cx.debug_bounds(inline).is_some(), "on the closed row");

    // a phone has no room for both on one line
    const PHONE: (f32, f32) = (390., 844.);
    draw(cx, &ws, PHONE);
    draw(cx, &ws, PHONE);
    let first = cx.debug_bounds(connected).expect("the model line");
    let second = cx
        .debug_bounds("Kept until you quit")
        .expect("a second line");
    assert!(
        second.top() >= first.bottom() && second.left() == first.left(),
        "{second:?} under {first:?}"
    );
    assert!(cx.debug_bounds(inline).is_none());
    draw(cx, &ws, AT);

    click_and_draw(cx, &ws, "ChatGPT", AT);
    assert!(
        cx.debug_bounds("Sign-in kept until you quit").is_some(),
        "the sign-in too"
    );
    click_and_draw(cx, &ws, "On this computer", AT);
    cx.run_until_parked();
    draw(cx, &ws, AT);
    click_and_draw(cx, &ws, "reader-local-custom-toggle", AT);
    assert!(
        cx.debug_bounds("Key kept until you quit").is_some(),
        "a server's own key too"
    );
}

/// Ollama answers on this computer with one model.
fn found_ollama(app: &mut gpui::App) {
    crate::delu_settings::seed_local_probe(
        app,
        Some(delu_llm::DiscoveredLocalServer {
            kind: delu_llm::LocalServerKind::Ollama,
            root: delu_llm::OLLAMA_ROOT.into(),
            models: vec![delu_llm::LocalModelInfo {
                id: "qwen3:4b".into(),
                size_bytes: None,
                context_length: None,
                chat: None,
            }],
            online: Vec::new(),
        }),
    );
}

#[gpui::test]
fn a_local_model_without_permission_offers_review(cx: &mut TestAppContext) {
    use crate::delu_settings::{LocalKind, Provider};
    const AT: (f32, f32) = (1440., 1200.);
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, AT);
    ws.update(cx, |w, cx| w.open_settings(Page::Reader, cx));
    ws.update(cx, |w, cx| {
        w.set_pref(
            |p| {
                p.reader.provider = Provider::OnThisComputer;
                p.reader.local_kind = LocalKind::Ollama;
                p.reader.set_model_for(Provider::OnThisComputer, "qwen3:4b");
            },
            cx,
        );
    });
    draw(cx, &ws, AT);
    cx.update(|_, app| {
        crate::delu_settings::seed_local_probe(
            app,
            Some(delu_llm::DiscoveredLocalServer {
                kind: delu_llm::LocalServerKind::Ollama,
                root: delu_llm::OLLAMA_ROOT.into(),
                models: vec![delu_llm::LocalModelInfo {
                    id: "qwen3:4b".into(),
                    size_bytes: None,
                    context_length: None,
                    chat: None,
                }],
                online: Vec::new(),
            }),
        );
    });
    ws.update(cx, |_, cx| cx.notify());
    draw(cx, &ws, AT);
    let sends = "It sends the paragraphs it checks to Ollama, on this computer.";
    assert!(
        cx.debug_bounds(sends).is_none(),
        "nothing is sent before the yes, so the page does not say it is"
    );
    assert!(cx.debug_bounds("reader-status-review").is_some(), "Review");
    assert!(
        cx.debug_bounds("cadence-lock").is_some(),
        "the choice of when is held"
    );

    click_and_draw(cx, &ws, "reader-status-review", AT);
    let id = ws.entity_id();
    assert_eq!(
        cx.update(|_, app| crate::delu_consent::named_provider(app, id)),
        Some(Provider::OnThisComputer),
        "Review opens the sheet for this computer"
    );
    super::read_the_sheet();
    click_and_draw(cx, &ws, "consent-turn-on", AT);
    draw(cx, &ws, AT);
    assert!(
        cx.debug_bounds("reader-status-review").is_none(),
        "answered"
    );
    assert!(
        cx.debug_bounds(sends).is_some(),
        "now the page says what is sent"
    );
}

/// Every new note is Markdown, so there is no kind of new note to choose.
#[gpui::test]
fn general_has_no_quick_new_choice(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    ws.update(cx, |w, cx| w.open_settings(Page::General, cx));
    draw(cx, &ws, (1440., 900.));
    ws.read_with(cx, |w, _| {
        let pickers = w.pref_anchors.borrow();
        assert!(pickers.contains_key("search-engine"), "General is drawn");
        assert!(!pickers.contains_key("quick-new"), "no quick new picker");
    });
}

/// On a phone "What leaves this device" opens More, which is far below the fold: the page goes
/// there.
#[gpui::test]
fn what_leaves_this_device_scrolls_to_its_block(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["g-test-1"]);
    const PHONE: (f32, f32) = (390., 844.);
    let (ws, cx) = open_with_note(cx);
    super::ai_page::connect(&ws, cx);
    ws.update(cx, |w, cx| w.open_settings(Page::Reader, cx));
    draw(cx, &ws, PHONE);
    let link = cx.debug_bounds("reader-status-leaves").expect("the link");
    cx.simulate_click(link.center(), gpui::Modifiers::none());
    draw(cx, &ws, PHONE);
    draw(cx, &ws, PHONE);
    let page = cx.debug_bounds("reader-page").expect("the page");
    let block = cx.debug_bounds("reader-privacy-block").expect("opened");
    assert!(
        block.top() >= page.top()
            && (block.bottom() <= page.bottom() || block.size.height > page.size.height),
        "{block:?} in {page:?}"
    );
}

/// A model on this computer asks for permission like any provider, so the permission can be
/// taken back, and no row talks about a key it never needs.
#[gpui::test]
fn a_local_model_with_permission_can_take_it_back(cx: &mut TestAppContext) {
    use crate::delu_settings::{LocalKind, Provider};
    const AT: (f32, f32) = (1440., 2400.);
    let (ws, cx) = open_with_note(cx);
    ws.update(cx, |w, cx| {
        w.open_settings(Page::Reader, cx);
        w.set_pref(
            |p| {
                p.reader.provider = Provider::OnThisComputer;
                p.reader.local_kind = LocalKind::Ollama;
                p.reader.set_model_for(Provider::OnThisComputer, "qwen3:4b");
                p.reader.confirm();
            },
            cx,
        );
    });
    draw(cx, &ws, AT);
    cx.update(|_, app| found_ollama(app));
    ws.update(cx, |_, cx| cx.notify());
    draw(cx, &ws, AT);
    let more = cx.debug_bounds("reader-advanced").expect("the More row");
    cx.simulate_click(more.center(), gpui::Modifiers::none());
    draw(cx, &ws, AT);
    assert!(
        cx.debug_bounds("No key yet \u{b7} nothing sent").is_none(),
        "a local model needs no key"
    );
    assert!(
        cx.debug_bounds("Not available with a model on this computer")
            .is_some()
    );
    // its switch is not offered: a press changes nothing
    let kinds = crate::settings::prefs().reader.kinds;
    let tension = cx
        .debug_bounds("reader-kind-4")
        .expect("the Tension switch");
    cx.simulate_click(tension.center(), gpui::Modifiers::none());
    draw(cx, &ws, AT);
    assert_eq!(crate::settings::prefs().reader.kinds, kinds);
    assert!(
        cx.debug_bounds("reader-status-review").is_none(),
        "nothing to review while permission stands"
    );
    let forget = cx
        .debug_bounds("privacy-forget")
        .expect("Take back permission");
    cx.simulate_click(forget.center(), gpui::Modifiers::none());
    draw(cx, &ws, AT);
    assert!(!crate::settings::prefs().reader.is_confirmed());
    assert!(cx.debug_bounds("reader-status-review").is_some(), "Review");
    assert!(cx.debug_bounds("privacy-forget").is_none());
}

/// The same on a phone for Replace key: the field it opens is on screen.
#[gpui::test]
fn replace_key_on_a_phone_shows_the_field_it_opens(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    use crate::delu_settings::{KeyCheck, Provider};
    const PHONE: (f32, f32) = (390., 844.);
    let (ws, cx) = open_with_text(cx, &long_note());
    draw(cx, &ws, PHONE);
    ready_remote(&ws, cx);
    ws.update(cx, |w, cx| w.open_settings(Page::Reader, cx));
    draw(cx, &ws, PHONE);
    cx.update(|_, app| {
        crate::delu_settings::seed_test_key_check(app, Provider::Anthropic, KeyCheck::Refused);
    });
    draw(cx, &ws, PHONE);
    let link = cx.debug_bounds("reader-status-replace").expect("the link");
    cx.simulate_click(link.center(), gpui::Modifiers::none());
    draw(cx, &ws, PHONE);
    draw(cx, &ws, PHONE);
    let page = cx.debug_bounds("reader-page").expect("the page");
    let field = cx.debug_bounds("reader-key").expect("the field");
    assert!(
        field.top() >= page.top() && field.bottom() <= page.bottom(),
        "{field:?} in {page:?}"
    );
}

/// 24 Dec, at 360 px: Text size's five choices ran off the screen. They take a second line, and
/// the control still starts under its name, at the row's left edge (DESIGN.md §7).
#[gpui::test]
fn settings_text_size_wraps_under_its_name_on_a_phone(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_note(cx);
    let phone = (360., 780.);
    draw(cx, &ws, phone);
    ws.update(cx, |w, cx| w.open_settings(Page::Appearance, cx));
    for _ in 0..3 {
        draw(cx, &ws, phone);
    }
    let group = cx.debug_bounds("settings-group").expect("a group of rows");
    let track = cx.debug_bounds("doc-size").expect("the Text size choices");
    let first = cx.debug_bounds("doc-size-0").expect("the first choice");
    let last = cx.debug_bounds("doc-size-4").expect("the last choice");
    assert!(
        last.top() >= first.bottom(),
        "on a second line: {first:?} {last:?}"
    );
    assert!(
        track.right() <= group.right() + px(0.5),
        "inside the row: {track:?} in {group:?}"
    );
    assert!(
        (track.left() - group.left()).abs() <= px(0.5),
        "under its name: {track:?} in {group:?}"
    );
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// 24 Dec: a phone's Settings listed its library with the app's private path under the name.
#[gpui::test]
fn a_phone_lists_a_library_by_its_name_alone(cx: &mut TestAppContext) {
    let (ws, cx, dir) = open_in_subfolder(cx);
    let tail = dir
        .file_name()
        .expect("a name")
        .to_string_lossy()
        .into_owned();
    for phone in [false, true] {
        crate::local_folders::hide_paths_for_test(phone);
        ws.update(cx, |w, cx| w.open_settings(Page::General, cx));
        draw(cx, &ws, (1200., 2400.));
        let painted = cx.update(|window, cx| {
            window.debug_record_paint();
            window.draw(cx).clear(cx);
            window.debug_paint_records().to_vec()
        });
        // the path ends in the library's own folder, after a separator
        let shows_path = painted.iter().any(|r| {
            matches!(&r.what, gpui::Painted::Text { text, .. }
                if text.contains(&format!("{}{tail}", std::path::MAIN_SEPARATOR)))
        });
        assert_eq!(
            shows_path, !phone,
            "the library's path, on a phone: {phone}"
        );
    }
    crate::local_folders::hide_paths_for_test(false);
}
