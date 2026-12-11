//! Paper mode (docs/plans/paper-mode.md): the still caret, Auto following the power
//! signals, and the Settings rows. The pure decision and the level override are unit
//! tests in `design/paper.rs` and `design/motion.rs`.

use super::{draw, open_with_note};
use crate::design::paper::{Paper, PaperPref, PowerSignals};
use crate::settings::Page;
use gpui::TestAppContext;

/// Leaves the thread as found: Auto, nothing known, no power override.
fn restore() {
    crate::design::paper::set(PaperPref::Auto, PowerSignals::NONE);
    crate::delu_reader::env::set_power_for_test(None);
    crate::settings::reset_paper_refresh_for_test();
}

/// Paper On: a key shows the caret and spawns no blink timer, so no frame is asked for
/// after the key's own (the blink budget of spec section 5).
#[gpui::test]
fn paper_on_holds_the_caret_still(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    let ed = ws
        .read_with(cx, |w, _| w.editor.clone())
        .expect("a note is open");
    draw(cx, &ws, (1360., 900.));
    assert!(crate::design::paper::set(PaperPref::On, PowerSignals::NONE));
    let spawned = |cx: &mut TestAppContext| ed.read_with(cx, |e, _| e.blink_spawns());
    let before = spawned(cx);
    for _ in 0..3 {
        ed.update_in(cx, |e, window, cx| e.restart_blink(window, cx));
    }
    cx.run_until_parked();
    assert_eq!(spawned(cx), before, "Paper On spawned a blink timer task");
    // And time passing spawns nothing either: the caret holds still.
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(3));
    cx.run_until_parked();
    assert_eq!(spawned(cx), before, "Paper On blinked while time passed");
    restore();
}

/// Auto follows the low-power signal through the real refresh (background read, 20 s
/// throttle reset by the test hook): active while saving, back when it ends.
#[gpui::test]
fn paper_auto_follows_low_power(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1360., 900.));
    crate::design::paper::set(PaperPref::Auto, PowerSignals::NONE);
    let refresh = |cx: &mut gpui::VisualTestContext| {
        crate::settings::reset_paper_refresh_for_test();
        cx.update(|_, cx| crate::settings::paper_refresh(cx));
        cx.run_until_parked();
    };
    crate::delu_reader::env::set_power_for_test(Some((Some(true), Some(true))));
    refresh(cx);
    assert_eq!(
        crate::design::paper::current(),
        Paper::Still,
        "Auto did not hold still in low power"
    );
    crate::delu_reader::env::set_power_for_test(Some((Some(true), Some(false))));
    refresh(cx);
    assert_eq!(
        crate::design::paper::current(),
        Paper::Off,
        "Auto stayed still after low power ended"
    );
    restore();
}

/// Auto changes only what a writer cannot feel: never paging, never ink.
#[gpui::test]
fn paper_auto_never_pages_or_recolours(cx: &mut TestAppContext) {
    let (_ws, _cx) = open_with_note(cx);
    crate::design::paper::set(
        PaperPref::Auto,
        PowerSignals {
            low_power: Some(true),
            hot: Some(true),
        },
    );
    assert_eq!(crate::design::paper::current(), Paper::Still);
    assert!(!crate::design::paper::paged(), "Auto paged");
    assert!(!crate::design::paper::ink(), "Auto recoloured");
    restore();
}

/// With Paper mode holding still, the Motion row is disabled: picking a segment there
/// changes nothing. With Paper off the same click picks (the control case).
#[gpui::test]
fn the_motion_row_is_disabled_in_paper_mode(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    ws.update(cx, |w, cx| w.open_settings(Page::Appearance, cx));
    crate::design::paper::set(PaperPref::On, PowerSignals::NONE);
    draw(cx, &ws, (1440., 900.));
    let track = cx
        .debug_bounds("motion")
        .expect("the Motion segmented track is drawn");
    cx.simulate_click(track.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    assert_eq!(
        crate::settings::prefs().motion,
        "",
        "the disabled Motion row took a pick"
    );
    // Control: Paper off, the same click picks the middle segment (Gentle).
    crate::design::paper::set(PaperPref::Off, PowerSignals::NONE);
    draw(cx, &ws, (1440., 900.));
    let track = cx
        .debug_bounds("motion")
        .expect("the Motion segmented track is drawn");
    cx.simulate_click(track.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    assert_eq!(
        crate::settings::prefs().motion,
        "low",
        "the enabled Motion row did not take the pick"
    );
    cx.update(|_, _cx| {
        let mut p = crate::settings::prefs();
        p.motion = String::new();
        crate::settings::save(&p).ok();
    });
    restore();
}

/// The words Paper mode's row offers: Auto only where the platform can see the battery
/// saver (not the web build). A cfg test on the row's options (spec section 6).
#[test]
fn the_web_build_offers_off_and_on() {
    let words = crate::settings::paper_setting_words();
    #[cfg(target_family = "wasm")]
    assert_eq!(words, &["off", "on"]);
    #[cfg(not(target_family = "wasm"))]
    assert_eq!(words, &["off", "", "on"]);
    for w in words {
        let pref = PaperPref::from_setting(w);
        assert_eq!(pref.to_setting(), *w, "{w}");
    }
}

/// Paper On: surfaces open at their end state on the first frame (the palette here);
/// the level is Off, so nothing asks for another frame.
#[gpui::test]
fn nothing_animates_in_paper_mode(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1360., 900.));
    crate::design::paper::set(PaperPref::On, PowerSignals::NONE);
    assert_eq!(
        crate::design::motion::level(),
        crate::design::motion::Level::Off
    );
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| w.open_search(window, cx));
    });
    draw(cx, &ws, (1360., 900.));
    assert!(
        ws.read_with(cx, |w, _| w.search_open),
        "the palette did not open at its end state"
    );
    restore();
}

/// A long note of short paragraphs, for paging.
fn long_note() -> String {
    let mut text = String::from("# Parking\n");
    for i in 0..80 {
        text.push_str(&format!("\nParagraph {i} about parking quotas and rent.\n"));
    }
    text.push_str("\nThe last word.\n");
    text
}

fn scroll_top(ws: &gpui::Entity<crate::app::Workspace>, cx: &mut gpui::VisualTestContext) -> f32 {
    f32::from(ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .expect("a note is open")
            .read(cx)
            .page
            .scroll_top_px()
    }))
}

fn wheel(cx: &mut gpui::VisualTestContext, dy: f32) {
    cx.simulate_event(gpui::ScrollEvent {
        position: gpui::point(gpui::px(600.), gpui::px(500.)),
        delta: gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(dy))),
        modifiers: gpui::Modifiers::none(),
        touch_phase: gpui::TouchPhase::Moved,
        source: gpui::ScrollSource::Pointer,
    });
    cx.run_until_parked();
}

/// Paper On: a wheel gesture turns exactly one page, however hard it flings; the rest of
/// the gesture moves nothing.
#[gpui::test]
fn a_wheel_gesture_turns_one_page(cx: &mut TestAppContext) {
    let (ws, cx) = crate::app::render_tests::open_with_text(cx, &long_note());
    draw(cx, &ws, (1000., 900.));
    crate::design::paper::set(PaperPref::On, PowerSignals::NONE);
    let at0 = scroll_top(&ws, cx);
    wheel(cx, -30.);
    assert_eq!(scroll_top(&ws, cx), at0, "30px turned a page");
    wheel(cx, -30.);
    let at1 = scroll_top(&ws, cx);
    assert!(at1 > at0, "60px in one gesture did not turn a page");
    wheel(cx, -400.);
    assert_eq!(
        scroll_top(&ws, cx),
        at1,
        "the same gesture turned a second page"
    );
    restore();
}

/// Paper On: a finger pan does not follow the finger; on release past 48px one page turns,
/// and the fling steps after it move nothing.
#[gpui::test]
fn a_swipe_turns_one_page(cx: &mut TestAppContext) {
    let (ws, cx) = crate::app::render_tests::open_with_text(cx, &long_note());
    draw(cx, &ws, (390., 844.));
    crate::design::paper::set(PaperPref::On, PowerSignals::NONE);
    let at0 = scroll_top(&ws, cx);
    let touch = |cx: &mut gpui::VisualTestContext, dy: f32, phase: gpui::TouchPhase| {
        cx.simulate_event(gpui::ScrollEvent {
            position: gpui::point(gpui::px(150.), gpui::px(500.)),
            delta: gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(dy))),
            modifiers: gpui::Modifiers::none(),
            touch_phase: phase,
            source: gpui::ScrollSource::Touch,
        });
        cx.run_until_parked();
    };
    touch(cx, 0., gpui::TouchPhase::Started);
    touch(cx, -30., gpui::TouchPhase::Moved);
    touch(cx, -30., gpui::TouchPhase::Moved);
    assert_eq!(scroll_top(&ws, cx), at0, "the page followed the finger");
    touch(cx, 0., gpui::TouchPhase::Ended);
    let at1 = scroll_top(&ws, cx);
    assert!(at1 > at0, "the release did not turn a page");
    touch(cx, -200., gpui::TouchPhase::Moved);
    assert_eq!(scroll_top(&ws, cx), at1, "the fling turned another page");
    restore();
}

/// Paper On: typing (here, a caret move) that takes the caret off the page steps the view
/// so the caret's line is the second line of the page.
#[gpui::test]
fn typing_off_the_page_steps_the_view(cx: &mut TestAppContext) {
    use crate::editor::core::{Pos, Selection};
    let (ws, cx) = crate::app::render_tests::open_with_text(cx, &long_note());
    draw(cx, &ws, (1000., 900.));
    crate::design::paper::set(PaperPref::On, PowerSignals::NONE);
    let ed = ws
        .read_with(cx, |w, _| w.editor.clone())
        .expect("a note is open");
    // A paragraph well inside the note (the last page clamps to the note's end instead:
    // its caret line cannot be second while the page fills from above).
    let target = ed.update_in(cx, |e, window, cx| {
        let mut blocks = Vec::new();
        e.core.doc.for_each_block(|b| blocks.push(b.id));
        let target = blocks[55];
        let end = e.core.text_of(target).map_or(0, |t| t.text.chars().count());
        e.core.sel = Selection::caret(Pos::new(target, end));
        e.changed(window, cx);
        target
    });
    draw(cx, &ws, (1000., 900.));
    // The harness replays the cached editor between draws; notify so each refine frame
    // re-lays the page at the new scroll (the real frame loop re-renders on refresh).
    for _ in 0..6 {
        ed.update(cx, |_, cx| cx.notify());
        draw(cx, &ws, (1000., 900.));
    }
    ed.read_with(cx, |e, _| {
        assert!(
            e.page.scroll_top_px() > gpui::px(0.),
            "the view did not step"
        );
        let view = e.page.viewport_bounds();
        let bounds = e
            .block_bounds
            .borrow()
            .get(&target)
            .copied()
            .expect("the target block is laid out");
        let line = f32::from(bounds.size.height);
        let below_top = f32::from(bounds.top() - view.top());
        assert!(
            below_top >= -1. && below_top < line * 2. + 4.,
            "the caret line is not second on the page: {below_top}px under the top \
             (bounds top {}, view top {}, scroll {}, line {line})",
            f32::from(bounds.top()),
            f32::from(view.top()),
            f32::from(e.page.scroll_top_px())
        );
    });
    restore();
}

/// Paper On in the light look: the page and the note's ink are black on white, with a
/// document theme applied (the spec's slice-3 render test).
#[gpui::test]
fn paper_ink_draws_black_on_white(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1360., 900.));
    let was_dark = crate::theme::dark();
    crate::theme::set_dark(false);
    crate::design::paper::set(PaperPref::On, PowerSignals::NONE);
    let eq = |what: &str, got: gpui::Hsla, want: u32| {
        let g = gpui::Rgba::from(got);
        let q = |v: f32| (v * 255.).round() as u32;
        assert_eq!((q(g.r) << 16) | (q(g.g) << 8) | q(g.b), want, "{what}");
    };
    eq(
        "the page",
        crate::delu_theme::color(crate::delu_theme::Token::Paper),
        0xffffff,
    );
    eq(
        "the ink",
        crate::delu_theme::color(crate::delu_theme::Token::Ink),
        0x000000,
    );
    eq(
        "the note text",
        crate::editor_theme::Theme::text(),
        0x000000,
    );
    // The title's own colour if a theme sets one, else the body ink (render.rs's rule).
    let title = crate::themes::active()
        .color("title.color")
        .unwrap_or_else(crate::editor_theme::Theme::text);
    eq("the title", title, 0x000000);
    crate::theme::set_dark(was_dark);
    restore();
}

fn token_is(t: crate::delu_theme::Token, want: gpui::Hsla) -> bool {
    gpui::Rgba::from(crate::delu_theme::color(t)) == gpui::Rgba::from(want)
}

/// The Black dark style: the note page and the sidebar paint pure black, everything else
/// keeps its warm dark value (spec section 9.7, with a document theme applied).
#[gpui::test]
fn black_dark_paints_a_black_page_and_sidebar(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1360., 900.));
    let was_dark = crate::theme::dark();
    let was_black = crate::theme::black_dark();
    crate::theme::set_dark(true);
    crate::theme::set_black_style(true);
    crate::design::paper::set(PaperPref::Auto, PowerSignals::NONE);
    let black: gpui::Hsla = gpui::rgb(0x000000).into();
    assert!(
        token_is(crate::delu_theme::Token::Paper, black),
        "the note page"
    );
    assert!(
        token_is(crate::delu_theme::Token::Paper2, black),
        "the sidebar"
    );
    assert!(
        token_is(
            crate::delu_theme::Token::Paper3,
            crate::delu_theme::dark(crate::delu_theme::Token::Paper3)
        ),
        "elevation surfaces stay warm dark grey"
    );
    crate::theme::set_dark(was_dark);
    crate::theme::set_black_style(was_black);
    restore();
}

/// Paper On in the dark look uses Black whatever the style says; Auto never recolours.
#[gpui::test]
fn paper_on_in_the_dark_look_is_black_whatever_the_style(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1360., 900.));
    let was_dark = crate::theme::dark();
    let was_black = crate::theme::black_dark();
    crate::theme::set_dark(true);
    crate::theme::set_black_style(false);
    let black: gpui::Hsla = gpui::rgb(0x000000).into();
    crate::design::paper::set(PaperPref::On, PowerSignals::NONE);
    assert!(
        token_is(crate::delu_theme::Token::Paper, black),
        "Paper On in dark"
    );
    assert!(
        token_is(crate::delu_theme::Token::Paper2, black),
        "Paper On in dark"
    );
    crate::design::paper::set(
        PaperPref::Auto,
        PowerSignals {
            low_power: Some(true),
            hot: None,
        },
    );
    assert!(
        token_is(
            crate::delu_theme::Token::Paper,
            crate::delu_theme::dark(crate::delu_theme::Token::Paper)
        ),
        "Auto recoloured the dark page"
    );
    crate::theme::set_dark(was_dark);
    crate::theme::set_black_style(was_black);
    restore();
}

/// Settings › Dark style: picking Black stores the key and turns the style on; in the
/// light look the row is disabled and a pick changes nothing.
#[gpui::test]
fn the_dark_style_row_picks_black_only_in_the_dark_look(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    ws.update(cx, |w, cx| w.open_settings(Page::Appearance, cx));
    let black_spot = |cx: &mut gpui::VisualTestContext| {
        let track = cx
            .debug_bounds("dark-style")
            .expect("the Dark style track is drawn");
        gpui::point(
            track.left() + track.size.width * 0.75,
            track.top() + track.size.height / 2.,
        )
    };
    // Light look: disabled.
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.appearance = "light".into(), cx)
    });
    draw(cx, &ws, (1440., 900.));
    let spot = black_spot(cx);
    cx.simulate_click(spot, gpui::Modifiers::none());
    cx.run_until_parked();
    assert_eq!(
        crate::settings::prefs().dark_style,
        "",
        "the disabled Dark style row took a pick in the light look"
    );
    // Dark look: Black picks and applies.
    ws.update(cx, |w, cx| w.set_pref(|p| p.appearance = "dark".into(), cx));
    draw(cx, &ws, (1440., 900.));
    let spot = black_spot(cx);
    cx.simulate_click(spot, gpui::Modifiers::none());
    cx.run_until_parked();
    assert_eq!(crate::settings::prefs().dark_style, "black");
    assert!(crate::theme::black_dark(), "the black style did not apply");
    cx.update(|_, _cx| {
        let mut p = crate::settings::prefs();
        p.appearance = String::new();
        p.dark_style = String::new();
        crate::settings::save(&p).ok();
    });
    cx.update(|_, cx| crate::settings::sync_dark(cx));
    restore();
}
