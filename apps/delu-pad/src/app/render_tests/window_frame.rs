//! The app's own window frame (`crate::window_frame`) on the test platform's client-side
//! decorations. It resizes no window: `window_frame::RESIZES` holds what it asked for.

use super::{draw, open_with_note};
use crate::window_frame::RESIZES;
use gpui::{
    Bounds, Decorations, Modifiers, MouseButton, ResizeEdge, TestAppContext, Tiling,
    VisualContext as _, VisualTestContext, point, px, size,
};

const SIZE: (f32, f32) = (1440., 900.);

fn decorate(cx: &mut VisualTestContext, decorations: Decorations) {
    let window = cx.window_handle();
    cx.simulate_window_decorations_change(window, decorations);
}

fn client(tiling: Tiling) -> Decorations {
    Decorations::Client { tiling }
}

/// What a press at `(x, y)` asks the window to resize.
fn pressed(cx: &mut VisualTestContext, (x, y): (f32, f32)) -> Vec<ResizeEdge> {
    RESIZES.with(|r| r.borrow_mut().clear());
    let p = point(px(x), px(y));
    cx.simulate_mouse_down(p, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(p, MouseButton::Left, Modifiers::none());
    RESIZES.with(|r| std::mem::take(&mut *r.borrow_mut()))
}

#[gpui::test]
fn the_window_is_framed_only_where_the_app_draws_the_frame(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, SIZE);
    assert!(cx.debug_bounds("window-frame").is_none());

    decorate(cx, client(Tiling::default()));
    draw(cx, &ws, SIZE);
    assert_eq!(
        cx.debug_bounds("window-frame"),
        Some(Bounds::new(
            point(px(10.), px(10.)),
            size(px(1420.), px(880.))
        ))
    );
    // the page stops inside the shadow and the hairline
    let page = cx.debug_bounds("page").expect("the page");
    assert_eq!((page.right(), page.bottom()), (px(1429.), px(889.)));
    assert_eq!(cx.update(|window, _| window.client_inset()), Some(px(10.)));

    // maximised, then the compositor's own frame: the page has the whole window
    for decorations in [client(Tiling::tiled()), Decorations::Server] {
        decorate(cx, decorations);
        draw(cx, &ws, SIZE);
        let page = cx.debug_bounds("page").expect("the page");
        assert_eq!(
            (page.right(), page.bottom()),
            (px(1440.), px(900.)),
            "{decorations:?}"
        );
    }
}

#[gpui::test]
fn the_strip_resizes_and_nothing_inside_it_does(cx: &mut TestAppContext) {
    use ResizeEdge::*;
    let (ws, cx) = open_with_note(cx);
    decorate(cx, client(Tiling::default()));
    draw(cx, &ws, SIZE);
    for (spot, edge) in [
        ((2., 450.), Left),
        ((1438., 450.), Right),
        ((700., 2.), Top),
        ((700., 898.), Bottom),
        ((2., 2.), TopLeft),
        ((1438., 2.), TopRight),
        ((2., 898.), BottomLeft),
        ((1438., 898.), BottomRight),
    ] {
        assert_eq!(pressed(cx, spot), [edge], "{spot:?}");
    }
    // just inside the frame, where the page's scroll bar runs
    assert_eq!(pressed(cx, (1428., 450.)), []);

    // tiled on the left half: only the right side resizes
    decorate(
        cx,
        client(Tiling {
            top: true,
            left: true,
            bottom: true,
            right: false,
        }),
    );
    draw(cx, &ws, SIZE);
    assert_eq!(pressed(cx, (2., 450.)), []);
    assert_eq!(pressed(cx, (1438., 450.)), [Right]);
}

#[gpui::test]
fn the_sidebars_edge_follows_the_pointer_inside_the_frame(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    decorate(cx, client(Tiling::default()));
    draw(cx, &ws, SIZE);
    let before = cx.debug_bounds("sidebar-panel").expect("the sidebar");
    assert_eq!(before.left(), px(11.));
    let edge = point(before.right(), px(450.));
    let to = edge + point(px(40.), px(0.));
    cx.simulate_mouse_down(edge, MouseButton::Left, Modifiers::none());
    draw(cx, &ws, SIZE);
    cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    draw(cx, &ws, SIZE);
    let after = cx.debug_bounds("sidebar-panel").expect("the sidebar");
    assert_eq!(after.size.width, before.size.width + px(40.));
}
