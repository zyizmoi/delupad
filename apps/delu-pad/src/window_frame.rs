//! The window's frame where the app draws it (Linux with client-side decorations: GNOME, X11): the
//! shadow, the rounded corners and the strip around them that resizes. None of it on a tiled side,
//! maximised, full screen, or where the compositor or the system draws the frame.
//!
//! A port of Zed's `client_side_decorations` (`zed:crates/workspace/src/workspace.rs` at d68056de,
//! the day of the vendored GPUI). Departures: a corner resizes only when both its sides have the
//! frame (Zed asks for one), no handle reaches over the content, and the shadow takes DESIGN.md's
//! ink ([`shadow::window`]).
//!
//! GPUI clips to rectangles only, so a surface that paints into a corner of the window rounds it
//! itself ([`RoundWindow`]), as Zed's title and status bars do.

use crate::delu_theme::{Token, color};
use crate::design::{radius, shadow};
use crate::theme::Theme;
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, Bounds, Corners, CursorStyle, Decorations, Edges, HitboxBehavior,
    InteractiveElement as _, IntoElement, MouseButton, ParentElement as _, Pixels, Point,
    ResizeEdge, Size, Styled, Tiling, Window, WindowBackgroundAppearance, WindowBounds, canvas,
    div, point, px, size,
};
use std::cell::Cell;

/// The room on each side that isn't tiled: the shadow, and the strip that resizes (Zed's
/// `CLIENT_SIDE_DECORATION_SHADOW`).
pub(crate) const SHADOW: f32 = 10.;
/// The window's corners (Zed's rounding too).
pub(crate) const RADIUS: f32 = radius::MD;
/// The frame's hairline, inside the shadow.
const BORDER: f32 = 1.;

thread_local! {
    /// The corners the surfaces of the frame being drawn round to; zero without a frame.
    static CORNERS: Cell<Corners<Pixels>> = Cell::default();
    /// Whether the page pane reaches the window's left edge (no sidebar beside it).
    static PAGE_AT_LEFT: Cell<bool> = const { Cell::new(true) };
}

/// What a new window is cleared to. On X11 the frame's shadow and round corners need a window that
/// can be seen through, as Zed's transparent themes ask for; a Wayland window the app frames
/// already is. The content paints its own ground either way.
pub(crate) fn window_background() -> WindowBackgroundAppearance {
    #[cfg(target_os = "linux")]
    if gpui::guess_compositor() == "X11" {
        return WindowBackgroundAppearance::Transparent;
    }
    crate::theme::window_background()
}

/// The window's bounds as a later window should ask for them, so that one opened at this size is
/// this size again.
///
/// On X11 the window manager keeps the visible frame and grows the window around it by the
/// shadow: its own bounds would grow at every start, so the frame's are kept, as Zed does
/// (`zed:crates/workspace/src/workspace.rs`, `inner_window_bounds`). On Wayland a window opens with
/// its surface at the size asked for, shadow and all, so it is the outer bounds that come back.
pub(crate) fn restore_bounds(window: &Window) -> WindowBounds {
    #[cfg(target_os = "linux")]
    if gpui::guess_compositor() == "X11" {
        return window.inner_window_bounds();
    }
    window.window_bounds()
}

/// The sides the app's frame is on.
fn framed_sides(decorations: Decorations) -> Edges<bool> {
    match decorations {
        Decorations::Server => Edges::default(),
        Decorations::Client { tiling } => Edges {
            top: !tiling.top,
            right: !tiling.right,
            bottom: !tiling.bottom,
            left: !tiling.left,
        },
    }
}

/// The part of the window the app draws in: the window less the frame on each side that has one.
/// Everywhere but a framed Linux window that is the whole window.
pub(crate) fn content(window: &Window) -> Bounds<Pixels> {
    content_of(window.viewport_size(), window.window_decorations())
}

fn content_of(window: Size<Pixels>, decorations: Decorations) -> Bounds<Pixels> {
    let framed = framed_sides(decorations);
    let room = |on: bool| if on { px(SHADOW + BORDER) } else { px(0.) };
    Bounds {
        origin: point(room(framed.left), room(framed.top)),
        size: size(
            window.width - room(framed.left) - room(framed.right),
            window.height - room(framed.top) - room(framed.bottom),
        ),
    }
}

/// The point `(x, y)` from the content's top left, in the window's coordinates (what an
/// `anchored` position takes).
pub(crate) fn at(window: &Window, x: f32, y: f32) -> Point<Pixels> {
    content(window).origin + point(px(x), px(y))
}

/// Makes a layer of the app's root one whose own coordinates are the window's: what it places at
/// the pointer, or at measured bounds, lands there.
pub(crate) fn window_space<E: Styled>(layer: E, window: &Window) -> E {
    let origin = content(window).origin;
    let size = window.viewport_size();
    layer
        .absolute()
        .left(-origin.x)
        .top(-origin.y)
        .w(size.width)
        .h(size.height)
}

/// The window size that leaves `width` for the app: what `Window::resize` wants.
pub(crate) fn outer_width(window: &Window, width: f32) -> Pixels {
    px(width) + window.viewport_size().width - content(window).size.width
}

/// The frame's corners at `radius`: rounded where both sides have the frame.
fn corners(decorations: Decorations, radius: f32) -> Corners<Pixels> {
    let framed = framed_sides(decorations);
    let at = |a: bool, b: bool| if a && b { px(radius) } else { px(0.) };
    Corners {
        top_left: at(framed.top, framed.left),
        top_right: at(framed.top, framed.right),
        bottom_right: at(framed.bottom, framed.right),
        bottom_left: at(framed.bottom, framed.left),
    }
}

/// Every window's root: `content` inside the frame, where the app draws one. The content is built
/// here, after the frame's corners are known.
pub(crate) fn frame<E: IntoElement>(
    window: &mut Window,
    content: impl FnOnce(&mut Window) -> E,
) -> AnyElement {
    let decorations = window.window_decorations();
    // Inside the hairline, the inner radius is the outer one less its width (DESIGN.md §5).
    CORNERS.set(corners(decorations, RADIUS - BORDER));
    let Decorations::Client { tiling } = decorations else {
        // the frame went to the compositor after the app drew one
        if window.client_inset().is_some() {
            window.set_client_inset(px(0.));
            window.set_client_corner_radii(Corners::default());
        }
        return content(window).into_any_element();
    };
    let framed = framed_sides(decorations);
    let outer = corners(decorations, RADIUS);
    let resizable = window.is_resizable();
    window.set_client_inset(px(SHADOW));
    window.set_client_corner_radii(outer);
    let content = content(window);

    let inner = rounded(div(), outer)
        .size_full()
        .cursor(CursorStyle::Arrow)
        .bg(Theme::window())
        .border_color(color(Token::Rule2))
        .when(framed.top, |d| d.border_t(px(BORDER)))
        .when(framed.right, |d| d.border_r(px(BORDER)))
        .when(framed.bottom, |d| d.border_b(px(BORDER)))
        .when(framed.left, |d| d.border_l(px(BORDER)))
        .when(!tiling.is_tiled(), |d| d.shadow(shadow::window(SHADOW)))
        .debug_selector(|| "window-frame".into())
        .child(content);
    div()
        .size_full()
        .when(framed.top, |d| d.pt(px(SHADOW)))
        .when(framed.right, |d| d.pr(px(SHADOW)))
        .when(framed.bottom, |d| d.pb(px(SHADOW)))
        .when(framed.left, |d| d.pl(px(SHADOW)))
        .when(resizable, |d| {
            d.on_mouse_down(MouseButton::Left, move |ev, window, _| {
                if let Some(edge) = resize_edge(ev.position, window.viewport_size(), tiling) {
                    resize(window, edge);
                }
            })
        })
        .child(inner)
        .when(resizable, |d| {
            // A hitbox for each region, over the content: the cursor follows the pointer
            // without a new frame.
            d.child(
                canvas(
                    move |_, window, _| {
                        resize_regions(window.viewport_size(), tiling)
                            .map(|(bounds, edge)| {
                                let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
                                (hitbox, resize_cursor(edge))
                            })
                            .collect::<Vec<_>>()
                    },
                    |_, hitboxes, window, _| {
                        for (hitbox, cursor) in hitboxes {
                            window.set_cursor_style(cursor, &hitbox);
                        }
                    },
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
        })
        .into_any_element()
}

fn rounded<E: Styled>(element: E, corners: Corners<Pixels>) -> E {
    element
        .rounded_tl(corners.top_left)
        .rounded_tr(corners.top_right)
        .rounded_br(corners.bottom_right)
        .rounded_bl(corners.bottom_left)
}

/// The edge a press at `pos` resizes, in a window of `window`.
fn resize_edge(pos: Point<Pixels>, window: Size<Pixels>, tiling: Tiling) -> Option<ResizeEdge> {
    resize_regions(window, tiling)
        .rfind(|(bounds, _)| bounds.contains(&pos))
        .map(|(_, edge)| edge)
}

/// The regions that resize, in hitbox order: the last one wins, so the corners come last. All of
/// them lie in the shadow, so none takes a click from a button or a scroll bar inside: a corner is
/// an L of two arms, 15 long (Zed's square would reach 4 over the content).
fn resize_regions(
    window: Size<Pixels>,
    tiling: Tiling,
) -> impl DoubleEndedIterator<Item = (Bounds<Pixels>, ResizeEdge)> {
    let (top, bottom) = (!tiling.top, !tiling.bottom);
    let (left, right) = (!tiling.left, !tiling.right);
    let strip = px(SHADOW);
    let arm = px(SHADOW * 1.5);
    let zero = px(0.);
    let (w, h) = (window.width, window.height);
    let at = |x: Pixels, y: Pixels, w: Pixels, h: Pixels| Bounds::new(point(x, y), size(w, h));
    let across = size(arm, strip);
    let down = size(strip, arm);
    let corner = move |edge, x: bool, y: bool| {
        let across_at = point(
            if x { w - across.width } else { zero },
            if y { h - strip } else { zero },
        );
        let down_at = point(
            if x { w - strip } else { zero },
            if y { h - down.height } else { zero },
        );
        [
            (Bounds::new(across_at, across), edge),
            (Bounds::new(down_at, down), edge),
        ]
    };
    let edges = [
        (top, (at(zero, zero, w, strip), ResizeEdge::Top)),
        (bottom, (at(zero, h - strip, w, strip), ResizeEdge::Bottom)),
        (left, (at(zero, zero, strip, h), ResizeEdge::Left)),
        (right, (at(w - strip, zero, strip, h), ResizeEdge::Right)),
    ];
    let corners = [
        (top && left, corner(ResizeEdge::TopLeft, false, false)),
        (top && right, corner(ResizeEdge::TopRight, true, false)),
        (bottom && left, corner(ResizeEdge::BottomLeft, false, true)),
        (bottom && right, corner(ResizeEdge::BottomRight, true, true)),
    ];
    edges
        .into_iter()
        .filter_map(|(on, region)| on.then_some(region))
        .chain(
            corners
                .into_iter()
                .filter_map(|(on, arms)| on.then_some(arms))
                .flatten(),
        )
}

fn resize_cursor(edge: ResizeEdge) -> CursorStyle {
    match edge {
        ResizeEdge::Top | ResizeEdge::Bottom => CursorStyle::ResizeUpDown,
        ResizeEdge::Left | ResizeEdge::Right => CursorStyle::ResizeLeftRight,
        ResizeEdge::TopLeft | ResizeEdge::BottomRight => CursorStyle::ResizeUpLeftDownRight,
        ResizeEdge::TopRight | ResizeEdge::BottomLeft => CursorStyle::ResizeUpRightDownLeft,
    }
}

#[cfg(not(test))]
fn resize(window: &mut Window, edge: ResizeEdge) {
    window.start_window_resize(edge);
}

// The test platform cannot resize a window: tests read what the frame asked for instead.
#[cfg(test)]
thread_local! {
    pub(crate) static RESIZES: std::cell::RefCell<Vec<ResizeEdge>> = const { std::cell::RefCell::new(Vec::new()) };
}
#[cfg(test)]
fn resize(_: &mut Window, edge: ResizeEdge) {
    RESIZES.with(|r| r.borrow_mut().push(edge));
}

/// Says where the page pane starts this frame, for [`RoundWindow`]'s `page` methods.
pub(crate) fn set_page_at_left(at_left: bool) {
    PAGE_AT_LEFT.set(at_left);
}

/// The frame's radius in the window's bottom right corner: 0 without a frame there.
pub(crate) fn foot_radius() -> f32 {
    f32::from(CORNERS.get().bottom_right)
}

/// Rounds a surface that paints into the window's corners to the frame's. Without a frame, and on
/// a tiled side, the surface keeps its own radius.
pub(crate) trait RoundWindow: Styled + Sized {
    /// The corners given (top left, top right, bottom left, bottom right).
    fn round_window_at(mut self, at: [bool; 4]) -> Self {
        let c = CORNERS.get();
        let zero = px(0.);
        if at[0] && c.top_left > zero {
            self = self.rounded_tl(c.top_left);
        }
        if at[1] && c.top_right > zero {
            self = self.rounded_tr(c.top_right);
        }
        if at[2] && c.bottom_left > zero {
            self = self.rounded_bl(c.bottom_left);
        }
        if at[3] && c.bottom_right > zero {
            self = self.rounded_br(c.bottom_right);
        }
        self
    }
    /// A surface over the whole window: a scrim.
    fn round_window(self) -> Self {
        self.round_window_at([true; 4])
    }
    /// A column at the window's left edge, over its whole height.
    fn round_window_left(self) -> Self {
        self.round_window_at([true, false, true, false])
    }
    /// A sheet or a bar at the window's foot, over its whole width.
    fn round_window_bottom(self) -> Self {
        self.round_window_at([false, false, true, true])
    }
    /// The page pane, or a surface that fills it.
    fn round_page(self) -> Self {
        let left = PAGE_AT_LEFT.get();
        self.round_window_at([left, true, left, true])
    }
    /// A strip along the page pane's top.
    fn round_page_top(self) -> Self {
        self.round_window_at([PAGE_AT_LEFT.get(), true, false, false])
    }
    /// A strip along the page pane's foot.
    fn round_page_bottom(self) -> Self {
        self.round_window_at([false, false, PAGE_AT_LEFT.get(), true])
    }
}

impl<E: Styled> RoundWindow for E {}

#[cfg(test)]
mod tests {
    use super::*;

    fn client(tiling: Tiling) -> Decorations {
        Decorations::Client { tiling }
    }

    const WINDOW: (f32, f32) = (800., 600.);
    fn window() -> Size<Pixels> {
        size(px(WINDOW.0), px(WINDOW.1))
    }

    #[test]
    fn all_eight_handles_resize_from_the_strip_around_the_content() {
        use ResizeEdge::*;
        for (x, y, edge) in [
            (400., 0., Top),
            (400., 9.5, Top),
            (400., 599., Bottom),
            (0., 300., Left),
            (799., 300., Right),
            (0., 0., TopLeft),
            (795., 5., TopRight),
            (799., 13., TopRight),
            (5., 595., BottomLeft),
            (795., 595., BottomRight),
        ] {
            assert_eq!(
                resize_edge(point(px(x), px(y)), window(), Tiling::default()),
                Some(edge),
                "at ({x}, {y})"
            );
        }
        // the content, its scroll bar at the right edge included, is not the strip's
        let inside = content_of(window(), client(Tiling::default()));
        for p in [
            point(inside.right() - px(1.), px(300.)),
            point(px(400.), inside.bottom() - px(1.)),
            point(inside.left(), px(300.)),
            point(px(400.), inside.top()),
            inside.origin,
            point(inside.right() - px(1.), inside.top()),
            point(inside.left(), inside.bottom() - px(1.)),
            point(inside.right() - px(1.), inside.bottom() - px(1.)),
        ] {
            assert_eq!(resize_edge(p, window(), Tiling::default()), None, "{p:?}");
        }
    }

    #[test]
    fn a_tiled_side_has_no_strip_no_room_and_no_round_corner() {
        // GNOME's left half: tiled left, top and bottom
        let half = Tiling {
            left: true,
            top: true,
            bottom: true,
            right: false,
        };
        let edge = |x: f32, y: f32| resize_edge(point(px(x), px(y)), window(), half);
        assert_eq!(edge(0., 300.), None, "tiled left");
        assert_eq!(edge(400., 0.), None, "tiled top");
        assert_eq!(edge(400., 599.), None, "tiled bottom");
        assert_eq!(edge(799., 0.), Some(ResizeEdge::Right), "no top corner");
        assert_eq!(edge(799., 300.), Some(ResizeEdge::Right));
        assert_eq!(
            content_of(window(), client(half)),
            Bounds::new(point(px(0.), px(0.)), size(px(789.), px(600.)))
        );
        assert_eq!(corners(client(half), RADIUS), Corners::default());
    }

    #[test]
    fn maximised_full_screen_and_a_compositors_frame_have_none_of_it() {
        for d in [client(Tiling::tiled()), Decorations::Server] {
            assert_eq!(
                content_of(window(), d),
                Bounds::new(Point::default(), window())
            );
            assert_eq!(corners(d, RADIUS), Corners::default());
        }
        for (x, y) in [(0., 0.), (400., 0.), (799., 599.)] {
            assert_eq!(
                resize_edge(point(px(x), px(y)), window(), Tiling::tiled()),
                None
            );
        }
    }
}
