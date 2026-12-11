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
