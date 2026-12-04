//! Draws every page of the component gallery, light and side by side with dark, on GPUI's test
//! platform. GPUI debug-asserts (`.hover()` set twice on one element, a second tooltip, ...) only
//! fire in debug builds, and the web build is release-like, so this is where they are caught:
//! `cargo test -p delu-pad --bin delu-pad gallery::render_tests`.

use super::{Gallery, PAGES};
use gpui::{AnyElement, IntoElement, TestAppContext, VisualTestContext, point, px, size};

fn setup(cx: &mut TestAppContext) {
    cx.update(|cx| {
        crate::input::bind_keys(cx);
        crate::themes::load(&crate::settings::prefs().theme_id(), false, Vec::new);
    });
}

fn draw_page(cx: &mut TestAppContext, page: usize, pair: bool) {
    let (view, cx): (_, &mut VisualTestContext) = cx.add_window_view(|window, cx| {
        let mut g = Gallery::new(window, cx);
        g.page = page;
        g.pair = pair;
        g
    });
    let root = view.clone();
    cx.draw(
        point(px(0.), px(0.)),
        size(px(1360.), px(900.)),
        move |_, _| -> AnyElement { root.into_any_element() },
    );
}

#[gpui::test]
fn every_gallery_page_draws(cx: &mut TestAppContext) {
    setup(cx);
    for page in 0..PAGES.len() {
        draw_page(cx, page, false);
        draw_page(cx, page, true);
    }
}
