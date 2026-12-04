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
use gpui::{Entity, TestAppContext, VisualTestContext, px, size};

/// A phone, a tablet and a desktop window.
const SIZES: [(f32, f32); 3] = [(390., 844.), (820., 1100.), (1360., 900.)];

fn open(cx: &mut TestAppContext) -> (Entity<Workspace>, &mut VisualTestContext) {
    cx.update(|cx| {
        crate::input::bind_keys(cx);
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
}

#[gpui::test]
fn main_views_draw(cx: &mut TestAppContext) {
    let (ws, cx) = open(cx);
    for s in SIZES {
        draw(cx, &ws, s);
        for v in [View::Default, View::Folder, View::Trash] {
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
        w.close_settings(window, cx);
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
