//! Draws every page of the component gallery, light and side by side with dark, on GPUI's test
//! platform. GPUI debug-asserts (`.hover()` set twice on one element, a second tooltip, ...) only
//! fire in debug builds, and the web build is release-like, so this is where they are caught:
//! `cargo test -p delu-pad --bin delu-pad gallery::render_tests`.

use super::{Gallery, PAGES};
use gpui::{
    AnyElement, ClickEvent, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, TestAppContext, VisualTestContext, div, point,
    px, size,
};
use std::{cell::Cell, rc::Rc};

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
    // The page body itself was laid out with real size (A15-12): a page
    // that regresses to an empty element fails here, not silently.
    let bounds = cx.update(|window, _| window.debug_bounds("gallery-page"));
    let bounds =
        bounds.unwrap_or_else(|| panic!("page {} drew no gallery-page box", PAGES[page].0));
    assert!(
        bounds.size.width > px(0.) && bounds.size.height > px(0.),
        "page {} has an empty body: {bounds:?}",
        PAGES[page].0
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

/// The live slider drags by touch as well as mouse (P11 pattern): a finger
/// press anywhere on it jumps there, and moves follow — a touch pan only
/// becomes a drag when the press claims it with `prevent_default`.
#[gpui::test]
fn the_slider_drags_by_touch(cx: &mut TestAppContext) {
    setup(cx);
    let page = PAGES
        .iter()
        .position(|(name, _, _)| *name == "Choice controls")
        .expect("the choice controls page");
    let (view, cx): (_, &mut VisualTestContext) = cx.add_window_view(|window, cx| {
        let mut g = Gallery::new(window, cx);
        g.page = page;
        g
    });
    let root = view.clone();
    cx.draw(
        point(px(0.), px(0.)),
        size(px(1360.), px(900.)),
        move |_, _| -> AnyElement { root.into_any_element() },
    );
    // A second frame: paint-phase listeners (the touch claim) register for
    // the frame after the one that paints them.
    let root = view.clone();
    cx.draw(
        point(px(0.), px(0.)),
        size(px(1360.), px(900.)),
        move |_, _| -> AnyElement { root.into_any_element() },
    );
    let at = |cx: &VisualTestContext| view.read_with(cx, |g, _| g.at(("sld", 0)));
    let before = at(cx);
    let track = cx
        .update(|window, _| window.debug_bounds("sld-live"))
        .expect("the live slider is drawn");
    let y = track.center().y;
    let touch = |phase: gpui::TouchPhase, position: gpui::Point<gpui::Pixels>| gpui::TouchEvent {
        id: gpui::TouchId(3),
        phase,
        position,
        predicted_position: None,
        force: None,
    };
    cx.simulate_event(touch(
        gpui::TouchPhase::Started,
        point(track.left() + px(20.), y),
    ));
    cx.run_until_parked();
    cx.simulate_event(touch(
        gpui::TouchPhase::Moved,
        point(track.right() - px(20.), y),
    ));
    cx.run_until_parked();
    cx.simulate_event(touch(
        gpui::TouchPhase::Ended,
        point(track.right() - px(20.), y),
    ));
    cx.run_until_parked();
    assert!(
        at(cx) >= 8 && at(cx) > before,
        "a touch drag to the right end moves the slider ({} -> {})",
        before,
        at(cx)
    );
}

/// Two 20x20 targets 28dp apart with 48dp hit areas: a tap in the overlap of the rings
/// reaches only the nearer centre (GPUI `min_hit_area` hit testing).
struct HitAreaProbe {
    left: Rc<Cell<usize>>,
    right: Rc<Cell<usize>>,
}

impl gpui::Render for HitAreaProbe {
    fn render(&mut self, _window: &mut gpui::Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let (left, right) = (self.left.clone(), self.right.clone());
        div()
            .relative()
            .w(px(120.))
            .h(px(80.))
            .child(
                div()
                    .id("min-hit-left")
                    .absolute()
                    .left(px(20.))
                    .top(px(30.))
                    .w(px(20.))
                    .h(px(20.))
                    .min_hit_area(size(px(48.), px(48.)))
                    .on_click(move |_ev: &ClickEvent, _, _| left.set(left.get() + 1)),
            )
            .child(
                div()
                    .id("min-hit-right")
                    .absolute()
                    .left(px(48.))
                    .top(px(30.))
                    .w(px(20.))
                    .h(px(20.))
                    .min_hit_area(size(px(48.), px(48.)))
                    .on_click(move |_ev: &ClickEvent, _, _| right.set(right.get() + 1)),
            )
    }
}

#[gpui::test]
fn an_expanded_hit_area_tap_reaches_only_the_nearest_centre(cx: &mut TestAppContext) {
    let hits = (Rc::new(Cell::new(0usize)), Rc::new(Cell::new(0usize)));
    let (view, cx): (_, &mut VisualTestContext) = cx.add_window_view(|_, _| HitAreaProbe {
        left: hits.0.clone(),
        right: hits.1.clone(),
    });
    for _ in 0..2 {
        let root = view.clone();
        cx.draw(
            point(px(0.), px(0.)),
            size(px(200.), px(120.)),
            move |_, _| -> AnyElement { root.into_any_element() },
        );
    }
    // Left painted 20..40 (centre 30), right painted 48..68 (centre 58), both y 30..50
    // (centre 40): x=50 is in both rings, nearer the right centre.
    cx.simulate_click(point(px(50.), px(40.)), gpui::Modifiers::none());
    cx.run_until_parked();
    assert_eq!(
        (hits.0.get(), hits.1.get()),
        (0, 1),
        "the tap nearer the right centre reaches only it"
    );
    // x=42 is in both rings too (painted in neither), nearer the left centre.
    cx.simulate_click(point(px(42.), px(40.)), gpui::Modifiers::none());
    cx.run_until_parked();
    assert_eq!(
        (hits.0.get(), hits.1.get()),
        (1, 1),
        "the tap nearer the left centre reaches only it"
    );
}

/// A tap beside the toast card (inside its full-width strip, outside the card) reaches
/// the control beneath; a tap on the card itself still does not (QA3, in phone.rs).
struct ToastStripProbe {
    hits: Rc<Cell<usize>>,
}

impl gpui::Render for ToastStripProbe {
    fn render(&mut self, window: &mut gpui::Window, cx: &mut Context<Self>) -> impl IntoElement {
        let hits = self.hits.clone();
        div()
            .relative()
            .w(px(400.))
            .h(px(300.))
            .child(
                div()
                    .id("beneath-toast")
                    .absolute()
                    .left(px(10.))
                    .top(px(170.))
                    .w(px(380.))
                    .h(px(70.))
                    .debug_selector(|| "beneath-toast".to_string())
                    .on_click(move |_ev: &ClickEvent, _, _| hits.set(hits.get() + 1)),
            )
            .children(crate::design::toast::toaster(false, window, cx))
    }
}

#[gpui::test]
fn a_tap_beside_the_toast_card_reaches_beneath_it(cx: &mut TestAppContext) {
    let hits = Rc::new(Cell::new(0usize));
    let (view, cx): (_, &mut VisualTestContext) =
        cx.add_window_view(|_, _| ToastStripProbe { hits: hits.clone() });
    cx.update(|window, cx| {
        let h = window.window_handle();
        crate::design::toast::show(
            h,
            crate::design::toast::Toast::new(crate::design::toast::ToastTone::Info, "Probe"),
            cx,
        );
    });
    // The window's own draw path (deferred draws included), not cx.draw's bare root.
    cx.simulate_resize(size(px(400.), px(300.)));
    view.update(cx, |_, cx| cx.notify());
    for _ in 0..2 {
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.run_until_parked();
    }
    let toast = cx.debug_bounds("toaster").expect("the toast card");
    let beneath = cx
        .debug_bounds("beneath-toast")
        .expect("the control beneath");
    let beside = point(toast.left() - px(10.), toast.center().y);
    assert!(
        beneath.contains(&beside) && beside.x < toast.left(),
        "the tap point sits beside the card over the control beneath: toast {toast:?}, beneath {beneath:?}, at {beside:?}"
    );
    cx.simulate_click(beside, gpui::Modifiers::none());
    cx.run_until_parked();
    assert_eq!(
        hits.get(),
        1,
        "the tap beside the card reached the control beneath"
    );
    cx.simulate_click(toast.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    assert_eq!(hits.get(), 1, "the tap on the card stayed on the toast");
}

/// The pointer comes to Undo with an older message behind: the stack spreads, and the button stays
/// under the pointer (it used to jump a card up, and the click fell on the older message).
#[gpui::test]
fn undo_stays_under_the_pointer_when_the_messages_spread(cx: &mut TestAppContext) {
    use crate::design::toast::{Toast, ToastTone, show};
    let (hits, undone) = (Rc::new(Cell::new(0usize)), Rc::new(Cell::new(0usize)));
    let (view, cx): (_, &mut VisualTestContext) =
        cx.add_window_view(|_, _| ToastStripProbe { hits });
    let pressed = undone.clone();
    cx.update(|window, cx| {
        let h = window.window_handle();
        show(h, Toast::new(ToastTone::Success, "Undone: Move"), cx);
        let moved = Toast::new(ToastTone::Success, "Moved")
            .action("Undo", move |_, _| pressed.set(pressed.get() + 1));
        show(h, moved, cx);
    });
    let frames = |cx: &mut VisualTestContext| {
        view.update(cx, |_, cx| cx.notify());
        for _ in 0..2 {
            cx.update(|window, cx| window.draw(cx).clear(cx));
            cx.run_until_parked();
        }
    };
    cx.simulate_resize(size(px(400.), px(300.)));
    frames(cx);
    let front = cx.debug_bounds("toaster").expect("the messages");
    let undo = point(front.right() - px(40.), front.center().y);
    cx.simulate_mouse_move(undo, None, gpui::Modifiers::none());
    frames(cx);
    let spread = cx.debug_bounds("toaster").expect("the messages");
    assert!(spread.size.height > front.size.height * 1.5, "spread out");
    cx.simulate_click(undo, gpui::Modifiers::none());
    assert_eq!(undone.get(), 1, "the click is on Undo");
}

/// The floating-toolbar `Toggle` takes the shared 48dp touch floor: a tap in its ring
/// (outside the painted box) fires on touch input and misses on pointer input.
struct ToggleProbe {
    hits: Rc<Cell<usize>>,
}

impl gpui::Render for ToggleProbe {
    fn render(&mut self, _window: &mut gpui::Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let hits = self.hits.clone();
        div().relative().w(px(200.)).h(px(120.)).child(
            div().absolute().left(px(80.)).top(px(40.)).child(
                crate::design::Toggle::new("toggle-probe")
                    .editor_icon("bold")
                    .debug_name("toggle-probe")
                    .on_click(move |_ev: &ClickEvent, _, _| hits.set(hits.get() + 1)),
            ),
        )
    }
}

#[gpui::test]
fn a_toggle_tap_in_its_wide_ring_fires_on_touch(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, false));
    let hits = Rc::new(Cell::new(0usize));
    let (view, cx): (_, &mut VisualTestContext) =
        cx.add_window_view(|_, _| ToggleProbe { hits: hits.clone() });
    // The window's own draw path (paint-phase listeners land for the next frame).
    cx.simulate_resize(size(px(240.), px(160.)));
    view.update(cx, |_, cx| cx.notify());
    for _ in 0..2 {
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.run_until_parked();
    }
    let b = cx
        .debug_bounds("toggle-probe")
        .expect("the toggle is drawn");
    assert!(
        b.size.height <= px(40.),
        "the toggle paints at its own height: {b:?}"
    );
    let ring = b.center() + point(px(0.), px(-21.));
    let tap = |cx: &mut VisualTestContext, at: gpui::Point<gpui::Pixels>| {
        for phase in [gpui::TouchPhase::Started, gpui::TouchPhase::Ended] {
            cx.simulate_event(gpui::TouchEvent {
                id: gpui::TouchId(44),
                phase,
                position: at,
                predicted_position: None,
                force: None,
            });
            cx.run_until_parked();
        }
    };
    tap(cx, ring);
    assert_eq!(
        hits.get(),
        0,
        "a pointer tap in the ring misses the painted toggle"
    );
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, true));
    view.update(cx, |_, cx| cx.notify());
    for _ in 0..2 {
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.run_until_parked();
    }
    let b = cx
        .debug_bounds("toggle-probe")
        .expect("the toggle is drawn");
    tap(cx, b.center() + point(px(0.), px(-21.)));
    assert_eq!(
        hits.get(),
        1,
        "a touch tap in the 48dp ring fires the toggle"
    );
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

/// The `Slider` takes the shared 48dp touch floor: a touch press in the ring above its
/// 16pt track (outside the painted box) still grabs and jumps the value.
#[gpui::test]
fn a_slider_press_in_its_wide_ring_jumps_on_touch(cx: &mut TestAppContext) {
    setup(cx);
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let page = PAGES
        .iter()
        .position(|(name, _, _)| *name == "Choice controls")
        .expect("the choice controls page");
    let (view, cx): (_, &mut VisualTestContext) = cx.add_window_view(|window, cx| {
        let mut g = Gallery::new(window, cx);
        g.page = page;
        g
    });
    for _ in 0..2 {
        let root = view.clone();
        cx.draw(
            point(px(0.), px(0.)),
            size(px(1360.), px(900.)),
            move |_, _| -> AnyElement { root.into_any_element() },
        );
    }
    let at = |cx: &VisualTestContext| view.read_with(cx, |g, _| g.at(("sld", 0)));
    let before = at(cx);
    let track = cx
        .update(|window, _| window.debug_bounds("sld-live"))
        .expect("the live slider is drawn");
    assert!(
        track.size.height <= px(21.),
        "the slider paints its 16pt box: {track:?}"
    );
    // A touch press 20dp above the track centre, three quarters along: in the ring only.
    let press = point(
        track.left() + (track.right() - track.left()) * 0.75,
        track.center().y - px(20.),
    );
    let touch = |phase: gpui::TouchPhase, position: gpui::Point<gpui::Pixels>| gpui::TouchEvent {
        id: gpui::TouchId(45),
        phase,
        position,
        predicted_position: None,
        force: None,
    };
    cx.simulate_event(touch(gpui::TouchPhase::Started, press));
    cx.run_until_parked();
    cx.simulate_event(touch(gpui::TouchPhase::Moved, press));
    cx.run_until_parked();
    cx.simulate_event(touch(gpui::TouchPhase::Ended, press));
    cx.run_until_parked();
    let after = at(cx);
    assert!(
        after >= before + 2 && after <= 10,
        "the ring press jumps the slider ({} -> {})",
        before,
        after
    );
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}
