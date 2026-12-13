//! Getting started (docs/spec/specs/getting-started.md): the pop-up flow on a real
//! window — bounds at desktop and phone widths, skip/finish writing `seen`, appearance
//! picks writing the Settings keys, consent layering, keyboard completion, and the
//! motion contract (no frames at Off, none idle after arrival).

use super::{consent_open, draw, fake_bridge_http, open_with_note, plain_frame, ready_remote};
use crate::app::Workspace;
use gpui::{Bounds, Entity, Modifiers, Pixels, TestAppContext, VisualTestContext, px};

fn open_flow(ws: &Entity<Workspace>, cx: &mut VisualTestContext, step: usize) {
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.getting_started_seen = false, cx);
        w.gs_open_at(step, false, cx);
    });
}

fn card(cx: &mut VisualTestContext) -> Bounds<Pixels> {
    cx.debug_bounds("gs-card").expect("the card is drawn")
}

fn seen() -> bool {
    crate::settings::prefs().getting_started_seen
}

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let b = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is drawn"));
    cx.simulate_click(b.center(), Modifiers::none());
    cx.run_until_parked();
}

/// The animation frames the window asks for after one plain frame, delivered the way the
/// harness's `draw` delivers them. A flow at rest (or at Motion Off) asks for none beyond
/// whatever the settled window already asks for.
fn drain_frames(cx: &mut VisualTestContext) -> usize {
    let mut total = 0;
    for _ in 0..16 {
        let ran = cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
        if ran == 0 {
            break;
        }
        total += ran;
        cx.update(|window, cx| window.draw(cx).clear(cx));
    }
    total
}

#[test]
fn getting_started_seen_defaults_false_and_round_trips() {
    let fresh = crate::settings::Preferences::default();
    assert!(
        !fresh.getting_started_seen,
        "a fresh device has not seen the flow"
    );
    let mut seen_prefs = crate::settings::Preferences::default();
    seen_prefs.getting_started_seen = true;
    let json = serde_json::to_string(&seen_prefs).expect("serializes");
    let back: crate::settings::Preferences = serde_json::from_str(&json).expect("reads back");
    assert!(
        back.getting_started_seen,
        "the flag survives a save and load"
    );
    let old: crate::settings::Preferences =
        serde_json::from_str("{}").expect("an old file without the key reads");
    assert!(!old.getting_started_seen, "a missing key takes the default");
}

#[test]
fn a_stored_tour_seen_is_unread_and_the_flow_still_shows() {
    // Owner, 13 Dec 2026: the tour never shipped. Its key is gone with the tour; a stored
    // value is simply unread, so the flow still shows to everyone once.
    let p: crate::settings::Preferences =
        serde_json::from_str(r#"{"joyride_seen":true}"#).expect("an old file reads");
    assert!(!p.getting_started_seen, "the flow still shows once");
}

#[test]
fn the_flow_walks_four_screens_and_back() {
    let mut f = crate::getting_started::Flow::default();
    f.start(0, true);
    assert!(f.open && f.step == 0);
    assert!(!f.back(), "no Back on the first screen");
    assert!(f.next() && f.step == 1);
    assert!(f.next() && f.step == 2);
    assert!(f.next() && f.step == 3);
    assert!(
        !f.next(),
        "the primary on screen 4 ends the flow, not advances"
    );
    assert!(f.back() && f.step == 2);
    f.end();
    assert!(!f.open && !f.next(), "a closed flow stays closed");
}

#[test]
fn the_folder_chip_names_the_notes_path() {
    let home = std::path::Path::new("/Users/me");
    assert_eq!(
        crate::getting_started::short_dir(
            std::path::Path::new("/Users/me/Documents/Delupad/notes"),
            Some(home),
        ),
        "Documents/Delupad/notes"
    );
    assert_eq!(
        crate::getting_started::short_dir(std::path::Path::new("/Users/me/Elsewhere"), Some(home)),
        "~/Elsewhere"
    );
}

#[test]
fn markdown_in_the_top_two_levels_counts_deeper_does_not() {
    let base = std::env::temp_dir().join(format!("delu-gs-md-{}", std::process::id()));
    let nested = base.join("sub").join("deep");
    std::fs::create_dir_all(&nested).expect("dirs");
    let _ = std::fs::remove_file(base.join("sub").join("a.md"));
    assert!(
        !crate::getting_started::has_markdown_top2(&base),
        "no notes yet"
    );
    std::fs::write(nested.join("c.md"), "deep").expect("deep note");
    assert!(
        !crate::getting_started::has_markdown_top2(&base),
        "level three is past the look"
    );
    std::fs::write(base.join("sub").join("a.md"), "note").expect("note");
    assert!(
        crate::getting_started::has_markdown_top2(&base),
        "level two counts"
    );
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn fog_and_draw_settle_by_level() {
    use crate::design::motion::{FOG_FADE, Level, MEDIUM};
    assert_eq!(
        crate::getting_started::fog_factor_at(true, true, FOG_FADE, Level::Off),
        0.,
        "Off shows no veil"
    );
    assert_eq!(
        crate::getting_started::fog_factor_at(false, true, FOG_FADE, Level::Gentle),
        1.,
        "Gentle jumps"
    );
    assert_eq!(
        crate::getting_started::fog_factor_at(false, true, FOG_FADE, Level::Playful),
        1.,
        "Playful lands"
    );
    let mid = crate::getting_started::fog_factor_at(false, true, FOG_FADE / 2, Level::Playful);
    assert!(mid > 0. && mid < 1., "Playful crossfades: {mid}");
    assert_eq!(
        crate::getting_started::draw_factor(MEDIUM, Level::Off),
        1.,
        "Off draws at once"
    );
    assert_eq!(
        crate::getting_started::draw_factor(MEDIUM, Level::Playful),
        1.
    );
    assert!(crate::getting_started::draw_factor(std::time::Duration::ZERO, Level::Playful) < 1.);
}

#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn flow_makes_no_ai_call(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1360., 900.));
    ready_remote(&ws, cx);
    draw(cx, &ws, (1360., 900.));
    let mock = fake_bridge_http(&ws, cx).0;
    open_flow(&ws, cx, 0);
    draw(cx, &ws, (1360., 900.));
    for _ in 0..3 {
        ws.update_in(cx, |w, window, cx| w.gs_next(window, cx));
        draw(cx, &ws, (1360., 900.));
    }
    // Screen 4 picks, each through its Settings write.
    ws.update(cx, |w, cx| {
        w.gs_set_look(2, cx);
        w.gs_set_theme("craft", cx);
        w.gs_set_doc_size(2, cx);
        w.gs_toggle_fog(cx);
    });
    draw(cx, &ws, (1360., 900.));
    ws.update_in(cx, |w, window, cx| w.gs_end(window, cx));
    draw(cx, &ws, (1360., 900.));
    // Reopen and skip again.
    open_flow(&ws, cx, 0);
    draw(cx, &ws, (1360., 900.));
    ws.update_in(cx, |w, window, cx| w.gs_end(window, cx));
    cx.run_until_parked();
    assert_eq!(mock.calls(), 0, "the flow made no AI call");
    assert!(!consent_open(&ws, cx), "the flow asked for no consent");
}

#[gpui::test]
fn skip_advances_and_done_write_seen(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);

    // Skip, from screen 1: advances one screen, writes nothing yet.
    open_flow(&ws, cx, 0);
    draw(cx, &ws, (1440., 900.));
    click(cx, "gs-skip");
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        ws.read_with(cx, |w, _| w.getting_started.step),
        1,
        "Skip moves to the next screen"
    );
    assert!(!seen(), "Skip before the last screen writes nothing");
    assert!(cx.debug_bounds("gs-card").is_some(), "the card is still up");

    // The close affordance, from screen 2.
    open_flow(&ws, cx, 1);
    draw(cx, &ws, (1440., 900.));
    click(cx, "gs-close-x");
    draw(cx, &ws, (1440., 900.));
    assert!(seen(), "close writes seen");
    assert!(cx.debug_bounds("gs-card").is_none());

    // Esc, from screen 3.
    open_flow(&ws, cx, 2);
    draw(cx, &ws, (1440., 900.));
    ws.update_in(cx, |w, window, cx| {
        assert!(w.gs_key("escape", window, cx), "Esc is the flow's");
    });
    draw(cx, &ws, (1440., 900.));
    assert!(seen(), "Esc writes seen");
    assert!(cx.debug_bounds("gs-card").is_none());

    // System Back (the nav ladder), from screen 2.
    open_flow(&ws, cx, 1);
    draw(cx, &ws, (1440., 900.));
    ws.update_in(cx, |w, window, cx| w.nav_close_layer(window, cx));
    draw(cx, &ws, (1440., 900.));
    assert!(seen(), "Back writes seen");
    assert!(cx.debug_bounds("gs-card").is_none());

    // Start writing, screen 4's primary.
    open_flow(&ws, cx, 3);
    draw(cx, &ws, (1440., 900.));
    click(cx, "gs-next");
    draw(cx, &ws, (1440., 900.));
    assert!(seen(), "Start writing writes seen");
    assert!(cx.debug_bounds("gs-card").is_none());

    // Skip on the last screen finishes, like Start writing.
    open_flow(&ws, cx, 3);
    draw(cx, &ws, (1440., 900.));
    click(cx, "gs-skip");
    draw(cx, &ws, (1440., 900.));
    assert!(seen(), "Skip on screen 4 writes seen");
    assert!(cx.debug_bounds("gs-card").is_none());
    crate::design::motion::set_test_level(None);
}

#[gpui::test]
fn appearance_picks_write_the_settings_keys(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    open_flow(&ws, cx, 3);
    draw(cx, &ws, (1440., 900.));
    assert!(
        cx.debug_bounds("gs-sample").is_some(),
        "the sample page is drawn"
    );
    assert!(
        cx.debug_bounds("gs-thumb-feishu").is_some(),
        "bundled thumbs are drawn"
    );

    ws.update(cx, |w, cx| w.gs_set_look(2, cx));
    assert_eq!(crate::settings::prefs().appearance, "dark");
    ws.update(cx, |w, cx| w.gs_set_look(1, cx));
    assert_eq!(crate::settings::prefs().appearance, "light");
    ws.update(cx, |w, cx| w.gs_set_look(0, cx));
    assert_eq!(crate::settings::prefs().appearance, "");

    ws.update(cx, |w, cx| w.gs_set_theme("craft", cx));
    assert_eq!(crate::settings::prefs().theme_id(), "craft");
    assert!(
        !crate::settings::prefs().feishu,
        "Craft clears the Delu base flag"
    );
    ws.update(cx, |w, cx| w.gs_set_theme("feishu", cx));
    assert_eq!(crate::settings::prefs().theme_id(), "feishu");
    assert!(crate::settings::prefs().feishu, "Delu sets its base flag");

    ws.update(cx, |w, cx| w.gs_set_doc_size(2, cx));
    assert_eq!(crate::settings::prefs().doc_size, "large");
    ws.update(cx, |w, cx| w.gs_set_doc_size(0, cx));
    assert_eq!(crate::settings::prefs().doc_size, "small");
    ws.update(cx, |w, cx| w.gs_set_doc_size(1, cx));
    assert_eq!(crate::settings::prefs().doc_size, "");

    // The fog switch itself, clicked where it paints.
    draw(cx, &ws, (1440., 900.));
    let before = crate::settings::paragraph_focus();
    click(cx, "gs-fog");
    assert_eq!(
        crate::settings::paragraph_focus(),
        !before,
        "the switch writes paragraph_focus"
    );
    draw(cx, &ws, (1440., 900.));
    assert!(
        cx.debug_bounds("gs-sample").is_some(),
        "the preview follows the pick"
    );
    click(cx, "gs-fog");
    assert_eq!(crate::settings::paragraph_focus(), before);
    crate::design::motion::set_test_level(None);
}

#[gpui::test]
fn reopen_preselects_current_prefs_and_keeps_seen(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    ws.update(cx, |w, cx| {
        w.set_pref(
            |p| {
                p.getting_started_seen = true;
                p.appearance = "dark".into();
                p.doc_size = "large".into();
                p.paragraph_focus = false;
            },
            cx,
        );
    });
    ws.update_in(cx, |w, window, cx| w.gs_reopen(window, cx));
    assert_eq!(
        ws.read_with(cx, |w, _| w.getting_started.step),
        1,
        "reopen starts at screen 2"
    );
    draw(cx, &ws, (1440., 900.));
    assert!(cx.debug_bounds("gs-card").is_some(), "the flow is up");
    let p = crate::settings::prefs();
    assert_eq!(p.appearance, "dark", "the stored look preselects");
    assert_eq!(p.doc_size, "large", "the stored size preselects");
    assert!(!p.paragraph_focus, "the stored fog preselects");
    ws.update_in(cx, |w, window, cx| w.gs_end(window, cx));
    assert!(seen(), "closing a reopened flow leaves seen true");
}

#[gpui::test]
fn consent_hides_the_flow_and_it_resumes_on_the_same_screen(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1440., 900.));
    ready_remote(&ws, cx);
    open_flow(&ws, cx, 2);
    draw(cx, &ws, (1440., 900.));
    assert!(cx.debug_bounds("gs-card").is_some());
    ws.update(cx, |_, cx| crate::delu_consent::review(cx));
    draw(cx, &ws, (1440., 900.));
    assert!(
        cx.debug_bounds("gs-card").is_none(),
        "consent covers the flow"
    );
    assert!(
        cx.debug_bounds("consent-sheet").is_some(),
        "the consent sheet is up"
    );
    assert!(!seen(), "hiding writes nothing");
    ws.update(cx, |w, cx| w.consent_dismiss(cx));
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        ws.read_with(cx, |w, _| w.getting_started.step),
        2,
        "the flow resumes on the same screen"
    );
    assert!(cx.debug_bounds("gs-card").is_some(), "the card redraws");
    assert!(!seen(), "seen still untouched");
    crate::design::motion::set_test_level(None);
}

#[gpui::test]
fn card_stays_inside_the_pane_at_1440_1024_and_390(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    open_flow(&ws, cx, 0);
    for (w, h) in [(1440., 900.), (1024., 768.), (390., 844.)] {
        draw(cx, &ws, (w, h));
        let card = card(cx);
        assert!(
            card.origin.x >= px(0.)
                && card.origin.y >= px(0.)
                && card.right() <= px(w)
                && card.bottom() <= px(h),
            "the card ends inside the {w}x{h} window: {card:?}"
        );
        if w >= 1000. {
            assert!(
                card.origin.y >= px(44.) && card.bottom() <= px(h - 28.),
                "clear of top bar and status strip at {w}: {card:?}"
            );
        } else {
            assert!(
                card.bottom() >= px(h - 1.) && card.origin.x < px(1.),
                "a bottom sheet at 390: {card:?}"
            );
            let next = cx.debug_bounds("gs-next").expect("the primary control");
            assert!(
                next.size.height >= px(48.),
                "phone controls are 48 px: {next:?}"
            );
        }
    }
    // Screen 4 on the phone: still inside, thumbs at touch height.
    ws.update_in(cx, |w, window, cx| {
        w.gs_next(window, cx);
        w.gs_next(window, cx);
        w.gs_next(window, cx);
    });
    draw(cx, &ws, (390., 844.));
    let card = card(cx);
    assert!(
        card.bottom() <= px(844.) && card.origin.y >= px(0.),
        "{card:?}"
    );
    // The action row is pinned: reachable at 844 and at a shorter 667 height without
    // scrolling the sheet.
    let next = cx.debug_bounds("gs-next").expect("Start writing");
    assert!(
        next.bottom() <= px(844.),
        "the action row is inside the viewport at 844: {next:?}"
    );
    draw(cx, &ws, (390., 667.));
    let next = cx.debug_bounds("gs-next").expect("Start writing");
    assert!(
        next.bottom() <= px(667.),
        "the action row is inside the viewport at 667: {next:?}"
    );
    let thumb = cx.debug_bounds("gs-thumb-feishu").expect("a page thumb");
    assert!(thumb.size.height >= px(48.), "thumbs are 48 px: {thumb:?}");
    for sel in ["gs-look", "gs-doc-size"] {
        let seg = cx.debug_bounds(sel).expect("a segmented track");
        assert!(
            seg.size.height >= px(48.),
            "phone segments are 48 px touch targets: {sel} {seg:?}"
        );
    }
}

#[gpui::test]
fn keyboard_only_completion(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    open_flow(&ws, cx, 0);
    draw(cx, &ws, (1440., 900.));
    assert!(
        cx.debug_bounds("gs-next").is_some(),
        "the primary control is there"
    );
    // Real key dispatch, as the browser sends it: Enter on the focused primary walks
    // the screens (no folder choice gates Begin on screen 1), and on screen 4 the
    // focused Start writing button takes Enter itself.
    for expected in [1usize, 2, 3] {
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert_eq!(ws.read_with(cx, |w, _| w.getting_started.step), expected);
        draw(cx, &ws, (1440., 900.));
    }
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(
        !ws.read_with(cx, |w, _| w.getting_started.open),
        "Enter on Start writing ends the flow"
    );
    assert!(seen(), "keyboard completion writes seen");

    // Screen 4's controls from the keyboard: arrows move and pick in the segmented
    // groups, Space works the switch, all with real key dispatch.
    open_flow(&ws, cx, 3);
    draw(cx, &ws, (1440., 900.));
    // Clicking a segment picks it but (by design, `focus::control`) does not take the
    // focus; Tab does. Probe with Tab + Right until the arrow lands in the group:
    // Right on the stops before it (close, buttons) does nothing on this screen.
    ws.update(cx, |w, cx| w.gs_set_look(1, cx));
    for _ in 0..10 {
        cx.simulate_keystrokes("tab");
        cx.simulate_keystrokes("right");
        cx.run_until_parked();
        if crate::settings::prefs().appearance == "dark" {
            break;
        }
    }
    assert_eq!(
        crate::settings::prefs().appearance,
        "dark",
        "Right in the group picks Dark"
    );
    cx.simulate_keystrokes("left");
    cx.run_until_parked();
    assert_eq!(
        crate::settings::prefs().appearance,
        "light",
        "Left picks back"
    );
    // The fog switch: Tab on until Space toggles it (Space on a segment only re-picks
    // it; the switch comes before the footer stops, so the probe stops there). GPUI
    // activates a focused control on the key release, which the test platform's
    // keystroke dispatch does not send, so release Space by hand after its press.
    let before = crate::settings::paragraph_focus();
    for _ in 0..10 {
        cx.simulate_keystrokes("tab");
        cx.simulate_keystrokes("space");
        let keystroke = gpui::Keystroke::parse("space").expect("space parses");
        cx.update(|window, cx| {
            use gpui::InputEvent as _;
            window.dispatch_event(gpui::KeyUpEvent { keystroke }.to_platform_input(), cx);
        });
        cx.run_until_parked();
        if crate::settings::paragraph_focus() != before {
            break;
        }
    }
    assert_ne!(
        crate::settings::paragraph_focus(),
        before,
        "Space on the focused switch toggles it"
    );
    crate::design::motion::set_test_level(None);
}

#[gpui::test]
fn getting_started_no_frames_at_motion_off(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1440., 900.));
    plain_frame(cx);
    // The settled window's own per-drain count wobbles by a frame or two under load;
    // its ceiling over a few drains is the baseline an Off screen must not exceed.
    let baseline = (0..6)
        .map(|_| {
            let n = drain_frames(cx);
            plain_frame(cx);
            n
        })
        .max()
        .unwrap_or(0);

    open_flow(&ws, cx, 0);
    for step in 0..4 {
        plain_frame(cx);
        let card = card(cx);
        assert!(
            card.origin.x >= px(0.) && card.right() <= px(1440.) && card.bottom() <= px(900.),
            "screen {step} is at its placed bounds on the first frame: {card:?}"
        );
        // The opening frame itself may queue one redraw (the scope takes focus to the
        // primary button); after it lands, an Off screen change asks for nothing.
        let first = drain_frames(cx);
        if step == 0 {
            assert!(
                first <= baseline + 4,
                "opening asked for more than the focus frame: {first} vs baseline {baseline}"
            );
        } else {
            assert!(
                first <= baseline + 2,
                "Motion Off asked for frames into screen {step}: {first} vs baseline {baseline}"
            );
        }
        plain_frame(cx);
        assert!(
            drain_frames(cx) <= baseline + 2,
            "Motion Off asked for animation frames on screen {step}"
        );
        if step < 3 {
            ws.update_in(cx, |w, window, cx| w.gs_next(window, cx));
        }
    }
    crate::design::motion::set_test_level(None);
}

#[gpui::test]
fn getting_started_idle_after_arrival_requests_no_frames(cx: &mut TestAppContext) {
    // Playful at the real clock: every arrival is finite (long token, peek, pop, draw),
    // so once it has landed the flow asks for no frame beyond what the settled window
    // behind it already asks for (the caret's own indications). One frame's worth of
    // queued animation callbacks, measured the same way before and after.
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1440., 900.));
    let asked = |cx: &mut VisualTestContext| {
        plain_frame(cx);
        cx.update(|window, cx| window.simulate_next_frame(cx))
    };
    // Let the settled window's own finite arrivals finish (the long token is 400 ms)
    // before reading its per-frame count.
    let mut baseline = asked(cx);
    for _ in 0..40 {
        std::thread::sleep(std::time::Duration::from_millis(25));
        baseline = asked(cx);
    }

    let settled = |cx: &mut VisualTestContext| {
        for _ in 0..3000 {
            if asked(cx) == baseline {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        false
    };
    open_flow(&ws, cx, 0);
    for step in 0..4 {
        assert!(
            settled(cx),
            "screen {step} never settled to the window's own frame count (baseline {baseline})"
        );
        assert!(cx.debug_bounds("gs-card").is_some());
        if step < 3 {
            ws.update_in(cx, |w, window, cx| w.gs_next(window, cx));
        }
    }
}

#[gpui::test]
fn dark_and_light_cards_draw_in_both_looks(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    for look in ["light", "dark"] {
        ws.update(cx, |w, cx| {
            w.set_pref(|p| p.appearance = look.into(), cx);
            w.gs_open_at(0, false, cx);
        });
        draw(cx, &ws, (1440., 900.));
        assert!(
            cx.debug_bounds("gs-card").is_some(),
            "the card draws in the {look} look"
        );
    }
    crate::design::motion::set_test_level(None);
}

#[gpui::test]
fn folder_step_shows_keep_for_a_folder_without_markdown(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    let dir = std::env::temp_dir().join(format!("delu-gs-keep-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dirs");
    open_flow(&ws, cx, 0);
    ws.update(cx, |w, _| {
        w.getting_started.pending_folder = Some(dir.clone())
    });
    draw(cx, &ws, (1440., 900.));
    assert!(
        cx.debug_bounds("gs-folder-keep").is_some(),
        "Keep is offered for a folder with no Markdown notes"
    );
    click(cx, "gs-folder-pick");
    cx.run_until_parked();
    // Begin was never gated on the folder choice: the primary still advances.
    ws.update_in(cx, |w, window, cx| w.gs_next(window, cx));
    assert_eq!(ws.read_with(cx, |w, _| w.getting_started.step), 1);
    let _ = std::fs::remove_dir_all(&dir);
    crate::design::motion::set_test_level(None);
}

#[gpui::test]
fn beta_first_run_creates_the_default_only_on_continue(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    let target = crate::store::Store::default_dir();
    assert!(
        !target.exists(),
        "nothing is created before the flow answers"
    );
    let parent = target.parent().expect("the Delupad parent").to_path_buf();
    open_flow(&ws, cx, 0);
    ws.update(cx, |w, cx| {
        w.getting_started.awaiting_create = true;
        w.gs_refresh_folder_line();
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    assert!(
        cx.debug_bounds("gs-folder-place").is_some(),
        "Choose another place is offered on a beta first run"
    );
    assert!(
        !target.exists(),
        "still nothing created while screen 1 shows"
    );
    click(cx, "gs-next");
    cx.run_until_parked();
    assert!(
        !ws.read_with(cx, |w, _| w.getting_started.awaiting_create),
        "continuing creates the library"
    );
    assert!(
        crate::store::Store::is_library(&target),
        "the default notes folder now exists as a library"
    );
    let _ = std::fs::remove_dir_all(&parent);
    crate::design::motion::set_test_level(None);
}

#[gpui::test]
fn choose_another_place_creates_notes_under_the_parent(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    let parent = std::env::temp_dir().join(format!("delu-gs-parent-choice-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&parent);
    std::fs::create_dir_all(&parent).expect("parent");
    open_flow(&ws, cx, 0);
    ws.update(cx, |w, cx| {
        w.getting_started.awaiting_create = true;
        w.getting_started.pending_parent = Some(parent.clone());
        w.gs_refresh_folder_line();
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    assert!(
        !parent.join("notes").exists(),
        "nothing created before continuing"
    );
    click(cx, "gs-next");
    cx.run_until_parked();
    assert!(
        crate::store::Store::is_library(&parent.join("notes")),
        "the notes folder was created under the chosen parent"
    );
    let _ = std::fs::remove_dir_all(&parent);
    crate::design::motion::set_test_level(None);
}

#[gpui::test]
fn close_on_a_beta_first_run_still_creates_the_default(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    let parent = std::env::temp_dir().join(format!("delu-gs-parent-skip-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&parent);
    std::fs::create_dir_all(&parent).expect("parent");
    open_flow(&ws, cx, 0);
    ws.update(cx, |w, cx| {
        w.getting_started.awaiting_create = true;
        w.getting_started.pending_parent = Some(parent.clone());
        w.gs_refresh_folder_line();
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    click(cx, "gs-close-x");
    cx.run_until_parked();
    assert!(
        !ws.read_with(cx, |w, _| w.getting_started.open),
        "close ends the flow"
    );
    assert!(
        crate::store::Store::is_library(&parent.join("notes")),
        "the default was created so the user can write"
    );
    let _ = std::fs::remove_dir_all(&parent);
    crate::design::motion::set_test_level(None);
}
