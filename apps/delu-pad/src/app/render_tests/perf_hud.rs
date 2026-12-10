//! Perf HUD placement, size and corner clamping.
//!
//! Every item is gated on `perf-hud`; tests moved verbatim from `app::render_tests`.

use super::{HUD, draw, frame, open_with_note, show_hud};
use gpui::{TestAppContext, VisualTestContext, point, px, size};

/// The ↻ control clears GPUI's frame window, not just the HUD's corner: QA's "reset before each
/// step" readings were all polluted by the last 240 frames.
#[cfg(feature = "perf-hud")]
#[gpui::test]
fn the_perf_hud_reset_clears_the_window(cx: &mut TestAppContext) {
    let _hud = crate::perf_hud::test_lock();
    let (ws, cx) = open_with_note(cx);
    show_hud(cx, &ws, None);
    draw(cx, &ws, (1200., 800.));
    draw(cx, &ws, (1200., 800.));
    std::thread::sleep(std::time::Duration::from_millis(350));
    draw(cx, &ws, (1200., 800.));
    ws.read_with(cx, |w, _| {
        let lines = w.perf_hud.lines_for_test();
        assert!(
            lines.iter().any(|l| l.contains("fps")),
            "frames before reset: {lines:?}"
        );
    });
    let reset = cx
        .debug_bounds("perf-hud-reset")
        .expect("the HUD's reset control");
    cx.simulate_click(reset.center(), gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    ws.read_with(cx, |w, _| {
        let lines = w.perf_hud.lines_for_test();
        assert!(
            lines.iter().any(|l| l.contains("collecting")),
            "the ring is empty after reset: {lines:?}"
        );
    });
    ws.update(cx, |_, cx| {
        crate::perf_hud::developer_mode_changed(false, cx)
    });
}

/// The Perf HUD starts bottom-left, drags anywhere, stays inside on a resize and can be reset.
#[cfg(feature = "perf-hud")]
#[gpui::test]
fn the_perf_hud_drags_and_stays_inside(cx: &mut TestAppContext) {
    let _hud = crate::perf_hud::test_lock();
    use gpui::{MouseButton, point};
    let (ws, cx) = open_with_note(cx);
    ws.update(cx, |_, cx| {
        let mut p = crate::settings::prefs();
        p.developer_mode = true;
        p.perf_hud_pos = None;
        crate::settings::set_prefs_for_test(p);
        crate::perf_hud::developer_mode_changed(true, cx);
        cx.notify();
    });
    draw(cx, &ws, (1200., 800.));
    let b = cx.debug_bounds("perf-hud").expect("the HUD is drawn");
    assert!(
        b.origin.x < px(40.) && b.origin.y > px(400.),
        "the default corner is bottom-left: {b:?}"
    );
    assert_eq!(
        b.size,
        size(px(344.), px(156.)),
        "its natural size, not the size it painted: {b:?}"
    );
    // drag it by its body to the middle
    cx.simulate_mouse_down(b.center(), MouseButton::Left, gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    cx.simulate_mouse_move(
        point(px(600.), px(400.)),
        Some(MouseButton::Left),
        gpui::Modifiers::none(),
    );
    // a second move follows too: the panel is under the pointer now, and the layer's hit test
    // must still reach it (the panel does not occlude during a drag)
    draw(cx, &ws, (1200., 800.));
    cx.simulate_mouse_move(
        point(px(700.), px(360.)),
        Some(MouseButton::Left),
        gpui::Modifiers::none(),
    );
    cx.simulate_mouse_up(
        point(px(600.), px(400.)),
        MouseButton::Left,
        gpui::Modifiers::none(),
    );
    draw(cx, &ws, (1200., 800.));
    let moved = cx.debug_bounds("perf-hud").expect("the HUD after the drag");
    assert!(
        moved.origin.x > px(100.) && moved.origin.y < px(500.),
        "the HUD followed the pointer: {moved:?}"
    );
    assert_eq!(
        moved.origin,
        point(px(700. - 172.), px(360. - 78.)),
        "the second move followed the pointer: {moved:?}"
    );
    // released: a hover move no longer drags it
    cx.simulate_mouse_move(point(px(100.), px(100.)), None, gpui::Modifiers::none());
    draw(cx, &ws, (1200., 800.));
    assert_eq!(
        cx.debug_bounds("perf-hud").expect("the HUD after release"),
        moved,
        "the release ended the drag"
    );
    // a smaller window re-clamps it
    draw(cx, &ws, (600., 420.));
    draw(cx, &ws, (600., 420.));
    let small = cx
        .debug_bounds("perf-hud")
        .expect("the HUD in the smaller window");
    assert!(
        small.right() <= px(600.) + px(0.5) && small.bottom() <= px(420.) + px(0.5),
        "the HUD stays inside the smaller window: {small:?}"
    );
    assert_eq!(
        small.size,
        size(px(344.), px(156.)),
        "a resize re-clamps the place, never the size: {small:?}"
    );
    ws.update(cx, |_, cx| {
        crate::perf_hud::developer_mode_changed(false, cx);
    });
}

/// The liquid edge's budget: one path (the fill and its 1 px rule) per moving frame, nothing at
/// rest. The frame ring's scene counts are the probe: the same frame with the drawer's edge adds
/// two paths, not a path per row. `perf-hud` (as the frame-ring test above) brings the ring.
#[cfg(feature = "perf-hud")]
#[gpui::test]
fn the_drawer_edge_costs_two_paths_a_frame_and_none_at_rest(cx: &mut TestAppContext) {
    use crate::design::motion;
    use gpui::render_counts::{FrameSample, copy_frames, set_frame_recording};
    // the frame ring is one global ring: the HUD tests take turns with it
    let _hud = crate::perf_hud::test_lock();
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (768., 1000.));
    let sample = |cx: &mut VisualTestContext| -> (usize, FrameSample) {
        draw(cx, &ws, (768., 1000.));
        cx.update(|window, _| window.present_if_needed());
        let mut frames = [FrameSample::default(); gpui::render_counts::FRAME_SAMPLES];
        let n = copy_frames(&mut frames);
        (n, frames[..n].last().copied().expect("a presented frame"))
    };
    set_frame_recording(true);
    motion::freeze(Some(std::time::Duration::ZERO));
    ws.update_in(cx, |w, window, cx| w.toggle_sidebar_key(window, cx));
    motion::freeze(Some(std::time::Duration::from_millis(600)));
    let (n_rest, rest) = sample(cx);
    assert!(
        cx.update(|window, _| window.debug_bounds("drawer-edge").is_none()),
        "straight at rest"
    );
    // closing: a frame 16 ms in, the edge bowed, the drawer 10 % out (its rows still drawn)
    motion::freeze(Some(std::time::Duration::ZERO));
    ws.update(cx, |w, cx| {
        w.mobile.drawer = false;
        cx.notify()
    });
    motion::freeze(Some(std::time::Duration::from_millis(16)));
    let (n_moving, moving) = sample(cx);
    assert!(
        cx.update(|window, _| window.debug_bounds("drawer-edge").is_some()),
        "the edge is drawn mid-move"
    );
    eprintln!(
        "drawer edge: frames {n_rest}/{n_moving}, paths {} -> {}, quads {} -> {}, \
         paint {} -> {} ns",
        rest.scene.paths,
        moving.scene.paths,
        rest.scene.quads,
        moving.scene.quads,
        rest.paint_ns,
        moving.paint_ns
    );
    let extra = moving.scene.paths.saturating_sub(rest.scene.paths);
    assert!(
        (1..=4).contains(&extra),
        "the edge is one path and its rule, not a path per row: {} -> {} (quads {} -> {})",
        rest.scene.paths,
        moving.scene.paths,
        rest.scene.quads,
        moving.scene.quads
    );
    set_frame_recording(false);
    motion::freeze(None);
}

/// QA 59: the phone showed the HUD as an empty narrow pill over the dock. The old panel took its
/// width from the canvas it had painted, lost two pixels a frame to the clamp and collapsed; a
/// phone-sized window must keep the natural size draw after draw and stay above the dock and the
/// gesture inset.
#[cfg(feature = "perf-hud")]
#[gpui::test]
fn the_perf_hud_keeps_its_size_on_a_phone(cx: &mut TestAppContext) {
    let _hud = crate::perf_hud::test_lock();
    let (ws, cx) = open_with_note(cx);
    show_hud(cx, &ws, None);
    crate::delu_mobile::set_safe(crate::delu_mobile::Insets {
        top: 32.,
        right: 0.,
        bottom: 24.,
        left: 0.,
    });
    for _ in 0..6 {
        draw(cx, &ws, (390., 780.));
    }
    let hud = cx.debug_bounds("perf-hud").expect("the HUD is drawn");
    assert_eq!(
        hud.size,
        size(px(HUD.0), px(HUD.1)),
        "the HUD keeps its natural size: {hud:?}"
    );
    assert!(
        hud.origin.x >= px(8.) && hud.right() <= px(390. - 8.),
        "inside the window's width: {hud:?}"
    );
    assert!(
        hud.origin.y >= px(32. + 8.),
        "below the status-bar inset: {hud:?}"
    );
    assert!(
        hud.bottom() <= px(780. - 24.),
        "above the gesture inset: {hud:?}"
    );
    let search = cx
        .debug_bounds("bb-search")
        .expect("the phone dock draws its search button");
    assert!(
        hud.bottom() <= search.top() - px(8.),
        "the HUD is clear of the dock: {hud:?} {search:?}"
    );
    crate::delu_mobile::clear_safe();
    ws.update(cx, |_, cx| {
        crate::perf_hud::developer_mode_changed(false, cx)
    });
}

/// The same at a phone's 3x density: Pixels are logical on every backend, so the HUD keeps its
/// size and place when the window reports a 3x scale factor.
#[cfg(feature = "perf-hud")]
#[gpui::test]
fn the_perf_hud_keeps_its_size_at_three_x(cx: &mut TestAppContext) {
    let _hud = crate::perf_hud::test_lock();
    let (ws, cx) = open_with_note(cx);
    show_hud(cx, &ws, None);
    cx.simulate_scale_factor_change(3.0);
    for _ in 0..4 {
        draw(cx, &ws, (390., 780.));
    }
    assert_eq!(
        cx.update(|window, _| window.scale_factor()),
        3.0,
        "the window is at the phone's density"
    );
    let hud = cx.debug_bounds("perf-hud").expect("the HUD is drawn");
    assert_eq!(
        hud.size,
        size(px(HUD.0), px(HUD.1)),
        "the natural size does not follow the scale factor: {hud:?}"
    );
    assert!(
        hud.right() <= px(390.) && hud.bottom() <= px(780.),
        "inside the phone's window: {hud:?}"
    );
}

/// A corner saved at another window size is re-clamped for the window it is drawn in, never
/// shrunk: on a phone the old desktop corner still leaves the natural panel, clear of the dock.
#[cfg(feature = "perf-hud")]
#[gpui::test]
fn a_saved_hud_corner_is_re_clamped_on_a_phone(cx: &mut TestAppContext) {
    let _hud = crate::perf_hud::test_lock();
    let (ws, cx) = open_with_note(cx);
    show_hud(cx, &ws, Some((900., 700.)));
    draw(cx, &ws, (390., 780.));
    draw(cx, &ws, (390., 780.));
    let hud = cx.debug_bounds("perf-hud").expect("the HUD is drawn");
    assert_eq!(
        hud.size,
        size(px(HUD.0), px(HUD.1)),
        "the saved corner never sets the size: {hud:?}"
    );
    assert!(
        hud.origin.x >= px(8.) && hud.origin.y >= px(8.),
        "the old corner is inside: {hud:?}"
    );
    assert!(
        hud.right() <= px(390. - 8.) && hud.bottom() <= px(780. - 8.),
        "the old corner is clamped to the phone: {hud:?}"
    );
    let search = cx
        .debug_bounds("bb-search")
        .expect("the dock's search button");
    assert!(
        hud.bottom() <= search.top() - px(8.),
        "the clamped corner is above the dock: {hud:?} {search:?}"
    );
    ws.update(cx, |_, cx| {
        crate::perf_hud::developer_mode_changed(false, cx)
    });
}
