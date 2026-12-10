//! Settings close and return paths, repeated from the flat module.
//!
//! Tests moved verbatim from `app::render_tests`; library data is temporary.

use super::settings::draw_until_view;
use super::{draw, editor_focused, open_with_note};
use crate::app::View;
use crate::delu_graph::ui::Mode;
use crate::settings::Page;
use gpui::{TestAppContext, px};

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
