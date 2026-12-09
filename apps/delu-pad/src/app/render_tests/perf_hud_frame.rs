//! The Perf HUD's frame ring, end to end on the vendored GPUI: a drawn workspace reports all three
//! draw phases, and they are within the frame's total. Taffy 0.16 does its layout in prepaint, so
//! the request-layout phase is the views' own work and prepaint carries the layout engine.

use super::{draw, open};
use gpui::TestAppContext;
use gpui::render_counts::{FRAME_SAMPLES, FrameSample};

#[gpui::test]
fn a_drawn_frame_reports_its_phases(cx: &mut TestAppContext) {
    let _hud = crate::perf_hud::test_lock();
    let (ws, cx) = open(cx);
    gpui::render_counts::set_frame_recording(true);
    draw(cx, &ws, (1100., 800.));
    draw(cx, &ws, (1100., 800.));
    // The test platform draws without presenting; the scene counts are recorded at present.
    cx.update(|window, _| window.present_if_needed());
    let mut samples = [FrameSample::default(); FRAME_SAMPLES];
    let n = gpui::render_counts::copy_frames(&mut samples);
    let last = samples[..n].last().expect("a drawn frame");
    assert!(last.draw_ns > 0, "{last:?}");
    assert!(last.request_layout_ns > 0, "{last:?}");
    assert!(last.prepaint_ns > 0, "{last:?}");
    assert!(last.paint_ns > 0, "{last:?}");
    let phases = last
        .request_layout_ns
        .saturating_add(last.prepaint_ns)
        .saturating_add(last.paint_ns);
    assert!(phases <= last.draw_ns, "{last:?}");
    // The presented scene carries the window's chrome and every primitive is in the replay
    // log. (The test window's text system draws no glyph sprites, so only the quads are a
    // count the test can rely on.)
    assert!(last.scene.quads > 0, "{last:?}");
    assert!(last.scene.paint_operations >= last.scene.quads, "{last:?}");
    gpui::render_counts::set_frame_recording(false);
}

#[gpui::test]
fn a_cross_block_text_drag_draw_stays_under_the_frame_budget(cx: &mut TestAppContext) {
    use super::{body_text, caret_point, draw, open_with_text, select_text, text_blocks};
    let _hud = crate::perf_hud::test_lock();
    let (ws, cx) = open_with_text(
        cx,
        "# N\n\none two three four five\n\nsix seven eight nine ten\n",
    );
    draw(cx, &ws, (1200., 800.));
    let blocks = text_blocks(&ws, cx);
    let (a, _) = blocks[0];
    let (b, b_len) = blocks[1];
    select_text(&ws, cx, a, 4, 13);
    draw(cx, &ws, (1200., 800.));
    let press = caret_point(&ws, cx, a, 6) + gpui::point(gpui::px(2.), gpui::px(6.));
    let target =
        caret_point(&ws, cx, b, b_len.saturating_sub(3)) + gpui::point(gpui::px(2.), gpui::px(6.));
    cx.simulate_mouse_down(press, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(
        target,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::none(),
    );
    gpui::render_counts::set_frame_recording(true);
    draw(cx, &ws, (1200., 800.));
    cx.update(|window, _| window.present_if_needed());
    let mut samples = [FrameSample::default(); FRAME_SAMPLES];
    let n = gpui::render_counts::copy_frames(&mut samples);
    let last = samples[..n].last().expect("a drawn drag frame");
    eprintln!(
        "text drag draw_ns={} paint_ns={}",
        last.draw_ns, last.paint_ns
    );
    assert!(
        last.draw_ns < 50_000_000,
        "a cross-block drag frame stays under 50 ms: {last:?}"
    );
    gpui::render_counts::set_frame_recording(false);
    assert!(body_text(&ws, cx, a).contains("one"));
}
