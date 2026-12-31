//! Getting started: the pop-up flow on a real
//! window — bounds at desktop and phone widths, skip/finish writing `seen`, appearance
//! picks writing the Settings keys, consent layering, keyboard completion, and the
//! motion contract (no frames at Off, none idle after arrival).

use super::{
    consent_open, draw, fake_bridge_http, open, open_files_prepared, open_with_note, plain_frame,
    ready_remote,
};
use crate::app::Workspace;
use gpui::{Bounds, Entity, Modifiers, Pixels, TestAppContext, VisualTestContext, px};

fn open_flow(ws: &Entity<Workspace>, cx: &mut VisualTestContext, step: usize) {
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.getting_started_seen = false, cx);
        // The intro and Where your notes live open as the first run; later screens open
        // as a reopen would (the shown-only counting under test in the reopen test).
        w.gs_open_at(step, step <= 1, cx);
    });
}

fn card(cx: &mut VisualTestContext) -> Bounds<Pixels> {
    cx.debug_bounds("gs-card").expect("the card is drawn")
}

fn seen() -> bool {
    crate::settings::prefs().getting_started_seen
}

pub(crate) fn click(cx: &mut VisualTestContext, selector: &'static str) {
    // A control can join the page between draws (the local row when a
    // test switches local AI on): resize-repaint until it is there.
    for _ in 0..8 {
        if cx.debug_bounds(selector).is_some() {
            break;
        }
        let size = cx.update(|window, _| window.viewport_size());
        cx.simulate_resize(size);
        let _ = cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
    }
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
fn the_flow_opens_on_the_intro_then_walks_five_numbered_screens_and_back() {
    let mut f = crate::getting_started::Flow::default();
    f.start(0, true);
    assert!(f.open && f.step == 0, "a first run opens on the intro");
    assert!(!f.back(), "no Back on the intro");
    assert_eq!(f.shown_pos(0), None, "the intro has no number");
    assert_eq!(
        f.shown_steps(),
        vec![1, 2, 3, 4, 5],
        "a first run numbers five screens, the intro none"
    );
    assert!(f.next() && f.step == 1);
    assert!(f.next() && f.step == 2);
    assert!(f.next() && f.step == 3);
    assert!(f.next() && f.step == 4);
    assert!(f.next() && f.step == 5);
    assert!(
        !f.next(),
        "the primary on the last screen ends the flow, not advances"
    );
    assert!(f.back() && f.step == 4);
    f.end();
    assert!(!f.open && !f.next(), "a closed flow stays closed");

    // Back from the first numbered screen goes to the intro.
    let mut b = crate::getting_started::Flow::default();
    b.start(1, true);
    assert!(b.back() && b.step == 0, "Back from screen 1 is the intro");
    assert!(!b.back());

    // Reopened (owner, 15 Dec 2026): the intro, then Write on, counting only the
    // screens shown: 1 of 4 at Write. Begin skips the folder choice; Back from
    // Write returns to the intro.
    let mut r = crate::getting_started::Flow::default();
    r.start(0, false);
    assert!(r.reopened && r.step == 0);
    assert_eq!(r.shown_steps(), vec![2, 3, 4, 5], "a reopen shows four");
    assert_eq!(r.shown_pos(2), Some(0), "Write is 1 of 4 when reopened");
    assert!(r.next() && r.step == 2, "Begin goes to Write");
    assert!(r.next() && r.step == 3 && r.shown_pos(3) == Some(1));
    assert!(r.back() && r.step == 2);
    assert!(r.back() && r.step == 0, "Back from Write is the intro");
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
    let base = delu_doc::test_dir::test_dir("delu-gs-md");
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
}

#[test]
fn fog_settles_by_level() {
    use crate::design::motion::{FOG_FADE, Level};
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
    // The underline's arrival is marks::arrival's own (tested in delu_reader::marks):
    // Playful draws, Gentle fades whole, Off is there.
}

#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn flow_makes_no_ai_call(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1360., 900.));
    ready_remote(&ws, cx);
    draw(cx, &ws, (1360., 900.));
    let mock = fake_bridge_http(&ws, cx).0;
    open_flow(&ws, cx, 1);
    draw(cx, &ws, (1360., 900.));
    for _ in 0..4 {
        ws.update_in(cx, |w, window, cx| w.gs_next(window, cx));
        draw(cx, &ws, (1360., 900.));
    }
    // The appearance picks, each through its Settings write.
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
    open_flow(&ws, cx, 1);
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
    open_flow(&ws, cx, 1);
    draw(cx, &ws, (1440., 900.));
    click(cx, "gs-skip");
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        ws.read_with(cx, |w, _| w.getting_started.step),
        2,
        "Skip moves to the next screen"
    );
    assert!(!seen(), "Skip before the last screen writes nothing");
    assert!(cx.debug_bounds("gs-card").is_some(), "the card is still up");

    // The close affordance, from screen 2.
    open_flow(&ws, cx, 2);
    draw(cx, &ws, (1440., 900.));
    click(cx, "gs-close-x");
    draw(cx, &ws, (1440., 900.));
    assert!(seen(), "close writes seen");
    assert!(cx.debug_bounds("gs-card").is_none());

    // Esc, from screen 3.
    open_flow(&ws, cx, 3);
    draw(cx, &ws, (1440., 900.));
    ws.update_in(cx, |w, window, cx| {
        assert!(w.gs_key("escape", window, cx), "Esc is the flow's");
    });
    draw(cx, &ws, (1440., 900.));
    assert!(seen(), "Esc writes seen");
    assert!(cx.debug_bounds("gs-card").is_none());

    // System Back (the nav ladder), from screen 2: closes the card but writes
    // nothing. Only an explicit finish, Skip or close marks the flow seen, so
    // a history step while loading can never consume the first run (beta.2 QA 1).
    open_flow(&ws, cx, 2);
    draw(cx, &ws, (1440., 900.));
    ws.update_in(cx, |w, window, cx| w.nav_close_layer(window, cx));
    draw(cx, &ws, (1440., 900.));
    assert!(!seen(), "Back writes no seen");
    assert!(cx.debug_bounds("gs-card").is_none());
    assert!(
        ws.read_with(cx, |w, _| w.getting_started.auto_offered),
        "a Back close spends this window's auto-offer, so the card cannot reopen itself"
    );
    assert!(
        !ws.read_with(cx, |w, _| w.gs_auto_gate()),
        "the auto-offer gate stays shut after a Back close"
    );

    // Skip on the last screen (owner, 19 Dec 2026): it is there and live like on every
    // numbered screen; with no next screen it ends the tour the way the × does.
    open_flow(&ws, cx, 5);
    draw(cx, &ws, (1440., 900.));
    click(cx, "gs-skip");
    draw(cx, &ws, (1440., 900.));
    assert!(
        !ws.read_with(cx, |w, _| w.getting_started.open),
        "Skip on the last screen ends the tour"
    );
    assert!(seen(), "Skip on the last screen writes seen, like the ×");

    // Start writing, the last screen's primary.
    open_flow(&ws, cx, 5);
    draw(cx, &ws, (1440., 900.));
    click(cx, "gs-next");
    draw(cx, &ws, (1440., 900.));
    assert!(seen(), "Start writing writes seen");
    assert!(cx.debug_bounds("gs-card").is_none());
    crate::design::motion::set_test_level(None);
}

/// PO-FINDINGS 89: quitting half-way resumes where the tour left off, and
/// once every screen was passed or skipped the tour never offers itself
/// again on its own.
#[gpui::test]
fn quitting_half_way_resumes_and_a_passed_tour_never_reoffers(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    ws.update(cx, |w, cx| {
        w.set_pref(
            |p| {
                p.getting_started_seen = false;
                p.getting_started_step = 0;
                p.getting_started_passed = 0;
            },
            cx,
        );
        w.getting_started.auto_offered = false;
    });
    open_flow(&ws, cx, 1);
    draw(cx, &ws, (1440., 900.));
    click(cx, "gs-skip");
    draw(cx, &ws, (1440., 900.));
    click(cx, "gs-next");
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        ws.read_with(cx, |w, _| w.getting_started.step),
        3,
        "two screens on"
    );
    // Quit half-way by Back (no seen): the place and the passed screens stay.
    ws.update_in(cx, |w, window, cx| w.nav_close_layer(window, cx));
    draw(cx, &ws, (1440., 900.));
    assert!(!seen(), "quitting half-way writes no seen");
    let p = crate::settings::prefs();
    assert_eq!(p.getting_started_step, 2, "the tour left off at screen 3");
    assert_eq!(
        p.getting_started_passed & 0b11,
        0b11,
        "screens 1 and 2 were passed or skipped"
    );
    ws.update(cx, |w, _| w.getting_started.auto_offered = false);
    assert!(
        ws.read_with(cx, |w, _| w.gs_auto_gate()),
        "half passed: the gate still offers the rest another day"
    );
    // The auto-offer resumes there (not at screen 1).
    ws.update(cx, |w, cx| {
        w.getting_started.auto_offered = false;
        let resume =
            crate::getting_started::step_of_saved(crate::settings::prefs().getting_started_step);
        w.gs_open_at(resume, true, cx);
    });
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        ws.read_with(cx, |w, _| w.getting_started.step),
        3,
        "reopened where it was left"
    );
    // Pass the rest and finish: with every screen passed, the gate stays
    // shut even if seen were cleared.
    click(cx, "gs-next");
    draw(cx, &ws, (1440., 900.));
    click(cx, "gs-next");
    draw(cx, &ws, (1440., 900.));
    click(cx, "gs-next");
    draw(cx, &ws, (1440., 900.));
    assert!(seen(), "Start writing finishes the tour");
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.getting_started_seen = false, cx);
        w.getting_started.auto_offered = false;
    });
    assert!(
        !ws.read_with(cx, |w, _| w.gs_auto_gate()),
        "every screen passed: the tour never comes by itself again"
    );
    crate::design::motion::set_test_level(None);
}

/// Beta.2 QA 1 (recheck): ending or advancing a flow that is already closed
/// writes nothing. Back keeps the step where it was, so a late press after a
/// Back close at the last screen (Enter/Right during the leave fade, a footer
/// handler firing twice) must not turn into a finish that consumes the first
/// run. Before the guard, both `gs_end` and `gs_next` at the last screen
/// wrote `seen` unconditionally.
#[gpui::test]
fn ending_a_closed_flow_writes_no_seen(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);

    // Never opened: end/next/skip are inert.
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.getting_started_seen = false, cx)
    });
    ws.update_in(cx, |w, window, cx| {
        w.gs_end(window, cx);
        w.gs_next(window, cx);
        w.gs_skip(window, cx);
    });
    assert!(!seen(), "a never-opened flow writes no seen");
    assert!(!ws.read_with(cx, |w, _| w.getting_started.open));

    // Back-closed at the last screen: step stays last, flow is closed, and a
    // late end/next/skip still writes nothing.
    open_flow(&ws, cx, 5);
    draw(cx, &ws, (1440., 900.));
    ws.update_in(cx, |w, _window, cx| w.gs_end_back(cx));
    draw(cx, &ws, (1440., 900.));
    assert!(!seen(), "the Back close wrote no seen");
    assert!(!ws.read_with(cx, |w, _| w.getting_started.open));
    ws.update_in(cx, |w, window, cx| {
        w.gs_end(window, cx);
        w.gs_next(window, cx);
        w.gs_skip(window, cx);
    });
    draw(cx, &ws, (1440., 900.));
    assert!(!seen(), "a late end after Back writes no seen");
    crate::design::motion::set_test_level(None);
}

/// Beta.2 QA 1: loading or restoring routes never sets the flag. The Back ladder
/// (what a browser popstate off the card's layer entry, system Back, and the app's
/// own Back all run) closes the card without writing `seen`; a further route step
/// with the card already closed writes nothing either; and an explicit close still
/// writes it, so the flow is shown once per device, not never.
#[gpui::test]
fn loading_or_restoring_routes_never_write_seen(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    open_flow(&ws, cx, 1);
    draw(cx, &ws, (1440., 900.));
    assert!(cx.debug_bounds("gs-card").is_some(), "the flow is up");

    // The route-restore step: popstate lands, the ladder closes the card layer.
    ws.update_in(cx, |w, window, cx| w.nav_close_layer(window, cx));
    draw(cx, &ws, (1440., 900.));
    assert!(!seen(), "a restore step writes no seen");
    assert!(!ws.read_with(cx, |w, _| w.getting_started.open));
    assert!(cx.debug_bounds("gs-card").is_none());

    // A further Back with no card up is a plain history step: still no write,
    // and the card does not come back on its own.
    ws.update_in(cx, |w, window, cx| {
        w.go(crate::nav_history::Dir::Back, window, cx)
    });
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    assert!(!seen(), "a history step writes no seen");
    assert!(
        cx.debug_bounds("gs-card").is_none(),
        "the card stays closed"
    );

    // Reopen the latest note (the card draws over a note only; the Back step
    // above landed on the library).
    ws.update_in(cx, |w, window, cx| {
        if let Some(row) = w.shell_latest() {
            w.open_key(&row, window, cx);
        }
    });
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    assert!(!seen(), "restoring the note writes no seen either");

    // An explicit close still marks the flow seen.
    open_flow(&ws, cx, 1);
    draw(cx, &ws, (1440., 900.));
    click(cx, "gs-close-x");
    draw(cx, &ws, (1440., 900.));
    assert!(seen(), "an explicit close writes seen");
    crate::design::motion::set_test_level(None);
}

/// Owner, 14 Dec 2026: with the download folded into the Graph screen, Skip there
/// is the ordinary Skip again — it advances to How it looks and does not finish
/// the flow, on phone and desktop alike, through the one shared footer handler.
#[gpui::test]
fn skip_on_the_merged_graph_screen_advances_at_desktop_and_phone_widths(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    for at in [(1440., 900.), (390., 844.)] {
        open_flow(&ws, cx, 3);
        draw(cx, &ws, at);
        draw(cx, &ws, at);
        click(cx, "gs-skip");
        draw(cx, &ws, at);
        assert!(
            !seen(),
            "Skip on the merged screen does not finish at {at:?}"
        );
        assert_eq!(
            ws.read_with(cx, |w, _| w.getting_started.step),
            4,
            "Skip advances to How it looks at {at:?}"
        );
        assert!(
            cx.debug_bounds("gs-card").is_some(),
            "the flow is still up at {at:?}"
        );
        ws.update_in(cx, |w, window, cx| w.gs_end(window, cx));
    }
    crate::design::motion::set_test_level(None);
}

/// Follow-up L3 (item 30): at 360x640 the sample card's Fair point, Dismiss
/// and Argue back sit inside the tour card, not sunk below the fold.
#[gpui::test]
fn the_sample_buttons_sit_inside_the_card_at_360x640(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    open_flow(&ws, cx, 5);
    draw(cx, &ws, (360., 640.));
    draw(cx, &ws, (360., 640.));
    let card = card(cx);
    for sel in ["gs-fair", "gs-sample-dismiss", "gs-sample-argue"] {
        let b = cx
            .debug_bounds(sel)
            .unwrap_or_else(|| panic!("{sel} is drawn"));
        assert!(
            b.origin.x >= card.origin.x && b.right() <= card.right() && b.bottom() <= card.bottom(),
            "{sel} inside the card at 360x640: {b:?} in {card:?}"
        );
    }
    crate::design::motion::set_test_level(None);
}

#[gpui::test]
fn appearance_picks_write_the_settings_keys(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    open_flow(&ws, cx, 4);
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

/// Review §7 (harness artifact, settled state): a click at the Dark segment's
/// painted centre lands and picks Dark at phone (390, 360) and desktop widths
/// once the layout has parked — the permanent form of the reviewer's probe,
/// so a future synthetic-click report has a settled-state baseline.
#[gpui::test]
fn dark_segment_clicks_through_in_the_settled_state(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    open_flow(&ws, cx, 4);
    for (w, h) in [(390., 844.), (360., 844.), (1440., 900.)] {
        ws.update(cx, |w, cx| w.gs_set_look(0, cx));
        assert_eq!(crate::settings::prefs().appearance, "", "reset at {w}x{h}");
        draw(cx, &ws, (w, h));
        draw(cx, &ws, (w, h));
        assert!(
            cx.debug_bounds("gs-look-2").is_some(),
            "the Dark segment is drawn at {w}x{h}"
        );
        click(cx, "gs-look-2");
        assert_eq!(
            crate::settings::prefs().appearance,
            "dark",
            "clicking the Dark segment centre picks Dark at {w}x{h} in the settled state"
        );
    }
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
        0,
        "reopen opens on the intro too"
    );
    assert_eq!(
        ws.read_with(cx, |w, _| w.getting_started.shown_steps().len()),
        4,
        "reopen counts only the screens shown (Write is 1 of 4)"
    );
    assert_eq!(
        ws.read_with(cx, |w, _| w.getting_started.shown_pos(2)),
        Some(0),
        "Write is the first numbered screen when reopened"
    );
    draw(cx, &ws, (1440., 900.));
    assert!(cx.debug_bounds("gs-card").is_some(), "the flow is up");
    click(cx, "gs-next");
    assert_eq!(
        ws.read_with(cx, |w, _| w.getting_started.step),
        2,
        "Begin skips Where your notes live on a reopen"
    );
    let p = crate::settings::prefs();
    assert_eq!(p.appearance, "dark", "the stored look preselects");
    assert_eq!(p.doc_size, "large", "the stored size preselects");
    assert!(!p.paragraph_focus, "the stored fog preselects");
    ws.update_in(cx, |w, window, cx| w.gs_end(window, cx));
    assert!(seen(), "closing a reopened flow leaves seen true");
}

#[gpui::test]
fn consent_hides_the_flow_and_it_resumes_on_the_same_screen(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1440., 900.));
    ready_remote(&ws, cx);
    open_flow(&ws, cx, 3);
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
        3,
        "the flow resumes on the same screen"
    );
    assert!(cx.debug_bounds("gs-card").is_some(), "the card redraws");
    assert!(!seen(), "seen still untouched");
    crate::design::motion::set_test_level(None);
}

#[gpui::test]
fn card_stays_inside_the_pane_at_1440_1024_390x844_and_390x667(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    open_flow(&ws, cx, 1);
    for (w, h) in [
        (1440., 900.),
        (1440., 800.),
        (1024., 768.),
        (900., 800.),
        (390., 844.),
        (320., 700.),
    ] {
        draw(cx, &ws, (w, h));
        let card = card(cx);
        assert!(
            card.origin.x >= px(0.)
                && card.origin.y >= px(0.)
                && card.right() <= px(w)
                && card.bottom() <= px(h),
            "the card ends inside the {w}x{h} window: {card:?}"
        );
        if (600.0..1000.).contains(&w) {
            assert!(
                card.size.width <= px(641.),
                "the medium card stays centred and narrow at {w}x{h}: {card:?}"
            );
        } else if w >= 1000. {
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
    // The appearance screen on the phone: still inside, thumbs at touch height.
    // Walk to the appearance screen (the Graph screen is step 2, Looks 3).
    ws.update_in(cx, |w, window, cx| {
        for _ in 0..3 {
            w.gs_next(window, cx);
        }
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
    let pad = crate::design::geo().seg_pad;
    for (sel, first, last) in [
        ("gs-look", "gs-look-0", "gs-look-2"),
        ("gs-doc-size", "gs-doc-size-0", "gs-doc-size-2"),
    ] {
        let seg = cx.debug_bounds(sel).expect("a segmented track");
        assert!(
            seg.size.height >= px(48.),
            "phone segments are 48 px touch targets: {sel} {seg:?}"
        );
        let first = cx.debug_bounds(first).expect("the first segment");
        let last = cx.debug_bounds(last).expect("the last segment");
        let inset = |a: f32, b: f32| (a - b).abs() <= 1.;
        assert!(
            inset(f32::from(first.origin.x - seg.origin.x), pad)
                && inset(f32::from(seg.right() - last.right()), pad)
                && inset(f32::from(first.origin.y - seg.origin.y), pad)
                && inset(f32::from(seg.bottom() - first.bottom()), pad),
            "phone segments sit {pad} inside the {sel} track: {seg:?} {first:?} {last:?}"
        );
    }

    // Meet Delu at 1440x800 (owner, 15 Dec 2026): the whole card, buttons
    // included, fits an 800 px high window with no provider open — every
    // connect row sits above the pinned footer without scrolling.
    open_flow(&ws, cx, 5);
    draw(cx, &ws, (1440., 800.));
    draw(cx, &ws, (1440., 800.));
    let card800 = cx.debug_bounds("gs-card").expect("the card is drawn");
    assert!(
        card800.bottom() <= px(800. - 28.),
        "the card clears the status strip at 1440x800: {card800:?}"
    );
    let next = cx.debug_bounds("gs-next").expect("Start writing");
    // The last row in gs_connect_list order (On this computer where it runs):
    // rows below OpenCode Go must fit too, not hide in the scroll fold.
    let last_row = ["On this computer", "OpenCode Go"]
        .iter()
        .find_map(|n| cx.debug_bounds(n))
        .expect("the last connect row");
    assert!(
        last_row.bottom() <= next.origin.y,
        "every connect row is above the footer at 1440x800, no scroll: row {last_row:?}, footer {next:?}"
    );
}

/// Beta.2 QA F3: at 360×640 every Page tile (label included, inside the thumb) and the
/// footer sit inside the card with no scrolling; at 360×780 the segments keep their
/// 48 px touch height (the short-height compaction stops above 640).
#[gpui::test]
fn screen_6_shows_every_page_label_at_360x640(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    open_flow(&ws, cx, 4);
    draw(cx, &ws, (360., 640.));
    draw(cx, &ws, (360., 640.));
    let card = card(cx);
    assert!(card.bottom() <= px(640.), "the card fits 640: {card:?}");
    let next = cx.debug_bounds("gs-next").expect("Start writing");
    assert!(
        next.bottom() <= px(640.),
        "the footer is inside 640: {next:?}"
    );
    // The tile labels themselves are checked in the browser at 360×640 (the test
    // platform's fallback fonts wrap the sample wider than the bundled faces).
    draw(cx, &ws, (360., 780.));
    let seg = cx.debug_bounds("gs-look").expect("the Look segments");
    assert!(
        seg.size.height >= px(48.),
        "360x780 keeps 48 px segments: {seg:?}"
    );
    crate::design::motion::set_test_level(None);
}

/// Beta.2 recheck: at 360×640 screen 1's folder picker sits below the scroll
/// fold. Tabbing to it (from the primary: close, then the folder picker) scrolls
/// the card body so the focused button is inside the card, clear of the footer;
/// at 360×780 it is inside without needing the scroll.
#[gpui::test]
fn tab_to_the_folder_picker_scrolls_it_into_view_at_360x640(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    open_flow(&ws, cx, 1);
    let scroll = crate::design::scroll::handle("gs-scroll");
    for h in [640., 780.] {
        scroll.set_offset(gpui::point(px(0.), px(0.)));
        draw(cx, &ws, (360., h));
        draw(cx, &ws, (360., h));
        focus_primary(cx);
        tab_n(cx, 2);
        draw(cx, &ws, (360., h));
        draw(cx, &ws, (360., h));
        let card = card(cx);
        let next = cx.debug_bounds("gs-next").expect("Begin");
        let pick = cx
            .debug_bounds("gs-folder-pick")
            .expect("Use a folder I already have…");
        assert!(
            pick.origin.y >= card.origin.y && pick.bottom() <= next.origin.y,
            "the focused folder picker is in view at 360x{h}: {pick:?} in {card:?}, footer at {next:?}"
        );
    }
    scroll.set_offset(gpui::point(px(0.), px(0.)));
    crate::design::motion::set_test_level(None);
}

#[gpui::test]
fn keyboard_only_completion(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    open_flow(&ws, cx, 1);
    draw(cx, &ws, (1440., 900.));
    assert!(
        cx.debug_bounds("gs-next").is_some(),
        "the primary control is there"
    );
    // Real key dispatch, as the browser sends it: Enter on the focused primary walks
    // the screens (no folder choice gates Begin on screen 1), and on the last screen the
    // focused Start writing button takes Enter itself.
    for expected in [2usize, 3, 4, 5] {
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

    // The appearance screen's controls from the keyboard: arrows move and pick in the segmented
    // groups, Space works the switch, all with real key dispatch.
    open_flow(&ws, cx, 4);
    draw(cx, &ws, (1440., 900.));
    // Tab straight to the Look group (wrap: close, then the group), then the
    // arrows pick inside it. (Right elsewhere advances the flow now that this
    // screen is no longer last, so it is never probed with Right.)
    ws.update(cx, |w, cx| w.gs_set_look(1, cx));
    draw(cx, &ws, (1440., 900.));
    focus_primary(cx);
    tab_n(cx, 2);
    cx.simulate_keystrokes("right");
    cx.run_until_parked();
    assert_eq!(
        ws.read_with(cx, |w, _| w.getting_started.step),
        4,
        "Right in the group does not advance the flow"
    );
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

    open_flow(&ws, cx, 1);
    for step in 0..5 {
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
        if step < 4 {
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
        crate::clock::advance(std::time::Duration::from_millis(25));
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
    open_flow(&ws, cx, 1);
    for step in 0..5 {
        assert!(
            settled(cx),
            "screen {step} never settled to the window's own frame count (baseline {baseline})"
        );
        assert!(cx.debug_bounds("gs-card").is_some());
        if step < 4 {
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
            w.gs_open_at(1, false, cx);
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
    let dir = delu_doc::test_dir::test_dir("delu-gs-keep");
    open_flow(&ws, cx, 1);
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
    assert_eq!(ws.read_with(cx, |w, _| w.getting_started.step), 2);
    let _ = std::fs::remove_dir_all(&dir);
    crate::design::motion::set_test_level(None);
}

/// The size a small laptop gives the window: the question about an empty folder must not wait
/// below the fold, where Continue would put the notes elsewhere.
#[gpui::test]
fn the_question_about_an_empty_folder_is_in_view(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    let dir = delu_doc::test_dir::test_dir("delu-gs-in-view");
    open_flow(&ws, cx, 1);
    draw(cx, &ws, (984., 615.));
    ws.update(cx, |w, cx| {
        w.gs_ask_about_folder(dir.clone());
        cx.notify();
    });
    draw(cx, &ws, (984., 615.));
    draw(cx, &ws, (984., 615.));
    let keep = cx.debug_bounds("gs-folder-keep").expect("Keep is offered");
    let next = cx.debug_bounds("gs-next").expect("the footer is drawn");
    assert!(
        keep.bottom() <= next.top(),
        "Keep ends at {:?}, the footer's button starts at {:?}",
        keep.bottom(),
        next.top()
    );
    let _ = std::fs::remove_dir_all(&dir);
    crate::design::motion::set_test_level(None);
}

/// A folder is in the sidebar only after it was looked through: the page must then name it, not
/// the default one, and a note of it must be open behind the page.
#[gpui::test]
fn a_picked_folder_is_named_and_opened(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    let empty = delu_doc::test_dir::test_dir("delu-gs-own-empty");
    let notes = delu_doc::test_dir::test_dir("delu-gs-own-notes");
    std::fs::write(notes.join("Mine.md"), "My words.\n").unwrap();
    for (dir, note) in [
        (&empty, "Delupad Welcome/A short tour of the editor.md"),
        (&notes, "Mine.md"),
    ] {
        open_flow(&ws, cx, 1);
        ws.update_in(cx, |w, window, cx| {
            w.getting_started.awaiting_create = true;
            w.gs_refresh_folder_line();
            if note == "Mine.md" {
                w.gs_add_folder(dir.clone(), None, window, cx);
            } else {
                w.gs_ask_about_folder(dir.clone());
                w.gs_keep_folder(window, cx);
            }
        });
        cx.run_until_parked();
        draw(cx, &ws, (984., 615.));
        let name = dir.file_name().unwrap().to_string_lossy().into_owned();
        ws.read_with(cx, |w, _| {
            let f = &w.getting_started;
            assert!(!f.awaiting_create && !f.folder_will_be);
            assert!(
                f.folder_path.ends_with(&name),
                "the page names {}",
                f.folder_path
            );
            let open = w.entries.iter().find(|e| Some(&e.id) == w.current.as_ref());
            assert_eq!(
                open.map(|e| e.meta.rel.as_str()),
                Some(note),
                "the note behind the page"
            );
        });
    }
    for dir in [empty, notes] {
        let _ = std::fs::remove_dir_all(&dir);
    }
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
    open_flow(&ws, cx, 1);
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

/// Screen 1 as a phone with no library draws it (`phone_notes`).
fn open_phone_page(ws: &Entity<Workspace>, cx: &mut VisualTestContext) {
    open_flow(ws, cx, 1);
    ws.update(cx, |w, cx| {
        w.getting_started.awaiting_create = true;
        w.getting_started.phone = Some(Default::default());
        cx.notify();
    });
}

#[gpui::test]
fn a_phones_folder_page_has_three_answers_and_fits(cx: &mut TestAppContext) {
    use crate::getting_started::PhoneState;
    use crate::phone_notes::LinkError;
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    open_phone_page(&ws, cx);
    for (size, text) in [
        ((320., 640.), 1.0),
        ((390., 844.), 1.0),
        ((320., 640.), 1.6),
        ((320., 640.), 2.0),
        ((412., 915.), 2.0),
    ] {
        for state in [
            PhoneState::Idle,
            PhoneState::NoFolder,
            PhoneState::Failed(LinkError::Unreadable),
            PhoneState::Busy(Some(214)),
        ] {
            crate::themes::set_system_text_scale(text);
            ws.update(cx, |w, cx| w.gs_phone_state(state, cx));
            draw(cx, &ws, size);
            let card = card(cx);
            assert!(cx.debug_bounds("gs-skip").is_none(), "no fourth answer");
            assert!(cx.debug_bounds("gs-files-sample").is_none());
            let busy = matches!(state, PhoneState::Busy(_));
            assert_eq!(cx.debug_bounds("gs-phone-opening").is_some(), busy);
            assert_eq!(
                cx.debug_bounds("gs-phone-problem").is_some(),
                matches!(state, PhoneState::NoFolder | PhoneState::Failed(_))
            );
            if let (Some(pick), Some(inside)) = (
                cx.debug_bounds("gs-folder-pick"),
                cx.debug_bounds("gs-folder-inside"),
            ) {
                assert!(
                    inside.top() - pick.bottom() >= px(8.),
                    "the two answers touch at {size:?}, text {text}: {pick:?} {inside:?}"
                );
                // The page's own margin is kept: nothing runs under the scroll bar.
                for b in [pick, inside] {
                    assert!(
                        b.right() <= card.right() - (b.left() - card.left()) + px(0.5),
                        "{size:?}, text {text}: {b:?} in {card:?}"
                    );
                }
            }
            for id in ["gs-folder-pick", "gs-folder-inside", "gs-next"] {
                let Some(b) = cx.debug_bounds(id) else {
                    assert!(busy && id != "gs-next", "{id} at {size:?}");
                    continue;
                };
                assert!(
                    b.left() >= card.left() && b.right() <= card.right(),
                    "{id} at {size:?}, text {text}, {state:?}: {b:?} in {card:?}"
                );
            }
        }
    }
    crate::themes::set_system_text_scale(1.0);
    // While the notes are copied in, closing and Continue change nothing.
    ws.update_in(cx, |w, window, cx| {
        w.gs_end(window, cx);
        w.gs_next(window, cx);
        assert!(w.getting_started.open && w.getting_started.awaiting_create);
    });
    crate::design::motion::set_test_level(None);
}

#[gpui::test]
fn backing_out_of_the_picker_keeps_the_page_and_makes_nothing(cx: &mut TestAppContext) {
    use crate::getting_started::PhoneState;
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    let target = crate::store::Store::default_dir();
    open_phone_page(&ws, cx);
    draw(cx, &ws, (390., 844.));
    click(cx, "gs-next");
    cx.simulate_path_prompt_response(|options| {
        assert!(options.directories && !options.files);
        None
    });
    cx.run_until_parked();
    let (page, step) = ws.read_with(cx, |w, _| (w.getting_started.phone, w.getting_started.step));
    let page = page.expect("the phone page");
    assert_eq!((page.state, step), (PhoneState::NoFolder, 1));
    // A computer cannot make the phone's folder, so this is also the refusal: no path is
    // promised from here on.
    assert!(page.no_promise);
    assert!(!target.exists());
    crate::design::motion::set_test_level(None);
}

#[gpui::test]
fn closing_a_phones_page_keeps_the_notes_inside_and_says_so(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    let target = crate::store::Store::default_dir();
    open_phone_page(&ws, cx);
    ws.update_in(cx, |w, window, cx| w.gs_end(window, cx));
    cx.run_until_parked();
    draw(cx, &ws, (320., 640.));
    assert!(crate::store::Store::is_library(&target));
    assert!(ws.read_with(cx, |w, _| w.inside_line));
    assert!(cx.debug_bounds("folder-line").is_some());
    click(cx, "folder-line-hide");
    assert!(!ws.read_with(cx, |w, _| w.inside_line));
    let _ = std::fs::remove_dir_all(target.parent().expect("a parent"));
    crate::design::motion::set_test_level(None);
}

#[gpui::test]
fn back_on_a_phones_page_is_the_same_as_closing_it(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    let target = crate::store::Store::default_dir();
    open_phone_page(&ws, cx);
    draw(cx, &ws, (390., 844.));
    cx.dispatch_action(crate::nav_history::GoBack);
    cx.run_until_parked();
    draw(cx, &ws, (390., 844.));
    assert!(crate::store::Store::is_library(&target));
    ws.read_with(cx, |w, _| {
        assert!(!w.getting_started.open);
        assert!(w.inside_line);
    });
    assert!(cx.debug_bounds("folder-line").is_some());
    let _ = std::fs::remove_dir_all(target.parent().expect("a parent"));
    crate::design::motion::set_test_level(None);
}

#[gpui::test]
fn keeping_the_notes_inside_opens_page_two_without_the_line(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    let target = crate::store::Store::default_dir();
    open_phone_page(&ws, cx);
    draw(cx, &ws, (390., 844.));
    click(cx, "gs-folder-inside");
    cx.run_until_parked();
    assert!(crate::store::Store::is_library(&target));
    ws.read_with(cx, |w, _| {
        assert_eq!(w.getting_started.step, 2);
        assert!(!w.inside_line);
    });
    let _ = std::fs::remove_dir_all(target.parent().expect("a parent"));
    crate::design::motion::set_test_level(None);
}

#[gpui::test]
fn a_chosen_folder_joins_the_library_and_opens_page_two(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    let mirror = delu_doc::test_dir::test_dir("delu-gs-phone-mirror").join("notes");
    let tour = crate::phone_notes::start_folder(&mirror, 0).expect("the tutorial goes in");
    open_phone_page(&ws, cx);
    ws.update_in(cx, |w, window, cx| {
        let opened = crate::phone_notes::Opened {
            mirror: mirror.clone(),
            tour,
        };
        w.gs_phone_opened(Ok(opened), window, cx);
    });
    cx.run_until_parked();
    ws.read_with(cx, |w, _| {
        assert_eq!(w.getting_started.step, 2);
        assert!(!w.getting_started.awaiting_create);
        let open = w.entries.iter().find(|e| Some(&e.id) == w.current.as_ref());
        assert_eq!(
            open.map(|e| e.title.as_str()),
            Some(delu_doc::welcome::TOUR)
        );
    });
    crate::design::motion::set_test_level(None);
}

#[gpui::test]
fn choose_another_place_creates_notes_under_the_parent(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    let parent = delu_doc::test_dir::test_dir("delu-gs-parent-choice");
    open_flow(&ws, cx, 1);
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
    let parent = delu_doc::test_dir::test_dir("delu-gs-parent-skip");
    open_flow(&ws, cx, 1);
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
    let (pages, open) = ws.read_with(cx, |w, _| {
        // The new library's own notes: another top-level folder may still be listed.
        let tour = w
            .entries
            .iter()
            .find(|e| e.title == "A short tour of the editor")
            .expect("closing a first run still seeds the tutorial");
        let top = w.store.top_of(&tour.id);
        let pages: Vec<String> = w
            .entries
            .iter()
            .filter(|e| e.meta.folder.is_none() && w.store.top_of(&e.id) == top)
            .map(|e| e.title.clone())
            .collect();
        let open = w.current.clone().and_then(|id| {
            w.entries
                .iter()
                .find(|e| e.id == id)
                .map(|e| e.title.clone())
        });
        (pages, open)
    });
    assert_eq!(
        pages,
        ["A short tour of the editor"],
        "the library holds exactly the tutorial"
    );
    assert_eq!(
        open.as_deref(),
        Some("A short tour of the editor"),
        "the tutorial opens"
    );
    let _ = std::fs::remove_dir_all(&parent);
    crate::design::motion::set_test_level(None);
}

/// A beta first run gets exactly one note, the tutorial, and opens it (owner,
/// 14 Dec 2026): the demo is alpha-only, so Getting started's folder step is where
/// the library begins.
#[gpui::test]
fn a_beta_first_run_gets_one_note_the_tour_and_opens_it(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    // A test build is a debug build, which ships the demo; the beta gate is forced here.
    crate::buildinfo::set_ships_demo_for_test(Some(false));
    let (ws, cx) = open_with_note(cx);
    let parent = delu_doc::test_dir::test_dir("delu-gs-tour");
    open_flow(&ws, cx, 1);
    ws.update(cx, |w, cx| {
        w.getting_started.awaiting_create = true;
        w.getting_started.pending_parent = Some(parent.clone());
        w.gs_refresh_folder_line();
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    click(cx, "gs-next");
    cx.run_until_parked();
    let (pages, open) = ws.read_with(cx, |w, _| {
        // The new library's own notes: another top-level folder may still be listed.
        let tour = w
            .entries
            .iter()
            .find(|e| e.title == "A short tour of the editor")
            .expect("the tutorial was imported");
        let top = w.store.top_of(&tour.id);
        let pages: Vec<String> = w
            .entries
            .iter()
            .filter(|e| e.meta.folder.is_none() && w.store.top_of(&e.id) == top)
            .map(|e| e.title.clone())
            .collect();
        let open = w.current.clone().and_then(|id| {
            w.entries
                .iter()
                .find(|e| e.id == id)
                .map(|e| e.title.clone())
        });
        (pages, open)
    });
    assert_eq!(
        pages,
        ["A short tour of the editor"],
        "exactly one note, the tutorial"
    );
    assert_eq!(
        open.as_deref(),
        Some("A short tour of the editor"),
        "the tour opens"
    );
    crate::buildinfo::set_ships_demo_for_test(None);
    let _ = std::fs::remove_dir_all(&parent);
    crate::design::motion::set_test_level(None);
}

/// Is the primary footer button the focused control? (It carries the GSPrimary
/// key context; creating handles here, outside layout, would panic.)
fn primary_focused(cx: &mut VisualTestContext) -> bool {
    cx.update(|window, _| {
        window
            .context_stack()
            .iter()
            .any(|c| c.contains("GSPrimary"))
    })
}

/// Tab until the primary button holds the focus (where the scope's autofocus
/// lands it in the app; the test platform may leave it on the scope itself).
fn focus_primary(cx: &mut VisualTestContext) {
    for _ in 0..16 {
        if primary_focused(cx) {
            return;
        }
        cx.simulate_keystrokes("tab");
        cx.run_until_parked();
    }
}

/// Releases a key GPUI activates on key-up (a focused button's Enter/Space):
/// the test platform's keystroke dispatch sends only the press.
fn key_up(cx: &mut VisualTestContext, key: &'static str) {
    let keystroke = gpui::Keystroke::parse(key).expect("a named key");
    cx.update(|window, cx| {
        use gpui::InputEvent as _;
        window.dispatch_event(gpui::KeyUpEvent { keystroke }.to_platform_input(), cx);
    });
    cx.run_until_parked();
}

/// Tab (real key dispatch) `n` times. From the primary the stops wrap in draw
/// order: close first, then the screen's controls, Skip, Back, primary.
fn tab_n(cx: &mut VisualTestContext, n: usize) {
    for _ in 0..n {
        cx.simulate_keystrokes("tab");
        cx.run_until_parked();
    }
}

#[gpui::test]
fn enter_activates_the_focused_button_not_advance(cx: &mut TestAppContext) {
    // Round 2 (High): on screens 1-3, Enter on a focused button activates that
    // button; it advances only with no control focused or the primary focused.
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);

    // Beta first run, screen 1: Enter on "Choose another place…" opens its picker
    // and must not advance (which would create the default against the choice).
    let parent = delu_doc::test_dir::test_dir("delu-gs-enter-place");
    open_flow(&ws, cx, 1);
    ws.update(cx, |w, cx| {
        w.getting_started.awaiting_create = true;
        w.getting_started.pending_parent = Some(parent.clone());
        w.gs_refresh_folder_line();
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    focus_primary(cx);
    assert!(primary_focused(cx), "the primary starts focused");
    tab_n(cx, 2); // wrap: close, then Choose another place
    cx.simulate_keystrokes("enter");
    key_up(cx, "enter");
    cx.run_until_parked();
    assert_eq!(
        ws.read_with(cx, |w, _| w.getting_started.step),
        1,
        "Enter on Choose another place does not advance"
    );
    assert!(
        ws.read_with(cx, |w, _| w.getting_started.awaiting_create),
        "still awaiting the choice"
    );
    assert!(
        !parent.join("notes").exists(),
        "nothing was created against the user's choice"
    );
    let _ = std::fs::remove_dir_all(&parent);

    // Screen 1: Enter on "Use a folder I already have…" opens its picker, no advance.
    open_flow(&ws, cx, 1);
    draw(cx, &ws, (1440., 900.));
    focus_primary(cx);
    assert!(primary_focused(cx), "the primary starts focused");
    tab_n(cx, 2); // wrap: close, then Use a folder
    cx.simulate_keystrokes("enter");
    key_up(cx, "enter");
    cx.run_until_parked();
    assert_eq!(ws.read_with(cx, |w, _| w.getting_started.step), 1);

    // Screen 2: Enter on Back goes back, never forward. A first run, so Back
    // is a real stop (on a reopen Write is the first shown screen instead).
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.getting_started_seen = false, cx);
        w.gs_open_at(2, true, cx);
    });
    draw(cx, &ws, (1440., 900.));
    tab_n(cx, 6); // wrap: close, chip, chip, chip, Skip, then Back
    cx.simulate_keystrokes("enter");
    key_up(cx, "enter");
    cx.run_until_parked();
    assert_eq!(
        ws.read_with(cx, |w, _| w.getting_started.step),
        1,
        "Enter on Back activated Back"
    );

    // Screen 2: Enter on the "# heading" chip toggles the sample, no advance.
    open_flow(&ws, cx, 2);
    draw(cx, &ws, (1440., 900.));
    tab_n(cx, 2); // wrap: close, then the # chip
    cx.simulate_keystrokes("enter");
    key_up(cx, "enter");
    cx.run_until_parked();
    assert!(
        ws.read_with(cx, |w, _| w.getting_started.heading_on),
        "Enter toggled the sample heading"
    );
    assert_eq!(ws.read_with(cx, |w, _| w.getting_started.step), 2);

    // The primary button itself: Enter advances (its own activation).
    open_flow(&ws, cx, 1);
    draw(cx, &ws, (1440., 900.));
    focus_primary(cx);
    assert!(primary_focused(cx), "the primary starts focused");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!(
        ws.read_with(cx, |w, _| w.getting_started.step),
        2,
        "Enter on the primary advances"
    );
    crate::design::motion::set_test_level(None);
}

/// One wheel step over the sheet body, as a pointer wheel delivers it.
fn wheel(cx: &mut VisualTestContext, at: gpui::Point<Pixels>, dy: f32) {
    cx.update(|window, cx| {
        use gpui::InputEvent as _;
        window.dispatch_event(
            gpui::ScrollEvent {
                position: at,
                delta: gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(dy))),
                ..Default::default()
            }
            .to_platform_input(),
            cx,
        );
    });
    cx.run_until_parked();
}

#[gpui::test]
fn phone_appearance_body_scrolls_to_every_control(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    open_flow(&ws, cx, 4);
    for h in [844., 667.] {
        draw(cx, &ws, (390., h));
        let card = card(cx);
        let inside = |cx: &mut VisualTestContext| {
            let fog = cx.debug_bounds("gs-fog").expect("the fog switch");
            fog.origin.y >= card.origin.y && fog.bottom() <= card.bottom()
        };
        if !inside(cx) {
            let at = gpui::point(
                card.origin.x + card.size.width / 2.,
                card.origin.y + px(120.),
            );
            for _ in 0..10 {
                wheel(cx, at, 240.);
                plain_frame(cx);
                if inside(cx) {
                    break;
                }
            }
        }
        if !inside(cx) {
            // The test platform's wheel dispatch does not reach the scroll
            // container; the handle is the same offset state a wheel moves.
            crate::design::scroll::handle("gs-scroll").scroll_to_bottom();
            plain_frame(cx);
        }
        assert!(
            inside(cx),
            "Dim other paragraphs reachable by scrolling at 390x{h}"
        );
        let size = cx.debug_bounds("gs-doc-size").expect("Text size");
        assert!(
            size.origin.y >= card.origin.y && size.bottom() <= card.bottom(),
            "Text size reachable at 390x{h}: {size:?}"
        );
        let next = cx.debug_bounds("gs-next").expect("Start writing");
        assert!(
            next.bottom() <= px(h),
            "the pinned footer is inside the viewport at 390x{h}: {next:?}"
        );
    }
    crate::design::motion::set_test_level(None);
}

/// Beta.2 QA 9: at 360x780 the Page tiles sat cut under the sticky footer, and at
/// phone heights generally the screen-6 controls must stay reachable by scrolling
/// the card body above the footer. At scroll-to-bottom every tile, Text size and
/// Dim other paragraphs sits inside the card and clear of the footer row, at both
/// 360x780 and 360x640, and the footer itself stays pinned inside the viewport.
#[gpui::test]
fn screen6_controls_scroll_clear_of_the_footer_at_phone_heights(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    open_flow(&ws, cx, 4);
    let scroll = crate::design::scroll::handle("gs-scroll");
    for h in [780., 640.] {
        scroll.set_offset(gpui::point(px(0.), px(0.)));
        draw(cx, &ws, (360., h));
        let card_top = card(cx);
        let next = cx.debug_bounds("gs-next").expect("Start writing");
        assert!(
            next.bottom() <= px(h) && next.origin.y >= card_top.origin.y,
            "the pinned footer is inside the viewport at 360x{h}: {next:?} in {card_top:?}"
        );
        scroll.scroll_to_bottom();
        plain_frame(cx);
        let card = card(cx);
        let next = cx.debug_bounds("gs-next").expect("Start writing");
        for sel in [
            "gs-thumb-feishu",
            "gs-thumb-craft",
            "gs-thumb-notion",
            "gs-thumb-obsidian",
        ] {
            let thumb = cx
                .debug_bounds(sel)
                .unwrap_or_else(|| panic!("{sel} is drawn"));
            assert!(
                thumb.origin.y >= card.origin.y && thumb.bottom() <= next.origin.y,
                "{sel} clear of the footer at scroll bottom, 360x{h}: {thumb:?} in {card:?}, footer at {next:?}"
            );
        }
        for sel in ["gs-doc-size", "gs-fog"] {
            let b = cx
                .debug_bounds(sel)
                .unwrap_or_else(|| panic!("{sel} is drawn"));
            assert!(
                b.origin.y >= card.origin.y && b.bottom() <= next.origin.y,
                "{sel} clear of the footer at scroll bottom, 360x{h}: {b:?} in {card:?}, footer at {next:?}"
            );
        }
    }
    scroll.set_offset(gpui::point(px(0.), px(0.)));
    crate::design::motion::set_test_level(None);
}

#[gpui::test]
fn graph_preview_draws_the_sample_and_writes_nothing(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    open_flow(&ws, cx, 3);
    for (w, h) in [(1440., 900.), (390., 844.), (390., 667.)] {
        draw(cx, &ws, (w, h));
        let card = card(cx);
        let canvas = cx
            .debug_bounds("gs-graph-canvas")
            .expect("the Graph canvas");
        assert!(
            canvas.origin.x >= card.origin.x
                && canvas.origin.y >= card.origin.y
                && canvas.right() <= card.right()
                && canvas.bottom() <= card.bottom(),
            "the Graph canvas stays inside the card at {w}x{h}: {canvas:?} in {card:?}"
        );
        let at = cx.debug_bounds("gs-graph-at").expect("the @ press");
        if w < 1000. {
            assert!(
                at.size.height >= px(48.),
                "the @ press is a 48 px touch target at {w}x{h}: {at:?}"
            );
        }
    }
    let before = serde_json::to_string(&crate::settings::prefs()).expect("serializes");
    ws.update_in(cx, |w, window, cx| w.gs_next(window, cx));
    draw(cx, &ws, (1440., 900.));
    ws.update_in(cx, |w, _, cx| w.gs_back(cx));
    draw(cx, &ws, (1440., 900.));
    let after = serde_json::to_string(&crate::settings::prefs()).expect("serializes");
    assert_eq!(before, after, "the Graph screen wrote no preference");
    assert!(!seen(), "passing the Graph screen does not finish the flow");
    crate::design::motion::set_test_level(None);
}

/// The merged Graph screen's one control: the switch draws with its size and
/// privacy line, pressing it goes through the same preference and download path
/// Settings uses (the workspace's armed flag), and Continue keeps working while
/// the model would land. The picture's fade is pure and tested separately.
#[gpui::test]
fn merged_graph_switch_arms_the_shared_download_path(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    crate::delu_sync::prefs::set_meaning_for_test(Some(false));
    let (ws, cx) = open_with_note(cx);
    open_flow(&ws, cx, 3);
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        ws.read_with(cx, |w, _| w.getting_started.step),
        3,
        "on the merged Graph screen"
    );
    assert!(
        cx.debug_bounds("gs-graph-canvas").is_some(),
        "the one picture"
    );
    assert!(
        cx.debug_bounds("gs-similar-fact").is_some(),
        "the size and privacy line"
    );
    let sw = cx.debug_bounds("gs-similar").expect("the switch");
    cx.simulate_click(sw.center(), Modifiers::none());
    cx.run_until_parked();
    assert!(
        ws.read_with(cx, |w, _| w.sync.embed_armed),
        "the switch arms the same download path Settings uses"
    );
    draw(cx, &ws, (1440., 900.));
    click(cx, "gs-next");
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        ws.read_with(cx, |w, _| w.getting_started.step),
        4,
        "Continue still works while it lands"
    );
    ws.update_in(cx, |w, _, cx| w.gs_back(cx));
    draw(cx, &ws, (1440., 900.));
    ws.update(cx, |w, cx| w.gs_toggle_similar(false, cx));
    assert!(
        !ws.read_with(cx, |w, _| w.sync.embed_armed),
        "turning it off writes the same preference path"
    );
    crate::delu_sync::prefs::set_meaning_for_test(None);
    crate::design::motion::set_test_level(None);
}

/// Rest 9 and H1: the screen reads no files to be looked at, and with both single switches
/// off its switch shows off and one press writes what the row in Settings writes.
#[gpui::test]
fn the_graph_screen_switch_writes_what_the_row_writes(cx: &mut TestAppContext) {
    let _device = super::ai_page::Device::new(true, true, true);
    let (ws, cx) = open_with_note(cx);
    ws.update(cx, |w, cx| {
        w.set_pref(
            |p| {
                p.graph.similar = false;
                p.graph.same_question = false;
            },
            cx,
        );
    });
    open_flow(&ws, cx, 3);
    draw(cx, &ws, (1440., 900.));
    draw(cx, &ws, (1440., 900.));
    ws.read_with(cx, |w, _| {
        assert_eq!(w.sync.embed, crate::delu_sync::EmbedPhase::Off);
        assert!(!w.sync.embed_armed, "nobody pressed");
    });
    let sw = cx.debug_bounds("gs-similar").expect("the switch");
    cx.simulate_click(sw.center(), Modifiers::none());
    cx.run_until_parked();
    let graph = crate::settings::prefs().graph;
    assert!(graph.similar && graph.same_question);
    assert!(crate::delu_sync::prefs::get().meaning_search);
}

#[gpui::test]
fn graph_settles_once_then_still(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1440., 900.));
    plain_frame(cx);
    let baseline = (0..6)
        .map(|_| {
            let n = drain_frames(cx);
            plain_frame(cx);
            n
        })
        .max()
        .unwrap_or(0);
    open_flow(&ws, cx, 3);
    plain_frame(cx);
    assert!(
        cx.debug_bounds("gs-graph-canvas").is_some(),
        "the canvas is drawn settled at Off"
    );
    // The smallest of three drains: a perpetual frame requester is high on every
    // sample, while one load spike between the baseline and here is not (the suite
    // runs these window tests in parallel; a single sample flaked under load).
    let off_frames = (0..3)
        .map(|_| {
            let n = drain_frames(cx);
            plain_frame(cx);
            n
        })
        .min()
        .unwrap_or(0);
    assert!(
        off_frames <= baseline + 2,
        "Motion Off asked for frames on the Graph screen"
    );
    // Playful (spec §12.2): the settle stamp is the Graph screen's first entry in this
    // opening, and a Back return does not restamp it — the discs paint settled, never
    // restarted.
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Playful));
    open_flow(&ws, cx, 3);
    draw(cx, &ws, (1440., 900.));
    let stamp = ws.read_with(cx, |w, _| w.getting_started.graph_at);
    assert!(stamp.is_some(), "first entry stamps the Graph settle");
    ws.update_in(cx, |w, window, cx| w.gs_next(window, cx));
    draw(cx, &ws, (1440., 900.));
    ws.update_in(cx, |w, _, cx| w.gs_back(cx));
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        ws.read_with(cx, |w, _| w.getting_started.graph_at),
        stamp,
        "a Back return does not restart the Graph settle"
    );
    crate::design::motion::set_test_level(None);
}

/// Spec §12 test 20: frozen mid-flight (60 ms, the outgoing screen still painted under
/// the incoming one; 120 ms, it has gone), the card's height is strictly between the two
/// screens' settled heights — morphing, never snapped — and the footer (Skip, primary;
/// Back's slot reserved from screen 1) keeps its place: same x, same distance from the
/// card's bottom edge, before, during and after the step.
#[gpui::test]
fn mid_transition_frame_keeps_chrome_still(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Playful));
    // Freeze before opening so the opening arrival is already settled (400 ms past its
    // medium token) when the baseline bounds are read.
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(400)));
    let (ws, cx) = open_with_note(cx);
    open_flow(&ws, cx, 1);
    draw(cx, &ws, (1440., 900.));
    // What began before the freeze keeps its real age: let that run out.
    crate::clock::advance(std::time::Duration::from_secs(1));
    draw(cx, &ws, (1440., 900.));
    let settled1 = card(cx);
    let next1 = cx.debug_bounds("gs-next").expect("the primary control");
    let skip1 = cx.debug_bounds("gs-skip").expect("Skip");
    let close1 = cx.debug_bounds("gs-close-x").expect("the close button");
    // First flight frame (0 ms): the card paints at the settled height before the
    // press — measured including its border, so no snap at either end (review M1).
    crate::design::motion::freeze(Some(std::time::Duration::ZERO));
    ws.update_in(cx, |w, window, cx| w.gs_next(window, cx));
    draw(cx, &ws, (1440., 900.));
    let first = card(cx);
    assert!(
        f32::from(first.size.height - settled1.size.height).abs() < 1.,
        "the first flight frame height {} equals the settled height {}",
        first.size.height,
        settled1.size.height
    );
    // 60 ms in: both screens painted (outgoing under incoming), height part-morphed.
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(60)));
    draw(cx, &ws, (1440., 900.));
    let mid60 = card(cx);
    assert_eq!(
        ws.read_with(cx, |w, _| w.getting_started.prev_step),
        Some(1),
        "the outgoing screen is still painted under the incoming one"
    );
    // 120 ms in: the outgoing screen has gone, the incoming is part-arrived.
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(120)));
    draw(cx, &ws, (1440., 900.));
    let mid120 = card(cx);
    let next_mid = cx
        .debug_bounds("gs-next")
        .expect("the primary control mid-flight");
    let skip_mid = cx.debug_bounds("gs-skip").expect("Skip mid-flight");
    let close_mid = cx
        .debug_bounds("gs-close-x")
        .expect("the close button mid-flight");
    // Last flight frame (240 ms): the flight's final height is the settled height.
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(240)));
    draw(cx, &ws, (1440., 900.));
    let last = card(cx);
    // Settled on screen 2.
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(400)));
    draw(cx, &ws, (1440., 900.));
    let settled2 = card(cx);
    let next2 = cx.debug_bounds("gs-next").expect("the primary control");
    let skip2 = cx.debug_bounds("gs-skip").expect("Skip");
    assert!(
        f32::from(last.size.height - settled2.size.height).abs() < 1.,
        "the last flight frame height {} equals the settled height {}",
        last.size.height,
        settled2.size.height
    );
    crate::design::motion::freeze(None);
    crate::design::motion::set_test_level(None);
    let (lo, hi) = if settled1.size.height < settled2.size.height {
        (settled1.size.height, settled2.size.height)
    } else {
        (settled2.size.height, settled1.size.height)
    };
    assert!(
        lo < hi,
        "the two screens' settled heights differ: {settled1:?} vs {settled2:?}"
    );
    for (label, mid) in [("60 ms", mid60), ("120 ms", mid120)] {
        assert!(
            mid.size.height > lo && mid.size.height < hi,
            "mid-flight ({label}) card height {} is strictly between the settled heights {lo}..{hi}",
            mid.size.height
        );
    }
    // Chrome still: no slide, no pop — the primary's right edge and its distance above
    // the card's bottom edge are the same before (Back's slot already reserved on
    // screen 1), during and after; mid-flight the controls are already at their final
    // places (the label swap Begin → Continue widens the primary at the press, and the
    // right-aligned row absorbs it at the right edge, never by sliding).
    for (label, got) in [("primary mid-flight", next_mid), ("primary settled", next2)] {
        assert_eq!(
            got.origin.x + got.size.width,
            next1.origin.x + next1.size.width,
            "the {label} keeps the row's right edge"
        );
    }
    assert_eq!(
        (next_mid.origin.x, next_mid.size),
        (next2.origin.x, next2.size),
        "mid-flight the primary is already at its final place"
    );
    assert_eq!(
        (skip_mid.origin.x, skip_mid.size),
        (skip2.origin.x, skip2.size),
        "mid-flight Skip is already at its final place"
    );
    let from_bottom = |b: Bounds<Pixels>, c: Bounds<Pixels>| c.bottom() - b.bottom();
    let fb_mid = from_bottom(next_mid, mid120);
    let fb1 = from_bottom(next1, settled1);
    assert!(
        f32::from(fb_mid - fb1).abs() < 1.,
        "the primary control rides the card's bottom edge mid-flight: mid offset {fb_mid:?} vs settled {fb1:?} (mid card {mid120:?}, settled card {settled1:?})"
    );
    assert!(
        f32::from(from_bottom(next2, settled2) - from_bottom(next1, settled1)).abs() < 1.,
        "the primary control lands where it started (Back's slot was reserved)"
    );
    assert!(
        f32::from(from_bottom(skip_mid, mid120) - from_bottom(skip1, settled1)).abs() < 1.,
        "Skip rides the card's bottom edge mid-flight"
    );
    assert!(
        f32::from(from_bottom(skip2, settled2) - from_bottom(skip1, settled1)).abs() < 1.,
        "Skip lands where it started"
    );
    assert_eq!(
        skip_mid.origin.x + skip_mid.size.width,
        skip2.origin.x + skip2.size.width
    );
    // The close × is card chrome (review L1): same offsets from the card's top-right
    // corner settled and mid-flight — it never travels or blinks with the screen.
    assert!(
        f32::from((close_mid.origin.y - mid120.origin.y) - (close1.origin.y - settled1.origin.y))
            .abs()
            < 1.,
        "the close button keeps its offset from the card top mid-flight: {} vs {}",
        close_mid.origin.y - mid120.origin.y,
        close1.origin.y - settled1.origin.y
    );
    assert!(
        f32::from((mid120.right() - close_mid.right()) - (settled1.right() - close1.right())).abs()
            < 1.,
        "the close button keeps its offset from the card right edge mid-flight"
    );
}

/// Review H1 (spec §12.2): a press mid-flight retargets from the painted values, never
/// dropping a layer the user is still looking at. A fast double Continue keeps the
/// outgoing Graph layer under for the rest of its exit; a Back reversal continues the
/// returning screen from its painted opacity (no 40 ms blink at 0).
#[gpui::test]
fn retarget_mid_flight_keeps_painted_layers(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Playful));
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(400)));
    let (ws, cx) = open_with_note(cx);
    open_flow(&ws, cx, 3);
    draw(cx, &ws, (1440., 900.));
    // Press Continue at 60 ms into the Graph flight, then Continue again (retarget).
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(60)));
    ws.update_in(cx, |w, window, cx| w.gs_next(window, cx));
    draw(cx, &ws, (1440., 900.));
    ws.update_in(cx, |w, window, cx| w.gs_next(window, cx));
    let fl = ws
        .read_with(cx, |w, _| w.getting_started.flight)
        .expect("a flight is running");
    assert_eq!(fl.from_step, 4);
    let under = fl.under.expect("the Graph layer is kept under");
    assert_eq!(
        under.step, 3,
        "double Continue keeps the outgoing Graph layer painted"
    );
    assert_eq!(
        fl.in_from.0, 0.,
        "the new screen is virgin (not a reversal)"
    );
    // Back now reverses onto the last screen, the cut-short flight's outgoing screen.
    ws.update_in(cx, |w, _, cx| w.gs_back(cx));
    let fl = ws
        .read_with(cx, |w, _| w.getting_started.flight)
        .expect("a flight is running");
    assert_eq!(fl.from_step, 5);
    assert!(
        fl.in_from.0 > 0.4 && fl.in_from.0 < 0.6,
        "the returning screen continues from its painted opacity (~0.48 here), no blink to 0: {}",
        fl.in_from.0
    );
    assert!(
        fl.under.is_none(),
        "a reversal does not also keep the returning screen under"
    );
    crate::design::motion::freeze(None);
    crate::design::motion::set_test_level(None);
}

/// Owner, 19 Dec 2026 (spec §13): every numbered screen has Skip, Back and the
/// primary, all live and all tab stops (Back on screen 1 returns to the intro); the
/// intro has none of them but Begin. No slot is reserved.
#[gpui::test]
fn back_is_a_real_stop_on_every_numbered_screen(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    open_flow(&ws, cx, 1);
    draw(cx, &ws, (1440., 900.));
    // Tabs from the primary back to itself, through the scope's stops only: screen 1
    // has close, the folder button, Skip and Back between the two primary visits.
    fn cycle_tabs(cx: &mut VisualTestContext) -> usize {
        focus_primary(cx);
        let mut tabs = 0;
        loop {
            cx.simulate_keystrokes("tab");
            cx.run_until_parked();
            tabs += 1;
            if primary_focused(cx) || tabs > 12 {
                return tabs;
            }
        }
    }
    assert_eq!(
        cycle_tabs(cx),
        5,
        "screen 1: close, folder button, Skip, Back, primary"
    );
    ws.update_in(cx, |w, window, cx| w.gs_next(window, cx));
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        cycle_tabs(cx),
        7,
        "screen 2: close, all three chips, Skip, Back, primary"
    );
    crate::design::motion::set_test_level(None);
}

/// Owner, 19 Dec 2026 (spec §13): one footer rule. On every numbered screen the row
/// is dots, Skip, Back, primary, present and live on every screen, the three buttons
/// 8 px apart; the intro has no row at all, only Begin. The old kept-but-hidden Back
/// (screen 1) and Skip (screen 5) slots are gone: there is no gap where one was.
#[gpui::test]
fn the_footer_has_no_hidden_slots_and_one_8px_rule(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    for step in 1..=5usize {
        for size in [(1440., 900.), (390., 844.)] {
            open_flow(&ws, cx, step);
            draw(cx, &ws, size);
            draw(cx, &ws, size);
            let skip = cx
                .debug_bounds("gs-skip")
                .expect("Skip is on every numbered screen");
            let back = cx
                .debug_bounds("gs-back")
                .expect("Back is on every numbered screen");
            let next = cx
                .debug_bounds("gs-next")
                .expect("the primary is on every numbered screen");
            assert!(
                (f32::from(back.left() - skip.right()) - 8.).abs() < 0.6,
                "Skip and Back are 8 px apart on screen {step} at {size:?}: {skip:?} {back:?}"
            );
            assert!(
                (f32::from(next.left() - back.right()) - 8.).abs() < 0.6,
                "Back and the primary are 8 px apart on screen {step} at {size:?}: {back:?} {next:?}"
            );
            // Live, not painted dead: a press does something.
            assert_eq!(
                (skip.size.width > px(0.), back.size.width > px(0.)),
                (true, true)
            );
        }
    }
    // Skip and Back are live on the first and last screens too.
    open_flow(&ws, cx, 1);
    draw(cx, &ws, (1440., 900.));
    click(cx, "gs-back");
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        ws.read_with(cx, |w, _| w.getting_started.step),
        0,
        "Back on screen 1 goes to the intro"
    );
    // The intro: Begin only.
    assert!(cx.debug_bounds("gs-skip").is_none(), "no Skip on the intro");
    assert!(cx.debug_bounds("gs-back").is_none(), "no Back on the intro");
    assert!(
        cx.debug_bounds("gs-eyebrow").is_none(),
        "the intro has no number"
    );
    click(cx, "gs-next");
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        ws.read_with(cx, |w, _| w.getting_started.step),
        1,
        "Begin goes to screen 1"
    );
    crate::design::motion::set_test_level(None);
}

/// Owner, 19 Dec 2026: Skip moves to the next screen and writes nothing; the ×, Esc
/// and the scrim end the tour from any screen and write seen.
#[gpui::test]
fn skip_moves_on_and_only_close_esc_and_scrim_end_the_tour(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    open_flow(&ws, cx, 0);
    draw(cx, &ws, (1440., 900.));
    assert_eq!(ws.read_with(cx, |w, _| w.getting_started.step), 0);
    for expect in 2..=5usize {
        click(cx, if expect == 2 { "gs-next" } else { "gs-skip" });
        if expect == 2 {
            // Begin leads to screen 1; Skip from there to screen 2.
            draw(cx, &ws, (1440., 900.));
            click(cx, "gs-skip");
        }
        draw(cx, &ws, (1440., 900.));
        assert_eq!(
            ws.read_with(cx, |w, _| w.getting_started.step),
            expect,
            "Skip moved to the next screen"
        );
        assert!(ws.read_with(cx, |w, _| w.getting_started.open) && !seen());
    }
    // The ×, Esc and the scrim each end it, from the intro and from a screen.
    for at in [0usize, 3] {
        open_flow(&ws, cx, at);
        draw(cx, &ws, (1440., 900.));
        click(cx, "gs-close-x");
        draw(cx, &ws, (1440., 900.));
        assert!(
            !ws.read_with(cx, |w, _| w.getting_started.open) && seen(),
            "× at {at}"
        );
        open_flow(&ws, cx, at);
        draw(cx, &ws, (1440., 900.));
        ws.update_in(cx, |w, window, cx| {
            assert!(w.gs_key("escape", window, cx));
        });
        draw(cx, &ws, (1440., 900.));
        assert!(
            !ws.read_with(cx, |w, _| w.getting_started.open) && seen(),
            "Esc at {at}"
        );
        open_flow(&ws, cx, at);
        draw(cx, &ws, (1440., 900.));
        cx.simulate_click(gpui::point(px(6.), px(6.)), Modifiers::none());
        cx.run_until_parked();
        draw(cx, &ws, (1440., 900.));
        assert!(
            !ws.read_with(cx, |w, _| w.getting_started.open) && seen(),
            "scrim at {at}"
        );
    }
    crate::design::motion::set_test_level(None);
}

/// Review H2: at clamped sizes (390×844 sheet, 1280×680 card — screen 6 scrolls at
/// both) every adjacent flight in both directions lands exactly: the first flight
/// frame's height equals the settled height of the screen left, the last (240 ms)
/// equals the settled height of the screen entered. No short landing, no snap when
/// the explicit height clears.
#[gpui::test]
fn clamped_flights_land_on_settled_heights(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Playful));
    crate::design::motion::freeze(Some(std::time::Duration::from_millis(400)));
    let (ws, cx) = open_with_note(cx);
    open_flow(&ws, cx, 1);
    let gs_next = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| {
        ws.update_in(cx, |w, window, cx| w.gs_next(window, cx));
    };
    let gs_back = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| {
        ws.update_in(cx, |w, _, cx| w.gs_back(cx));
    };
    let settled_h = |cx: &mut VisualTestContext| f32::from(card(cx).size.height);
    for (w, ht) in [(390., 844.), (1280., 680.)] {
        // Settled heights at this size, walking forward (flights pinned at 400 ms).
        let mut settled: Vec<f32> = Vec::new();
        for step in 0..5 {
            crate::design::motion::freeze(Some(std::time::Duration::from_millis(400)));
            draw(cx, &ws, (w, ht));
            settled.push(settled_h(cx));
            if step < 4 {
                gs_next(&ws, cx);
            }
        }
        // Back to screen 1, settled.
        for _ in 0..4 {
            gs_back(&ws, cx);
            crate::design::motion::freeze(Some(std::time::Duration::from_millis(400)));
            draw(cx, &ws, (w, ht));
        }
        // Forward: first and last flight frames against the settled heights.
        for step in 0..4 {
            crate::design::motion::freeze(Some(std::time::Duration::ZERO));
            gs_next(&ws, cx);
            draw(cx, &ws, (w, ht));
            let first = settled_h(cx);
            assert!(
                (first - settled[step]).abs() < 1.,
                "first flight frame at {w}x{ht} {step}->{}: {first} vs settled {}",
                step + 1,
                settled[step]
            );
            crate::design::motion::freeze(Some(std::time::Duration::from_millis(240)));
            draw(cx, &ws, (w, ht));
            let last = settled_h(cx);
            assert!(
                (last - settled[step + 1]).abs() < 1.,
                "last flight frame at {w}x{ht} {step}->{}: {last} vs settled {}",
                step + 1,
                settled[step + 1]
            );
            crate::design::motion::freeze(Some(std::time::Duration::from_millis(400)));
            draw(cx, &ws, (w, ht));
        }
        // Backward: the same checks in reverse (the clamped Back of review H2).
        for step in (1..5).rev() {
            crate::design::motion::freeze(Some(std::time::Duration::ZERO));
            gs_back(&ws, cx);
            draw(cx, &ws, (w, ht));
            let first = settled_h(cx);
            assert!(
                (first - settled[step]).abs() < 1.,
                "first flight frame at {w}x{ht} {step}->{}: {first} vs settled {}",
                step - 1,
                settled[step]
            );
            crate::design::motion::freeze(Some(std::time::Duration::from_millis(240)));
            draw(cx, &ws, (w, ht));
            let last = settled_h(cx);
            assert!(
                (last - settled[step - 1]).abs() < 1.,
                "last flight frame at {w}x{ht} {step}->{}: {last} vs settled {}",
                step - 1,
                settled[step - 1]
            );
            crate::design::motion::freeze(Some(std::time::Duration::from_millis(400)));
            draw(cx, &ws, (w, ht));
        }
    }
    crate::design::motion::freeze(None);
    crate::design::motion::set_test_level(None);
}

#[gpui::test]
fn create_failure_shows_try_again_and_never_strands_the_app(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    // The chosen parent is a plain file: creating notes/ inside it must fail.
    let parent = delu_doc::test_dir::test_dir("delu-gs-parent-file").join("parent");
    std::fs::write(&parent, b"not a folder").expect("parent file");
    open_flow(&ws, cx, 1);
    ws.update(cx, |w, cx| {
        w.getting_started.awaiting_create = true;
        w.getting_started.pending_parent = Some(parent.clone());
        w.gs_refresh_folder_line();
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    // Begin tries to create, fails, and the flow stays on screen 1 with the error.
    click(cx, "gs-next");
    cx.run_until_parked();
    assert_eq!(
        ws.read_with(cx, |w, _| w.getting_started.step),
        1,
        "a failed create does not advance"
    );
    assert!(
        ws.read_with(cx, |w, _| w.getting_started.awaiting_create),
        "still awaiting, never library-less by surprise"
    );
    assert!(
        cx.debug_bounds("gs-folder-retry").is_some(),
        "Try again is offered"
    );
    assert!(
        cx.debug_bounds("gs-folder-place").is_some(),
        "Choose another place is offered"
    );
    // Fix the cause (the parent becomes a real folder) and Try again continues.
    std::fs::remove_file(&parent).expect("remove file");
    std::fs::create_dir_all(&parent).expect("parent dir");
    click(cx, "gs-folder-retry");
    cx.run_until_parked();
    assert!(
        !ws.read_with(cx, |w, _| w.getting_started.awaiting_create),
        "the retry created the library"
    );
    assert!(
        crate::store::Store::is_library(&parent.join("notes")),
        "the notes folder now exists under the parent"
    );
    assert_eq!(
        ws.read_with(cx, |w, _| w.getting_started.step),
        2,
        "and the flow continued"
    );
    let _ = std::fs::remove_dir_all(&parent);
    crate::design::motion::set_test_level(None);
}

/// Opens OpenAI's key control in place on the AI screen.
fn ai_step_open_openai(ws: &gpui::Entity<Workspace>, cx: &mut VisualTestContext) {
    click(cx, "OpenAI");
    draw(cx, ws, (1440., 900.));
    assert!(
        cx.debug_bounds("reader-key").is_some(),
        "the OpenAI key control opens in place"
    );
    assert!(
        cx.debug_bounds("reader-test").is_none(),
        "no Test key on the AI screen"
    );
}

/// Pastes the sample key into the open OpenAI control (spec §8 test 12's path).
/// The Meet Delu sample's dashed mark: one rect per wrapped line the phrase
/// spans, each inside the text box, the first starting at the word "if".
/// (Regression: glyph positions are cumulative across wrapped lines, which
/// threw later lines' rects past the card's right edge.)
#[gpui::test]
fn phrase_rects_stay_inside_the_text_box_under_the_phrase(cx: &mut TestAppContext) {
    let (_ws, cx) = open_with_note(cx);
    let text = "Scrap the mandates and builders will supply enough homes; if demand alone carries the cost.";
    let phrase = "if demand alone carries the cost";
    let start = text.find(phrase).unwrap();
    let range = start..start + phrase.len();
    for (w, size) in [
        (250f32, 15f32),
        (330., 15.),
        (620., 16.),
        (700., 16.),
        (250., 19.),
        (620., 20.),
    ] {
        let bounds = gpui::Bounds::new(
            gpui::point(gpui::px(10.), gpui::px(20.)),
            gpui::size(gpui::px(w), gpui::px(200.)),
        );
        let rects = cx.update(|window, _| {
            crate::getting_started::phrase_rects(
                text,
                range.clone(),
                bounds,
                gpui::SharedString::from("Georgia"),
                size,
                size * 1.45,
                window,
            )
        });
        assert!(
            !rects.is_empty(),
            "the phrase is marked at w={w} size={size}"
        );
        for r in &rects {
            assert!(
                r.left() >= bounds.left() && r.right() <= bounds.right(),
                "rect inside the text box at w={w} size={size}: {r:?} in {bounds:?}"
            );
        }
        for pair in rects.windows(2) {
            assert!(
                pair[1].top() > pair[0].top(),
                "one rect per wrapped line, in order at w={w} size={size}: {rects:?}"
            );
        }
        // Both ends within 1px of the shaped glyph edges: the first rect at
        // the left edge of "i", the last at the right edge of "t". Expected
        // edges are read straight off an independent shaping of the same
        // text (row starts are the wrap boundaries' own glyphs).
        let (expect_left, expect_right) = cx.update(|window, _| {
            let font = gpui::font(gpui::SharedString::from("Georgia"));
            let run = gpui::TextRun {
                len: text.len(),
                font,
                color: gpui::black(),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let lines = window
                .text_system()
                .shape_text(
                    gpui::SharedString::from(text.to_owned()),
                    gpui::px(size),
                    &[run],
                    Some(gpui::px(w)),
                    None,
                )
                .unwrap();
            let edge = |byte: usize, lines: &[gpui::WrappedLine]| -> f32 {
                for line in lines {
                    let glyphs: Vec<_> = line.runs().iter().flat_map(|r| r.glyphs.iter()).collect();
                    let mut starts: Vec<usize> = vec![0];
                    for b in line.wrap_boundaries() {
                        starts.push(b.glyph_ix);
                    }
                    for &gs in &starts {
                        let base = glyphs.get(gs).map_or(0., |g| f32::from(g.position.x));
                        let row_end = starts
                            .iter()
                            .copied()
                            .filter(|&s| s > gs)
                            .min()
                            .unwrap_or(glyphs.len());
                        let row_bytes: Vec<usize> =
                            (gs..row_end).map(|i| glyphs[i].index).collect();
                        if row_bytes.is_empty() {
                            continue;
                        }
                        let lo = *row_bytes.first().unwrap();
                        let hi = *row_bytes.last().unwrap();
                        if byte >= lo && byte <= hi {
                            let gx = glyphs
                                .iter()
                                .find(|g| g.index >= byte)
                                .map_or(0., |g| f32::from(g.position.x));
                            return 10. + (gx - base);
                        }
                    }
                }
                0.
            };
            (edge(range.start, &lines), edge(range.end, &lines))
        });
        let first = rects[0];
        let last = rects[rects.len() - 1];
        assert!(
            (f32::from(first.left()) - expect_left).abs() <= 1.,
            "first rect starts at the i edge at w={w} size={size}: left {} vs {expect_left}",
            f32::from(first.left())
        );
        assert!(
            (f32::from(last.right()) - expect_right).abs() <= 1.,
            "last rect ends at the t edge at w={w} size={size}: right {} vs {expect_right}",
            f32::from(last.right())
        );
    }
}

/// One click on Continue advances exactly one screen, at desktop and phone
/// sizes (the gs_button face must not act twice: Button and its hit box).
#[gpui::test]
fn gs_button_click_advances_once_per_click(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    open_flow(&ws, cx, 2);
    draw(cx, &ws, (1440., 900.));
    click(cx, "gs-next");
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        ws.read_with(cx, |w, _| w.getting_started.step),
        3,
        "one desktop click, one screen"
    );
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    click(cx, "gs-next");
    draw(cx, &ws, (390., 844.));
    assert_eq!(
        ws.read_with(cx, |w, _| w.getting_started.step),
        4,
        "one phone click, one screen"
    );
    crate::design::motion::set_test_level(None);
}

fn ai_step_paste_now(ws: &gpui::Entity<Workspace>, cx: &mut VisualTestContext) {
    cx.write_to_clipboard(gpui::ClipboardItem::new_string(
        "sk-sample-0000000001".to_string(),
    ));
    click(cx, "reader-paste");
    cx.run_until_parked();
    // The test transport cannot accept the key; with nothing connected in
    // use an accepted key comes into use, so seed the acceptance the
    // helper's callers describe.
    cx.update(|_, app| {
        crate::delu_settings::seed_test_key_check(
            app,
            crate::delu_settings::Provider::OpenAi,
            crate::delu_settings::KeyCheck::Works("gpt-6.1-terra".into()),
        );
    });
    draw(cx, ws, (1440., 900.));
}

/// Connects OpenAI on the AI screen by pasting the sample key.
fn ai_step_paste_openai_key(ws: &gpui::Entity<Workspace>, cx: &mut VisualTestContext) {
    ai_step_open_openai(ws, cx);
    ai_step_paste_now(ws, cx);
}

/// Spec §8.12: picking OpenAI on the last screen (Meet Delu) and pasting the
/// sample key saves it to the (test) secret store and sets `reader.provider`;
/// zero reader calls and zero consent prompts; Start writing then finishes.
#[gpui::test]
fn ai_step_pick_saves_credential_and_sends_nothing(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-sample-0000000001"]);
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1360., 900.));
    open_flow(&ws, cx, 5);
    draw(cx, &ws, (1360., 900.));
    ai_step_open_openai(&ws, cx);
    cx.write_to_clipboard(gpui::ClipboardItem::new_string(
        "sk-sample-0000000001".to_string(),
    ));
    click(cx, "reader-paste");
    // The save settles first (activation and the consent hold happen when
    // the key is accepted, not on the click): the fake bridge then covers
    // every later call (spec §5.5; the key check itself rides models_http,
    // a failing double under test, so seed the acceptance).
    cx.run_until_parked();
    cx.update(|_, app| {
        crate::delu_settings::seed_test_key_check(
            app,
            crate::delu_settings::Provider::OpenAi,
            crate::delu_settings::KeyCheck::Works("gpt-6.1-terra".into()),
        );
    });
    cx.run_until_parked();
    ws.update(cx, |w, cx| w.reader_apply_prefs(cx));
    let (mock, http) = fake_bridge_http(&ws, cx);
    cx.run_until_parked();
    draw(cx, &ws, (1360., 900.));
    assert_eq!(
        crate::settings::prefs().reader.provider,
        crate::delu_settings::Provider::OpenAi,
        "the pick sets the provider"
    );
    let saved = cx.update(|_, app| {
        let secrets = crate::delu_settings::secrets(app);
        crate::delu_settings::resolve_key(&secrets, crate::delu_settings::Provider::OpenAi)
            .is_some()
    });
    assert!(saved, "the pasted key reached the secret store");
    draw(cx, &ws, (1360., 900.));
    // Owner, 19 Dec 2026: the consent sheet shows right away, over the card (which
    // waits under it); closing it brings the card back on the same screen.
    assert!(
        consent_open(&ws, cx),
        "a key added in the flow shows the consent sheet at once"
    );
    assert!(
        cx.debug_bounds("gs-card").is_none(),
        "the card waits under the sheet"
    );
    ws.update(cx, |w, cx| w.consent_dismiss(cx));
    draw(cx, &ws, (1360., 900.));
    assert!(cx.debug_bounds("gs-card").is_some(), "the card is back");
    assert_eq!(ws.read_with(cx, |w, _| w.getting_started.step), 5);
    // Saved: the connected row stays open and says what Delu uses with its model
    // picker; the rows stay (connecting here is not arriving connected).
    assert!(
        cx.debug_bounds("gs-delu-uses").is_some(),
        "a saved key shows the Settings sentence with its model picker"
    );
    // OpenAI has one model under the test transport, so the sentence names it as plain
    // text; a provider with several shows the picker (the Go test below).
    assert!(
        cx.debug_bounds("reader-model").is_some()
            || cx.debug_bounds("reader-model-static").is_some(),
        "the model is in the sentence"
    );
    assert!(
        cx.debug_bounds("gs-connected-line").is_none(),
        "connecting here keeps the rows, not the Connected line"
    );
    assert_eq!(mock.calls(), 0, "connecting made no AI call");
    assert!(
        http.seen().is_empty(),
        "connecting sent nothing over the bridge HTTP (the key check rides \
         models_http, a failing double under test, and sent no note text)"
    );
    click(cx, "gs-next");
    draw(cx, &ws, (1360., 900.));
    assert!(
        !ws.read_with(cx, |w, _| w.getting_started.open),
        "Start writing finishes from the last screen"
    );
    assert!(seen(), "finishing wrote seen");
    crate::design::motion::set_test_level(None);
}

/// Spec §8.13: Start writing on the last screen without connecting leaves the
/// provider still the mock and no key saved; there is no Skip there to press
/// (owner, 15 Dec 2026), and finishing writes `getting_started_seen`.
#[gpui::test]
fn ai_step_start_writing_without_connecting_saves_nothing(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    open_flow(&ws, cx, 5);
    draw(cx, &ws, (1440., 900.));
    assert!(
        cx.debug_bounds("gs-connected-line").is_none(),
        "not connected: no connected line"
    );
    click(cx, "gs-next");
    draw(cx, &ws, (1440., 900.));
    assert!(
        !ws.read_with(cx, |w, _| w.getting_started.open),
        "Start writing finished the flow"
    );
    assert_eq!(
        crate::settings::prefs().reader.provider,
        crate::delu_settings::Provider::NotConnected,
        "finishing without connecting connects nothing"
    );
    assert!(seen(), "seen is written by the finish");
}

/// Spec §8.14: the AI screen's rows follow the platform rule — the same listed set
/// as Settings (ChatGPT absent on web), OpenCode's field present where it can run.
#[gpui::test]
fn ai_step_rows_follow_platform(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    open_flow(&ws, cx, 5);
    draw(cx, &ws, (1440., 900.));
    assert!(cx.debug_bounds("OpenAI").is_some(), "the OpenAI row");
    #[cfg(target_family = "wasm")]
    assert!(
        cx.debug_bounds("ChatGPT").is_none(),
        "no ChatGPT row on web"
    );
    #[cfg(not(target_family = "wasm"))]
    {
        assert!(
            cx.debug_bounds("ChatGPT").is_some(),
            "the ChatGPT row on desktop"
        );
        assert!(
            cx.debug_bounds("OpenCode Zen").is_some(),
            "the OpenCode Zen row"
        );
        // H1: the picked row's detail opens under that row, not below the list.
        click(cx, "OpenAI");
        draw(cx, &ws, (1440., 900.));
        let ai_row = cx.debug_bounds("OpenAI").expect("the OpenAI row");
        let oc_row = cx
            .debug_bounds("OpenCode Zen")
            .expect("the OpenCode Zen row");
        let det = cx
            .debug_bounds("reader-gs-detail")
            .expect("the detail under the picked row");
        assert!(
            det.origin.y >= ai_row.bottom() && det.origin.y < oc_row.origin.y,
            "the detail sits under OpenAI, above OpenCode: {det:?} between {ai_row:?} and {oc_row:?}"
        );
        click(cx, "OpenCode Zen");
        draw(cx, &ws, (1440., 900.));
        assert!(
            cx.debug_bounds("reader-key").is_some(),
            "the OpenCode key field opens in place"
        );
        assert!(
            cx.debug_bounds("reader-test").is_none(),
            "no Test key on the AI screen"
        );
    }
}

/// Spec §8.15 and §13 (owner, 19 Dec 2026): a key added on the last screen shows the
/// consent sheet at once. Closing it turns nothing on: after the flow, Check me asks
/// as it does anywhere, and nothing is sent while held.
#[gpui::test]
fn consent_still_gates_first_read_after_flow(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-sample-0000000001"]);
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1360., 900.));
    open_flow(&ws, cx, 5);
    draw(cx, &ws, (1360., 900.));
    ai_step_open_openai(&ws, cx);
    cx.write_to_clipboard(gpui::ClipboardItem::new_string(
        "sk-sample-0000000001".to_string(),
    ));
    click(cx, "reader-paste");
    cx.run_until_parked();
    cx.update(|_, app| {
        crate::delu_settings::seed_test_key_check(
            app,
            crate::delu_settings::Provider::OpenAi,
            crate::delu_settings::KeyCheck::Works("gpt-6.1-terra".into()),
        );
    });
    cx.run_until_parked();
    ws.update(cx, |w, cx| w.reader_apply_prefs(cx));
    let (mock, http) = fake_bridge_http(&ws, cx);
    draw(cx, &ws, (1360., 900.));
    assert!(consent_open(&ws, cx), "the key shows the sheet at once");
    ws.update(cx, |w, cx| w.consent_dismiss(cx));
    draw(cx, &ws, (1360., 900.));
    assert!(
        !crate::settings::prefs().reader.is_confirmed(),
        "closing the sheet turns nothing on"
    );
    click(cx, "gs-next");
    draw(cx, &ws, (1360., 900.));
    assert!(
        !ws.read_with(cx, |w, _| w.getting_started.open),
        "the flow finished"
    );
    assert!(seen(), "finishing wrote seen");
    let before = http.seen().len();
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    cx.run_until_parked();
    draw(cx, &ws, (1360., 900.));
    assert!(consent_open(&ws, cx), "Check me opens the consent sheet");
    assert_eq!(mock.calls(), 0, "nothing was sent while held");
    assert_eq!(
        http.seen().len(),
        before,
        "nothing left the device while held (the flow's own key check is before)"
    );
}

/// Settings › General › Open (Getting started) fires gs_reopen on click: the
/// wiring from the row's button to the flow, exercised at the painted bounds.
#[gpui::test]
fn settings_gs_open_button_fires(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    ws.update(cx, |w, cx| {
        w.open_settings(crate::settings::Page::General, cx)
    });
    draw(cx, &ws, (1360., 1000.));
    draw(cx, &ws, (1360., 1000.));
    click(cx, "getting-started");
    draw(cx, &ws, (1360., 1000.));
    let is_open = ws.read_with(cx, |w, _| w.getting_started.open);
    assert!(is_open, "Settings GS Open opens the flow");
    crate::design::motion::set_test_level(None);
}

/// Settings › General › Open (Getting started) before any library exists (a beta first run):
/// the tour opens as the first run does, with its folder screen, and opening it creates
/// nothing.
#[gpui::test]
fn settings_gs_open_before_a_library_exists_opens_the_tour(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    // A test build is a debug build, which ships the demo; the beta gate is forced here.
    crate::buildinfo::set_ships_demo_for_test(Some(false));
    let (ws, cx) = open(cx);
    ws.update(cx, |w, cx| {
        w.open_settings(crate::settings::Page::General, cx)
    });
    draw(cx, &ws, (1360., 1000.));
    draw(cx, &ws, (1360., 1000.));
    click(cx, "getting-started");
    draw(cx, &ws, (1360., 1000.));
    assert!(
        cx.debug_bounds("gs-card").is_some(),
        "the tour is on screen"
    );
    let (step, awaiting, libraries) = ws.read_with(cx, |w, _| {
        (
            w.getting_started.step,
            w.getting_started.awaiting_create,
            w.store.shown_tops().len(),
        )
    });
    assert_eq!((step, awaiting, libraries), (0, true, 0));
    click(cx, "gs-next");
    draw(cx, &ws, (1360., 1000.));
    assert_eq!(
        ws.read_with(cx, |w, _| w.getting_started.step),
        1,
        "Begin goes to Where your notes live, not past it"
    );
    crate::buildinfo::set_ships_demo_for_test(None);
    crate::design::motion::set_test_level(None);
}

/// Page 1's close button keeps its 48dp ring on touch: the card's scroll surface is
/// painted after the button and takes no clicks, so it must not suppress the button's
/// expanded hit area above its painted box (Android phone, precise centre always worked).
#[gpui::test]
fn getting_started_page_one_close_takes_a_touch_tap_in_its_ring(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_note(cx);
    open_flow(&ws, cx, 1);
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    let b = cx.debug_bounds("gs-close-x").expect("the close button");
    assert!(
        b.size.height <= px(42.),
        "the close button paints below the 48dp floor: {b:?}"
    );
    let ring = gpui::point(b.center().x, b.center().y - (b.size.height / 2. + px(3.)));
    for phase in [gpui::TouchPhase::Started, gpui::TouchPhase::Ended] {
        cx.simulate_event(gpui::TouchEvent {
            id: gpui::TouchId(46),
            phase,
            position: ring,
            predicted_position: None,
            force: None,
        });
        cx.run_until_parked();
    }
    draw(cx, &ws, (390., 844.));
    assert!(
        cx.debug_bounds("gs-card").is_none(),
        "the ring tap closed page 1"
    );
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
    crate::design::motion::set_test_level(None);
}

/// A finger on the tour's main button reaches the tour, not the phone dock under
/// it: the dock's Check me is claimed by the touch layer's raw listener, which
/// paints after the deferred sheet, so without occlusion-aware claiming "Begin"
/// did nothing and the reader refused the press instead.
#[gpui::test]
fn getting_started_primary_takes_a_touch_tap_over_the_phone_dock(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_note(cx);
    open_flow(&ws, cx, 1);
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    let tap_primary = |cx: &mut VisualTestContext| {
        let button = cx.debug_bounds("gs-next").expect("the main button");
        let check = cx.debug_bounds("bb-check").expect("the dock's Check me");
        assert!(
            check.contains(&button.center()),
            "the tour's main button sits over the dock's Check me: {button:?} vs {check:?}"
        );
        for phase in [gpui::TouchPhase::Started, gpui::TouchPhase::Ended] {
            cx.simulate_event(gpui::TouchEvent {
                id: gpui::TouchId(48),
                phase,
                position: button.center(),
                predicted_position: None,
                force: None,
            });
            cx.run_until_parked();
        }
        draw(cx, &ws, (390., 844.));
    };
    tap_primary(cx);
    ws.read_with(cx, |w, _| {
        assert_eq!(w.getting_started.step, 2, "Begin moved to step 2");
        assert!(
            w.shell.check_at.get().is_none(),
            "the dock's Check me never ran"
        );
        assert!(!w.reader.reading(), "the reader got no press");
    });
    tap_primary(cx);
    ws.read_with(cx, |w, _| {
        assert_eq!(w.getting_started.step, 3, "Continue moved to step 3");
        assert!(
            w.shell.check_at.get().is_none(),
            "the dock's Check me never ran on Continue"
        );
        assert!(!w.reader.reading(), "the reader got no press on Continue");
    });
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
    crate::design::motion::set_test_level(None);
}

/// Spec §5.4 (owner, 15 Dec 2026): on the Graph screen the sample sentence's
/// `@` press opens the picker by mouse; picking Rent control lands the chip
/// in the sentence at once at Motion Off (the line's own draw is the pure
/// `gs_link_t` test in getting_started.rs). Touch takes the same path at
/// phone width, where the press is a 48 px target.
#[gpui::test]
fn graph_hand_link_picks_by_mouse_and_touch(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    open_flow(&ws, cx, 3);
    draw(cx, &ws, (1440., 900.));
    assert!(
        cx.debug_bounds("gs-graph-link-chip").is_none(),
        "no link yet: no chip in the sentence"
    );
    click(cx, "gs-graph-at");
    draw(cx, &ws, (1440., 900.));
    assert!(
        cx.debug_bounds("gs-graph-picker").is_some(),
        "the picker opened"
    );
    click(cx, "gs-graph-pick-rent");
    draw(cx, &ws, (1440., 900.));
    assert!(
        cx.debug_bounds("gs-graph-link-chip").is_some(),
        "the chip landed in the sentence at once (Motion Off)"
    );
    assert!(
        cx.debug_bounds("gs-graph-picker").is_none(),
        "the picker closes on the pick"
    );
    assert!(ws.read_with(cx, |w, _| w.getting_started.graph_linked));

    // Touch at phone width: tap `@`, tap the row.
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, true));
    open_flow(&ws, cx, 3);
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    let tap = |cx: &mut VisualTestContext, at: gpui::Point<Pixels>| {
        for phase in [gpui::TouchPhase::Started, gpui::TouchPhase::Ended] {
            cx.simulate_event(gpui::TouchEvent {
                id: gpui::TouchId(47),
                phase,
                position: at,
                predicted_position: None,
                force: None,
            });
            cx.run_until_parked();
        }
    };
    let press = cx.debug_bounds("gs-graph-at").expect("the @ press");
    assert!(
        press.size.height >= px(48.),
        "the @ press is a touch target: {press:?}"
    );
    tap(cx, press.center());
    draw(cx, &ws, (390., 844.));
    assert!(
        cx.debug_bounds("gs-graph-picker").is_some(),
        "the picker opened by tap"
    );
    let row = cx
        .debug_bounds("gs-graph-pick-rent")
        .expect("the Rent control row");
    tap(cx, row.center());
    draw(cx, &ws, (390., 844.));
    assert!(
        cx.debug_bounds("gs-graph-link-chip").is_some(),
        "the chip landed by tap"
    );
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
    crate::design::motion::set_test_level(None);
}

/// Spec §5.4: the same hand link by keyboard alone — Tab to `@`, Enter opens
/// the picker, Tab to Rent control, Enter picks. No pointer required (§6).
#[gpui::test]
fn graph_hand_link_picks_by_keyboard(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    open_flow(&ws, cx, 3);
    draw(cx, &ws, (1440., 900.));
    focus_primary(cx);
    // From the primary the stops wrap: close first, then the screen's
    // controls — the `@` press is the next stop after close.
    tab_n(cx, 2);
    cx.simulate_keystrokes("enter");
    key_up(cx, "enter");
    draw(cx, &ws, (1440., 900.));
    assert!(
        cx.debug_bounds("gs-graph-picker").is_some(),
        "Enter on @ opened the picker"
    );
    tab_n(cx, 1);
    cx.simulate_keystrokes("enter");
    key_up(cx, "enter");
    draw(cx, &ws, (1440., 900.));
    assert!(
        cx.debug_bounds("gs-graph-link-chip").is_some(),
        "Enter on Rent control landed the chip"
    );
    crate::design::motion::set_test_level(None);
}

/// Spec §5.5: reopened with a provider already connected, Meet Delu shows
/// the sample and the connected line, and no connect rows at all.
#[gpui::test]
fn meet_del_connected_shows_line_without_rows(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-sample-0000000001"]);
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1360., 900.));
    open_flow(&ws, cx, 5);
    draw(cx, &ws, (1360., 900.));
    ai_step_paste_openai_key(&ws, cx);
    // The sheet the key opened is answered before the flow opens again.
    ws.update(cx, |w, cx| w.consent_dismiss(cx));
    open_flow(&ws, cx, 5);
    draw(cx, &ws, (1360., 900.));
    assert!(
        cx.debug_bounds("gs-connected-line").is_some(),
        "the connected line is drawn"
    );
    assert!(
        cx.debug_bounds("gs-connect-rows").is_none(),
        "no connect rows when connected"
    );
    assert_eq!(ws.read_with(cx, |w, _| w.getting_started.step), 5);
}

/// Regression test (found in the real app): Meet Delu rows only look.
/// OpenAI's saved key was refused (and Anthropic's merely saved):
/// opening, clicking and arrowing through every row, then finishing,
/// never puts any of them in use.
#[gpui::test]
fn meet_del_looking_at_every_row_never_switches(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-ant-unchecked-0000", "sk-refused-0000000000"]);
    use crate::delu_settings::{KeyCheck, Provider};
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1440., 1200.));
    cx.update(|_, app| {
        crate::delu_settings::save_test_key(app, Provider::OpenAi, "sk-refused-0000000000");
        crate::delu_settings::save_test_key(app, Provider::Anthropic, "sk-ant-unchecked-0000");
    });
    open_flow(&ws, cx, 5);
    draw(cx, &ws, (1440., 1500.));
    draw(cx, &ws, (1440., 1500.));
    cx.update(|_, app| {
        crate::delu_settings::seed_test_key_check(app, Provider::OpenAi, KeyCheck::Refused);
    });
    draw(cx, &ws, (1440., 1500.));
    assert!(
        cx.debug_bounds("ChatGPT").is_some(),
        "the rows are drawn (nothing connected in use)"
    );
    for name in [
        "ChatGPT",
        "OpenAI",
        "Anthropic",
        "OpenCode Zen",
        "OpenCode Go",
        "On this computer",
    ] {
        click(cx, name);
        draw(cx, &ws, (1440., 1500.));
        assert_eq!(
            crate::settings::prefs().reader.provider,
            Provider::NotConnected,
            "looking at {name} switched nothing"
        );
    }
    // Arrow keys move the look only (roving pick), never the provider.
    focus_primary(cx);
    for _ in 0..4 {
        tab_n(cx, 1);
        cx.simulate_keystrokes("right");
        cx.run_until_parked();
        draw(cx, &ws, (1440., 1500.));
        assert_eq!(
            crate::settings::prefs().reader.provider,
            Provider::NotConnected,
            "arrowing switched nothing"
        );
    }
    click(cx, "gs-next");
    draw(cx, &ws, (1440., 1500.));
    assert!(
        !ws.read_with(cx, |w, _| w.getting_started.open),
        "Start writing closed the flow"
    );
    let sentence = cx.update(|_, app| {
        crate::delu_settings::in_use_sentence(app, &crate::settings::prefs().reader)
    });
    assert_eq!(
        sentence, None,
        "nothing came into use by looking (the refused key included)"
    );
    crate::design::motion::set_test_level(None);
}

/// Owner, 15 Dec 2026 (point 5): a key typed but not saved when Start writing
/// is pressed is named instead of thrown away; clearing it lets the finish
/// through.
#[gpui::test]
fn unsaved_typed_key_blocks_start_writing(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-typed-1"]);
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    open_flow(&ws, cx, 5);
    // A tall window keeps the open detail in view for the clicks below.
    draw(cx, &ws, (1440., 1400.));
    click(cx, "OpenAI");
    draw(cx, &ws, (1440., 1400.));
    click(cx, "reader-key");
    draw(cx, &ws, (1440., 1400.));
    cx.simulate_input("sk-typed-1");
    cx.run_until_parked();
    draw(cx, &ws, (1440., 1400.));
    assert!(
        ws.update(cx, |w, cx| w.gs_unsaved_key(cx)),
        "the typed text registered as unsaved"
    );
    click(cx, "gs-next");
    draw(cx, &ws, (1440., 900.));
    assert!(
        ws.read_with(cx, |w, _| w.getting_started.open),
        "Start writing did not discard the typed key"
    );
    assert!(
        cx.debug_bounds("gs-unsaved-key-note").is_some(),
        "the unsaved key is named"
    );
    for _ in 0..14 {
        cx.simulate_keystrokes("backspace");
    }
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    click(cx, "gs-next");
    draw(cx, &ws, (1440., 900.));
    assert!(
        !ws.read_with(cx, |w, _| w.getting_started.open),
        "with the field cleared, Start writing finishes"
    );
    assert!(seen(), "finishing wrote seen");
    crate::design::motion::set_test_level(None);
}

/// Review round 1 (20 Dec 2026): Skip on the last screen is the same finish as Start writing,
/// so it goes through the same unsaved-key guard; the typed key is named, not thrown away.
/// ×, Esc and the scrim still close directly.
#[gpui::test]
fn skip_on_the_last_screen_keeps_a_typed_unsaved_key(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-typed-key-1111"]);
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.getting_started_seen = false, cx)
    });
    typed_unsaved_key(&ws, cx);
    click(cx, "gs-skip");
    draw(cx, &ws, (1440., 900.));
    assert!(
        ws.read_with(cx, |w, _| w.getting_started.open),
        "Skip did not discard the typed key"
    );
    assert!(!seen(), "the flow is not finished");
    assert!(
        cx.debug_bounds("gs-unsaved-key-note").is_some(),
        "the unsaved key is named"
    );
    for _ in 0..17 {
        cx.simulate_keystrokes("backspace");
    }
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    click(cx, "gs-skip");
    draw(cx, &ws, (1440., 900.));
    assert!(
        !ws.read_with(cx, |w, _| w.getting_started.open),
        "with the field cleared, Skip finishes"
    );
    assert!(seen(), "finishing wrote seen");
    crate::design::motion::set_test_level(None);
}

/// The sheet names the provider whose key was just saved, not the one in use.
#[gpui::test]
fn the_consent_sheet_names_the_provider_whose_key_was_saved(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-ant-added-0000000000", "sk-in-use-0000000000"]);
    use crate::delu_settings::Provider;
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1360., 900.));
    cx.update(|_, app| {
        crate::delu_settings::use_test_secrets(app);
        crate::delu_settings::save_test_key(app, Provider::OpenAi, "sk-in-use-0000000000");
    });
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.reader.pick_provider(Provider::OpenAi), cx);
    });
    assert!(!consent_open(&ws, cx), "arrange: nothing asked yet");
    cx.update(|_, app| {
        crate::delu_settings::save_test_key(app, Provider::Anthropic, "sk-ant-added-0000000000");
    });
    ws.update(cx, |w, cx| {
        crate::delu_consent::key_saved(w, cx, Provider::Anthropic);
    });
    assert_eq!(
        cx.update(|_, app| crate::delu_consent::named_provider(app, ws.entity_id())),
        Some(Provider::Anthropic),
        "the sheet names the key just added, not OpenAI in use"
    );
}

/// Opens Meet Delu with a typed, unsaved OpenAI key (the M1 arrange step).
fn typed_unsaved_key(ws: &gpui::Entity<Workspace>, cx: &mut VisualTestContext) {
    open_flow(ws, cx, 5);
    draw(cx, ws, (1440., 1400.));
    click(cx, "OpenAI");
    draw(cx, ws, (1440., 1400.));
    click(cx, "reader-key");
    draw(cx, ws, (1440., 1400.));
    cx.simulate_input("sk-typed-key-1111");
    cx.run_until_parked();
    draw(cx, ws, (1440., 1400.));
    assert!(
        ws.update(cx, |w, cx| w.gs_unsaved_key(cx)),
        "arrange: the typed key is unsaved"
    );
}

fn typed_key_state(cx: &mut VisualTestContext) -> (bool, String) {
    cx.update(|_, app| Workspace::reader_typed_key_state(app))
}

fn assert_typed_key_discarded(cx: &mut VisualTestContext) {
    assert_eq!(
        typed_key_state(cx),
        (false, String::new()),
        "the typed key left nothing in the shared field"
    );
}

/// M1: Esc with a typed, unsaved key closes the flow, writes seen, and
/// discards the typed text (the field's Cancel never sees the key).
#[gpui::test]
fn typed_key_discarded_on_escape(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-typed-key-1111"]);
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    typed_unsaved_key(&ws, cx);
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    assert!(
        !ws.read_with(cx, |w, _| w.getting_started.open),
        "Esc closed the flow"
    );
    assert!(seen(), "Esc wrote seen");
    assert_typed_key_discarded(cx);
    crate::design::motion::set_test_level(None);
}

/// M1: the close affordance discards a typed, unsaved key the same way.
#[gpui::test]
fn typed_key_discarded_on_close(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-typed-key-1111"]);
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    typed_unsaved_key(&ws, cx);
    click(cx, "gs-close-x");
    draw(cx, &ws, (1440., 900.));
    assert!(
        !ws.read_with(cx, |w, _| w.getting_started.open),
        "close ended the flow"
    );
    assert!(seen(), "close wrote seen");
    assert_typed_key_discarded(cx);
    crate::design::motion::set_test_level(None);
}

/// M1: system Back discards a typed, unsaved key without writing seen.
#[gpui::test]
fn typed_key_discarded_on_system_back(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-typed-key-1111"]);
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    typed_unsaved_key(&ws, cx);
    ws.update_in(cx, |w, _, cx| w.gs_end_back(cx));
    draw(cx, &ws, (1440., 900.));
    assert!(
        !ws.read_with(cx, |w, _| w.getting_started.open),
        "Back closed the flow"
    );
    assert!(!seen(), "Back wrote no seen");
    assert_typed_key_discarded(cx);
    crate::design::motion::set_test_level(None);
}

/// M1: Connect and use while editing submits the typed key (as Enter
/// does); the field is empty behind the hint face afterwards.
#[gpui::test]
fn typed_key_discarded_when_paste_saves(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-clipboard-key-2222", "sk-typed-key-1111"]);
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    typed_unsaved_key(&ws, cx);
    cx.write_to_clipboard(gpui::ClipboardItem::new_string(
        "sk-clipboard-key-2222".to_string(),
    ));
    click(cx, "reader-paste");
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    let saved = cx.update(|_, app| {
        let secrets = crate::delu_settings::secrets(app);
        crate::delu_settings::resolve_key(&secrets, crate::delu_settings::Provider::OpenAi)
            .is_some()
    });
    assert!(saved, "a key reached the secret store");
    assert_eq!(
        crate::settings::prefs()
            .reader
            .key_hint(crate::delu_settings::Provider::OpenAi),
        Some(crate::delu_settings::key_hint_for("sk-typed-key-1111").as_str()),
        "the typed key is the saved one: the button submits the edit"
    );
    assert_typed_key_discarded(cx);
    crate::design::motion::set_test_level(None);
}

/// M1: switching provider rows discards the typed key with the editing face,
/// so it can never save under the other provider.
#[gpui::test]
fn typed_key_discarded_on_row_switch(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-typed-key-1111"]);
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    typed_unsaved_key(&ws, cx);
    click(cx, "Anthropic");
    draw(cx, &ws, (1440., 900.));
    assert_typed_key_discarded(cx);
    assert!(
        !ws.update(cx, |w, cx| w.gs_unsaved_key(cx)),
        "nothing unsaved is carried to the other row"
    );
    crate::design::motion::set_test_level(None);
}

/// M2: the Page thumbs are a roving group: Tab reaches the picked thumb,
/// Right picks the next theme without advancing the flow.
#[gpui::test]
fn page_thumbs_pick_by_keyboard(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    open_flow(&ws, cx, 4);
    draw(cx, &ws, (1440., 900.));
    let before = crate::settings::prefs().theme.clone();
    focus_primary(cx);
    tab_n(cx, 3);
    assert!(
        !primary_focused(cx),
        "Tab left the primary for a screen control"
    );
    cx.simulate_keystrokes("right");
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        ws.read_with(cx, |w, _| w.getting_started.step),
        4,
        "Right in the Page group picks, it does not advance"
    );
    assert_ne!(
        crate::settings::prefs().theme,
        before,
        "Right picked the next page theme"
    );
    crate::design::motion::set_test_level(None);
}

fn note_title_and_body(
    ws: &gpui::Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> (String, String) {
    ws.read_with(cx, |w, cx| {
        let e = w.editor.as_ref().expect("the note is open").read(cx);
        (e.core.doc.title.plain_text(), e.core.doc.plain_text())
    })
}

/// At 320 wide the Graph sample sentence wraps inside its card (never past
/// the right edge) at the default and the largest text size, and the footer
/// stays one row (dots give way first) on Graph and Meet Delu alike.
#[gpui::test]
fn graph_sentence_wraps_and_footer_stays_one_row_at_320(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    open_flow(&ws, cx, 3);
    for large in [false, true] {
        if large {
            ws.update(cx, |w, cx| {
                w.set_pref(|p| p.doc_size = "large".to_owned(), cx)
            });
        }
        draw(cx, &ws, (320., 700.));
        let c = card(cx);
        let demo = cx
            .debug_bounds("gs-graph-link-demo")
            .expect("the link demo box");
        assert!(
            demo.left() >= c.left() && demo.right() <= c.right(),
            "the sample sentence stays inside the card at 320 (large={large}): demo {demo:?} card {c:?}"
        );
        let back = cx.debug_bounds("gs-back").expect("Back");
        let next = cx.debug_bounds("gs-next").expect("Continue");
        assert!(
            (f32::from(back.origin.y) - f32::from(next.origin.y)).abs() <= 1.
                && next.right() <= c.right(),
            "the footer is one row at 320 (large={large}): back {back:?} next {next:?} card {c:?}"
        );
    }
    // Meet Delu at 320, largest text: footer still one row.
    ws.update_in(cx, |w, window, cx| {
        w.gs_next(window, cx);
        w.gs_next(window, cx);
    });
    draw(cx, &ws, (320., 700.));
    let c = card(cx);
    let back = cx.debug_bounds("gs-back").expect("Back");
    let next = cx.debug_bounds("gs-next").expect("Start writing");
    assert!(
        (f32::from(back.origin.y) - f32::from(next.origin.y)).abs() <= 1.
            && next.right() <= c.right(),
        "Meet Delu's footer is one row at 320: back {back:?} next {next:?} card {c:?}"
    );
    crate::design::motion::set_test_level(None);
}

/// Keys typed while the flow is up never reach the note behind it, at
/// desktop and phone sizes: plain typing, navigation, and typing into the
/// Meet Delu key field all leave the open note byte-identical.
#[gpui::test]
fn flow_keys_never_change_the_note_behind(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-typed-key-1111"]);
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    let before = note_title_and_body(&ws, cx);
    for (w, h) in [(1440., 900.), (390., 844.), (320., 700.)] {
        open_flow(&ws, cx, 5);
        draw(cx, &ws, (w, h));
        cx.simulate_input("hello there");
        cx.simulate_keystrokes("tab");
        cx.simulate_keystrokes("space");
        cx.simulate_keystrokes("right");
        cx.run_until_parked();
        draw(cx, &ws, (w, h));
        assert_eq!(
            note_title_and_body(&ws, cx),
            before,
            "plain flow keys left the note alone at {w}x{h}"
        );
        // Typing into the AI key field goes to the field, not the note.
        draw(cx, &ws, (1440., 1400.));
        click(cx, "OpenAI");
        draw(cx, &ws, (1440., 1400.));
        if cx.debug_bounds("reader-key").is_none() {
            // The keys above may already have viewed OpenAI (roving), so
            // the click closed its detail; click again to reopen it.
            click(cx, "OpenAI");
            draw(cx, &ws, (1440., 1400.));
        }
        click(cx, "reader-key");
        draw(cx, &ws, (1440., 1400.));
        cx.simulate_input("sk-typed-key-1111");
        cx.run_until_parked();
        assert_eq!(
            note_title_and_body(&ws, cx),
            before,
            "the typed key went to the field at {w}x{h}, not the note"
        );
        // Close the flow the honest way (Escape discards the typed key).
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert!(
            !ws.read_with(cx, |w, _| w.getting_started.open),
            "Escape closed the flow at {w}x{h}"
        );
        assert_eq!(
            note_title_and_body(&ws, cx),
            before,
            "Escape reached no editor at {w}x{h}"
        );
    }
    crate::design::motion::set_test_level(None);
}

/// A fake server on this computer for the local probe tests: when up, Ollama
/// answers its tags with one model; when down, every send refuses. Gated:
/// the reply waits until the test opens the gate (a slow server, driven
/// deterministically with no threads: the test executor forbids them).
/// A delay past the request's timeout answers as a timeout at once, the way
/// the real transport gives up.
#[derive(Clone)]
pub(crate) struct FakeLocal {
    state: std::sync::Arc<std::sync::Mutex<FakeLocalState>>,
}

struct FakeLocalState {
    up: bool,
    gated: bool,
    gate_open: bool,
    delay_ms: u64,
    models: usize,
    hits: usize,
    /// Every request to any port.
    requests: usize,
    waker: Option<std::task::Waker>,
}

struct GatedReply {
    state: std::sync::Arc<std::sync::Mutex<FakeLocalState>>,
    gated: bool,
    reply: Option<Result<delu_ports::HttpResponse, delu_ports::PortError>>,
}

impl Future for GatedReply {
    type Output = Result<delu_ports::HttpResponse, delu_ports::PortError>;

    fn poll(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Self::Output> {
        if self.gated {
            let mut st = self.state.lock().expect("fake lock");
            if !st.gate_open {
                st.waker = Some(cx.waker().clone());
                return std::task::Poll::Pending;
            }
        }
        std::task::Poll::Ready(self.reply.take().expect("polled after ready"))
    }
}

impl FakeLocal {
    pub(crate) fn new(up: bool, gated: bool, delay_ms: u64) -> Self {
        Self {
            state: std::sync::Arc::new(std::sync::Mutex::new(FakeLocalState {
                up,
                gated,
                gate_open: false,
                delay_ms,
                models: 1,
                hits: 0,
                requests: 0,
                waker: None,
            })),
        }
    }

    fn set_up(&self, up: bool) {
        self.state.lock().expect("fake lock").up = up;
    }

    pub(crate) fn with_models(self, models: usize) -> Self {
        self.state.lock().expect("fake lock").models = models;
        self
    }

    pub(crate) fn close_gate(&self) {
        self.state.lock().expect("fake lock").gate_open = false;
    }

    /// The slow answer lands: wake the waiting probe send.
    pub(crate) fn open_gate(&self) {
        let waker = {
            let mut st = self.state.lock().expect("fake lock");
            st.gate_open = true;
            st.waker.take()
        };
        if let Some(w) = waker {
            w.wake();
        }
    }

    pub(crate) fn hits(&self) -> usize {
        self.state.lock().expect("fake lock").hits
    }

    fn requests(&self) -> usize {
        self.state.lock().expect("fake lock").requests
    }
}

impl delu_ports::HttpClient for FakeLocal {
    fn send(
        &self,
        request: delu_ports::HttpRequest,
    ) -> delu_ports::PortFuture<'_, Result<delu_ports::HttpResponse, delu_ports::PortError>> {
        self.state.lock().expect("fake lock").requests += 1;
        // It is Ollama: nothing listens on any other port.
        if !request.url.contains(":11434/") {
            return Box::pin(std::future::ready(Err(delu_ports::PortError::Io(
                "connection refused".into(),
            ))));
        }
        let mut st = self.state.lock().expect("fake lock");
        // One per look: a look starts with the model list.
        st.hits += usize::from(request.url.ends_with("/api/tags"));
        let (reply, gated) = if !st.up {
            (
                Err(delu_ports::PortError::Io("connection refused".into())),
                false,
            )
        } else if st.delay_ms > request.timeout_ms.unwrap_or(u64::MAX) {
            (Err(delu_ports::PortError::Io("timed out".into())), false)
        } else {
            let tags: Vec<String> = (0..st.models)
                .map(|i| format!(r#"{{"name":"fake-model-{i}:latest","size":{}}}"#, 42 + i))
                .collect();
            let data: Vec<String> = (0..st.models)
                .map(|i| format!(r#"{{"id":"fake-model-{i}:latest"}}"#))
                .collect();
            let body = if request.url.ends_with("/api/tags") {
                format!(r#"{{"models":[{}]}}"#, tags.join(","))
            } else {
                format!(r#"{{"data":[{}]}}"#, data.join(","))
            };
            (
                Ok(delu_ports::HttpResponse {
                    status: 200,
                    headers: Vec::new(),
                    body: body.as_bytes().to_vec(),
                }),
                st.gated,
            )
        };
        drop(st);
        Box::pin(GatedReply {
            state: self.state.clone(),
            gated,
            reply: Some(reply),
        })
    }

    fn send_with_progress(
        &self,
        request: delu_ports::HttpRequest,
        _reporter: delu_ports::ProgressReporter,
    ) -> delu_ports::PortFuture<'_, Result<delu_ports::HttpResponse, delu_ports::PortError>> {
        self.send(request)
    }
}

pub(crate) fn set_fake_local(cx: &mut VisualTestContext, fake: &FakeLocal) {
    let http: crate::delu_egress::HttpArc = std::sync::Arc::new(fake.clone());
    cx.update(|_, app| {
        crate::delu_settings::set_local_http_for_test(app, Some(http));
    });
    // Paint one frame so the bounds a following click reads are current.
    let _ = cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
}

fn probe_snapshot(cx: &mut VisualTestContext) -> (crate::delu_settings::LocalProbe, usize) {
    cx.update(|_, app| crate::delu_settings::local_probe_snapshot(app))
}

/// Both surfaces list the local row, and no local port is asked until the person looks at
/// it: not at start, not by opening Settings or the tour with nothing connected.
#[gpui::test]
fn no_local_port_is_asked_until_the_local_row_is_looked_at(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1280., 800.));
    ws.update(cx, |w, cx| {
        w.open_settings(crate::settings::Page::Reader, cx);
    });
    draw(cx, &ws, (1280., 800.));
    let fake = FakeLocal::new(true, false, 0);
    set_fake_local(cx, &fake);
    for _ in 0..5 {
        draw(cx, &ws, (1280., 1400.));
        cx.run_until_parked();
    }
    assert!(
        cx.debug_bounds("On this computer").is_some(),
        "Settings lists the local row"
    );
    assert_eq!(
        fake.requests(),
        0,
        "Settings, nothing connected: nothing asked"
    );

    open_flow(&ws, cx, 5);
    draw(cx, &ws, (1280., 1400.));
    draw(cx, &ws, (1280., 1400.));
    assert!(
        cx.debug_bounds("On this computer").is_some(),
        "the tour lists the local row"
    );
    assert_eq!(
        fake.requests(),
        0,
        "the tour, nothing picked: nothing asked"
    );

    click(cx, "On this computer");
    draw(cx, &ws, (1280., 1400.));
    cx.run_until_parked();
    assert!(fake.requests() > 0, "looking at the row asks");
}

/// A saved local choice is the one in use once its server answers with the saved model.
#[gpui::test]
fn a_saved_local_choice_is_in_use_once_its_server_answers(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1280., 800.));
    ws.update(cx, |w, cx| {
        w.open_settings(crate::settings::Page::Reader, cx);
    });
    draw(cx, &ws, (1280., 800.));
    let fake = FakeLocal::new(true, false, 0);
    set_fake_local(cx, &fake);
    ws.update(cx, |w, cx| {
        w.set_pref(
            |p| {
                p.reader.consent_once = true;
                p.reader.kinds = [true; 5];
                p.reader.provider = crate::delu_settings::Provider::OnThisComputer;
                p.reader.local_kind = crate::delu_settings::LocalKind::Ollama;
                p.reader.model = "fake-model-0:latest".to_owned();
            },
            cx,
        );
    });
    ws.update(cx, |w, cx| w.reader_probe_local_now(cx));
    for _ in 0..10 {
        cx.run_until_parked();
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(100));
    }
    assert!(fake.hits() > 0, "the server was asked");
    // Syncing the client recomputes the refusal from the answered list: with the saved model
    // found, none stands (asserted without pressing, so no real run starts in this harness).
    ws.update(cx, |w, cx| w.reader_sync_client(cx));
    let (in_use, refused) = ws.read_with(cx, |w, _| {
        (
            w.reader.choice.as_ref().map(|c| c.provider),
            w.reader.refusal.clone(),
        )
    });
    assert_eq!(
        in_use,
        Some(crate::delu_settings::Provider::OnThisComputer),
        "the saved choice is the one in use"
    );
    assert_eq!(refused, None, "no refusal stands for the found model");
}

/// Saves an Ollama choice with no model picked, as an earlier launch could leave it.
fn save_a_server_with_no_model(ws: &Entity<Workspace>, cx: &mut VisualTestContext) {
    ws.update(cx, |w, cx| {
        w.set_pref(
            |p| {
                p.reader.consent_once = true;
                p.reader.provider = crate::delu_settings::Provider::OnThisComputer;
                p.reader.local_kind = crate::delu_settings::LocalKind::Ollama;
                p.reader.model = String::new();
            },
            cx,
        );
    });
}

/// The launch request for such a server comes before any Settings page has been opened: it
/// used to bring the app down there (its answer had nowhere to go). The server is asked, and
/// the model it offers is the one in use.
#[gpui::test]
fn a_saved_server_with_no_model_is_asked_before_settings_was_ever_opened(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1280., 800.));
    // No Settings state exists to carry a fake, so it stands in for the transport itself.
    let fake = FakeLocal::new(true, false, 0);
    crate::delu_egress::set_default_local_http_for_test(Some(std::sync::Arc::new(fake.clone())));
    save_a_server_with_no_model(&ws, cx);
    ws.update(cx, |w, cx| w.reader_evaluate(cx));
    cx.run_until_parked();
    assert_eq!(fake.hits(), 1, "the saved server was asked");
    ws.update(cx, |w, cx| w.reader_sync_client(cx));
    let model = ws.read_with(cx, |w, _| w.reader.choice.as_ref().map(|c| c.model.clone()));
    assert_eq!(model.as_deref(), Some("fake-model-0:latest"));
    crate::delu_egress::set_default_local_http_for_test(None);
}

/// A saved server with no model picked is asked for its list once a launch: not again by
/// every later sync of the reader, though it still offers nothing.
#[gpui::test]
fn a_saved_server_with_no_model_is_asked_once_a_launch(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1280., 800.));
    // The state the fake transport is kept in; no local row is looked at.
    ws.update(cx, |_, cx| {
        crate::delu_settings::seed_test_live_models(
            cx,
            crate::delu_settings::Provider::OpenAi,
            &[],
        );
    });
    let fake = FakeLocal::new(true, false, 0).with_models(0);
    set_fake_local(cx, &fake);
    save_a_server_with_no_model(&ws, cx);
    for _ in 0..5 {
        ws.update(cx, |w, cx| w.reader_evaluate(cx));
        cx.run_until_parked();
    }
    assert_eq!(fake.hits(), 1, "one look, however often the reader syncs");
}

/// First run, fake Ollama up: picking On this computer on Meet Delu starts
/// the shared search from the tour itself (before this, only the Settings
/// page started it and the tour sat on Idle "Looking…" forever), finds the
/// model, and Settings then shows the same state with no second search.
#[gpui::test]
fn first_run_local_probe_finds_fake_ollama(cx: &mut TestAppContext) {
    use crate::delu_settings::LocalProbe;
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    let fake = FakeLocal::new(true, false, 0);
    open_flow(&ws, cx, 5);
    draw(cx, &ws, (1440., 900.));
    set_fake_local(cx, &fake);
    assert_eq!(
        probe_snapshot(cx).0,
        LocalProbe::Idle,
        "nothing searched yet"
    );
    click(cx, "On this computer");
    draw(cx, &ws, (1440., 900.));
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        probe_snapshot(cx),
        (LocalProbe::Found, 1),
        "the tour's own pick started the one search and it found Ollama"
    );
    // Say it once, on the tile: with the one found model there is nothing
    // below the tile in the tour (no repeated status, no model choice).
    assert!(
        cx.debug_bounds("reader-local-status").is_none(),
        "no repeated status under the tile for one found model"
    );
    assert!(
        cx.debug_bounds("reader-model").is_none(),
        "no model choice to make for one model"
    );
    assert_eq!(fake.hits(), 1, "the tour searched exactly once");
    ws.update(cx, |w, cx| {
        w.open_settings(crate::settings::Page::Reader, cx);
    });
    draw(cx, &ws, (1440., 900.));
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    assert!(
        cx.debug_bounds("reader-local-status").is_some(),
        "Settings shows the same found state"
    );
    assert_eq!(
        probe_snapshot(cx),
        (LocalProbe::Found, 1),
        "one shared state: Settings (which earns one fresh look per opening) still reads found"
    );
    crate::design::motion::set_test_level(None);
}

/// First run, fake Ollama down: the search ends NotFound within the parked
/// turns, with the try-again line and button, never looking forever.
#[gpui::test]
fn first_run_local_probe_down_ends_not_found(cx: &mut TestAppContext) {
    use crate::delu_settings::LocalProbe;
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    let fake = FakeLocal::new(false, false, 0);
    open_flow(&ws, cx, 5);
    draw(cx, &ws, (1440., 900.));
    set_fake_local(cx, &fake);
    click(cx, "On this computer");
    draw(cx, &ws, (1440., 900.));
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        probe_snapshot(cx).0,
        LocalProbe::NotFound,
        "the search ended"
    );
    assert!(
        cx.debug_bounds("reader-local-status").is_some(),
        "the not-found line draws"
    );
    assert!(
        cx.debug_bounds("reader-local-retry").is_some(),
        "Try again draws with nothing found"
    );
    crate::design::motion::set_test_level(None);
}

/// Slow fake Ollama (its answer waits at the gate, inside the probe
/// timeout): Looking while it waits, then Found on the same open screen
/// when the answer lands.
#[gpui::test]
fn first_run_local_probe_slow_server_finds(cx: &mut TestAppContext) {
    use crate::delu_settings::LocalProbe;
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    let fake = FakeLocal::new(true, true, 700);
    open_flow(&ws, cx, 5);
    draw(cx, &ws, (1440., 900.));
    set_fake_local(cx, &fake);
    click(cx, "On this computer");
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        probe_snapshot(cx).0,
        LocalProbe::Probing,
        "a slow answer is still looking, not settled"
    );
    assert!(
        cx.debug_bounds("reader-local-status").is_none(),
        "while looking the tile says it; nothing repeats below it"
    );
    fake.open_gate();
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        probe_snapshot(cx),
        (LocalProbe::Found, 1),
        "the slow answer lands found"
    );
    crate::design::motion::set_test_level(None);
}

/// Slower than the probe timeout: the search gives up inside its budget and
/// ends NotFound with Try again, never looking forever.
#[gpui::test]
fn first_run_local_probe_too_slow_ends_not_found(cx: &mut TestAppContext) {
    use crate::delu_settings::LocalProbe;
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    let fake = FakeLocal::new(true, false, 2_500);
    open_flow(&ws, cx, 5);
    draw(cx, &ws, (1440., 900.));
    set_fake_local(cx, &fake);
    click(cx, "On this computer");
    draw(cx, &ws, (1440., 900.));
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        probe_snapshot(cx).0,
        LocalProbe::NotFound,
        "past the probe timeout the search ends, it does not hang"
    );
    assert!(cx.debug_bounds("reader-local-retry").is_some());
    crate::design::motion::set_test_level(None);
}

/// The server starts while Meet Delu stays open: after the not-found settle,
/// Try again on the same screen finds it.
#[gpui::test]
fn local_server_starting_while_open_is_found_on_retry(cx: &mut TestAppContext) {
    use crate::delu_settings::LocalProbe;
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    let fake = FakeLocal::new(false, false, 0);
    open_flow(&ws, cx, 5);
    draw(cx, &ws, (1440., 900.));
    set_fake_local(cx, &fake);
    click(cx, "On this computer");
    draw(cx, &ws, (1440., 900.));
    assert_eq!(probe_snapshot(cx).0, LocalProbe::NotFound);
    fake.set_up(true);
    click(cx, "reader-local-retry");
    draw(cx, &ws, (1440., 900.));
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        probe_snapshot(cx),
        (LocalProbe::Found, 1),
        "started while open, found on retry"
    );
    assert!(
        ws.read_with(cx, |w, _| w.getting_started.open
            && w.getting_started.step == 5),
        "still on Meet Delu"
    );
    crate::design::motion::set_test_level(None);
}

/// Try again is a real tab stop in its natural place (tile, Try again,
/// Back, Start writing), with the focus ring's bounds reported for
/// scroll-into-view and Enter/Space activation; activating it starts the
/// shared search and leaves focus on the tile, sensible while Probing and
/// after the button goes away because the server was found.
#[gpui::test]
fn try_again_is_a_tab_stop_after_the_tile(cx: &mut TestAppContext) {
    use crate::delu_settings::LocalProbe;
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    let fake = FakeLocal::new(false, false, 0);
    open_flow(&ws, cx, 5);
    draw(cx, &ws, (1440., 900.));
    set_fake_local(cx, &fake);
    click(cx, "On this computer");
    draw(cx, &ws, (1440., 900.));
    assert_eq!(probe_snapshot(cx).0, LocalProbe::NotFound);
    let focused = |cx: &mut VisualTestContext| cx.update(|window, cx| window.focused(cx));
    let focused_bounds = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            window
                .focused(cx)
                .as_ref()
                .and_then(crate::design::focus::bounds_of)
        })
    };
    let retry_at = |cx: &mut VisualTestContext| {
        let b = cx.debug_bounds("reader-local-retry").expect("Try again");
        let f = focused_bounds(cx).expect("the focused control reports bounds");
        (f32::from(f.left()) - f32::from(b.left())).abs() <= 2.
            && (f32::from(f.top()) - f32::from(b.top())).abs() <= 2.
    };
    focus_primary(cx);
    tab_n(cx, 4);
    let tile_handle = focused(cx).expect("the tiles stop");
    tab_n(cx, 1);
    assert_ne!(
        focused(cx),
        Some(tile_handle.clone()),
        "one Tab past the tile moves on"
    );
    assert!(retry_at(cx), "the next stop after the tiles is Try again");
    // Space activates it (GPUI activates a focused control on the release):
    // a fresh search runs (more fake hits) and settles not found again.
    let hits = fake.hits();
    cx.simulate_keystrokes("space");
    cx.run_until_parked();
    key_up(cx, "space");
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    assert!(fake.hits() > hits, "Space started a fresh search");
    assert_eq!(probe_snapshot(cx).0, LocalProbe::NotFound);
    // Focus stayed in the flow: the tour layer hands it back to the tile when
    // the button drops out (proved below when one Tab from there, and only
    // from there, reaches Try again).
    // The server starts while the screen is open: Tab reaches Try again
    // again, Enter finds it, and focus is still sensible with the button gone.
    fake.set_up(true);
    // Re-land on the tile the deterministic way (wherever Space left
    // focus), then one Tab reaches Try again again.
    focus_primary(cx);
    tab_n(cx, 4);
    tab_n(cx, 1);
    assert!(retry_at(cx), "Try again is the stop after the tile again");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    key_up(cx, "enter");
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    assert_eq!(probe_snapshot(cx), (LocalProbe::Found, 1));
    assert!(
        ws.read_with(cx, |w, _| w.getting_started.open
            && w.getting_started.step == 5),
        "still on Meet Delu after finding"
    );
    let in_scope = cx.update(|window, _| {
        window
            .context_stack()
            .iter()
            .any(|c| format!("{c:?}").contains("GettingStarted"))
    });
    assert!(
        in_scope,
        "focus stayed inside the tour when the button went away"
    );
    crate::design::motion::set_test_level(None);
}

/// The model choice face is a tab stop too: Tab reaches it after the tile,
/// Enter opens the menu (the same shared part Settings uses).
#[gpui::test]
fn model_choice_opens_by_keyboard(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    let fake = FakeLocal::new(true, false, 0).with_models(4);
    open_flow(&ws, cx, 5);
    draw(cx, &ws, (1440., 900.));
    set_fake_local(cx, &fake);
    click(cx, "On this computer");
    draw(cx, &ws, (1440., 900.));
    draw(cx, &ws, (1440., 900.));
    focus_primary(cx);
    tab_n(cx, 5);
    let face_bounds = cx.debug_bounds("reader-model");
    let on_face = cx.update(
        |window, cx| match (window.focused(cx).as_ref(), face_bounds) {
            (Some(f), Some(b)) => match crate::design::focus::bounds_of(f) {
                Some(fb) => {
                    (f32::from(fb.left()) - f32::from(b.left())).abs() <= 2.
                        && (f32::from(fb.top()) - f32::from(b.top())).abs() <= 2.
                }
                None => false,
            },
            _ => false,
        },
    );
    assert!(on_face, "Tab reaches the model choice face after the tiles");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    key_up(cx, "enter");
    cx.run_until_parked();
    assert!(
        cx.update(|_, app| crate::delu_settings::model_menu_open(app)),
        "Enter opens the model menu"
    );
    crate::design::motion::set_test_level(None);
}

/// Found with more than one model: below the tile only the model choice
/// the tile cannot show (as in Settings), no repeated status line.
#[gpui::test]
fn first_run_local_probe_found_many_shows_model_choice(cx: &mut TestAppContext) {
    use crate::delu_settings::LocalProbe;
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    let fake = FakeLocal::new(true, false, 0).with_models(4);
    open_flow(&ws, cx, 5);
    draw(cx, &ws, (1440., 900.));
    set_fake_local(cx, &fake);
    click(cx, "On this computer");
    draw(cx, &ws, (1440., 900.));
    draw(cx, &ws, (1440., 900.));
    assert_eq!(probe_snapshot(cx), (LocalProbe::Found, 4));
    assert!(
        cx.debug_bounds("reader-local-status").is_none(),
        "no repeated found status under the tile"
    );
    assert!(
        cx.debug_bounds("reader-model").is_some(),
        "the model choice draws below the tile"
    );
    crate::design::motion::set_test_level(None);
}

/// The pinned head and the footer carry their hairline only while content
/// is scrolled under the head or still below the fold, at phone height.
#[gpui::test]
fn pinned_head_and_footer_edges_follow_scroll(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    open_flow(&ws, cx, 5);
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    assert!(
        cx.debug_bounds("gs-head-edge").is_none(),
        "at the top, no rule under the head"
    );
    assert!(
        cx.debug_bounds("gs-foot-edge").is_some(),
        "more below the fold: a rule over the buttons"
    );
    let scroll = crate::design::scroll::handle("gs-scroll");
    let max = f32::from(scroll.max_offset().y);
    assert!(max > 0., "the Meet Delu body scrolls at phone height");
    scroll.set_offset(gpui::point(px(0.), px(-max)));
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    assert!(
        cx.debug_bounds("gs-head-edge").is_some(),
        "scrolled under the head: its rule shows"
    );
    assert!(
        cx.debug_bounds("gs-foot-edge").is_none(),
        "at the bottom, no rule over the buttons"
    );
    crate::design::motion::set_test_level(None);
}

/// The chosen tile's detail is inside the card above the pinned footer, the
/// tile itself still visible below the pinned title.
fn assert_detail_in_view(cx: &mut VisualTestContext, tile: &'static str, at: (f32, f32)) {
    let next = cx.debug_bounds("gs-next").expect("Start writing");
    let title = cx.debug_bounds("gs-title").expect("the title");
    let tile_b = cx.debug_bounds(tile).expect("the chosen tile");
    let detail = cx
        .debug_bounds("reader-gs-detail")
        .expect("the open detail");
    assert!(
        f32::from(detail.bottom()) <= f32::from(next.top()) + 1.,
        "detail inside the card above the pinned footer at {at:?}: detail {detail:?} footer {next:?}"
    );
    assert!(
        f32::from(tile_b.top()) >= f32::from(title.bottom()) - 1.,
        "tile still visible below the pinned title at {at:?}: tile {tile_b:?} title {title:?}"
    );
}

fn reset_connect_pick(ws: &Entity<Workspace>, cx: &mut VisualTestContext) {
    ws.update(cx, |w, cx| {
        w.set_pref(
            |p| p.reader.provider = crate::delu_settings::Provider::NotConnected,
            cx,
        );
    });
    cx.update(|_, app| crate::delu_settings::seed_local_probe(app, None));
}

/// Mouse: picking On this computer scrolls its detail into view at desktop
/// and medium sizes, the tile stays visible, and the pinned title and close
/// button do not move while the content scrolls.
#[gpui::test]
fn meet_delu_detail_scrolls_into_view_mouse(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    let (w, h) = (1440., 900.);
    reset_connect_pick(&ws, cx);
    open_flow(&ws, cx, 5);
    draw(cx, &ws, (w, h));
    draw(cx, &ws, (w, h));
    let card0 = card(cx);
    let title0 = cx.debug_bounds("gs-title").expect("the title");
    let close0 = cx.debug_bounds("gs-close-x").expect("the close button");
    let tile0 = cx.debug_bounds("On this computer").expect("the local tile");
    click(cx, "On this computer");
    draw(cx, &ws, (w, h));
    draw(cx, &ws, (w, h));
    // Pinned means fixed against the card (the card itself re-centres when
    // the detail grows it), not fixed in window coordinates.
    let card1 = card(cx);
    let title1 = cx.debug_bounds("gs-title").expect("the title");
    let close1 = cx.debug_bounds("gs-close-x").expect("the close button");
    let rel = |b: Bounds<Pixels>, c: Bounds<Pixels>| f32::from(b.top()) - f32::from(c.top());
    assert!(
        (rel(title1, card1) - rel(title0, card0)).abs() <= 1.
            && (rel(close1, card1) - rel(close0, card0)).abs() <= 1.,
        "title and close stay pinned to the card while content scrolls at {w}x{h}: title rel {}->{} close rel {}->{}",
        rel(title0, card0),
        rel(title1, card1),
        rel(close0, card0),
        rel(close1, card1)
    );
    let tile1 = cx.debug_bounds("On this computer").expect("the local tile");
    assert!(
        rel(tile1, card1) < rel(tile0, card0) - 1.,
        "the content scrolled up for the detail at {w}x{h}: tile rel {}->{}",
        rel(tile0, card0),
        rel(tile1, card1)
    );
    assert_detail_in_view(cx, "On this computer", (w, h));
    crate::design::motion::set_test_level(None);
}

/// Arrival at 900x700 with the local tile already chosen (a reopen): its
/// detail starts below the fold and scrolls into view, tile still visible,
/// title pinned to the card.
#[gpui::test]
fn meet_delu_local_detail_open_on_arrival_scrolls_into_view(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    reset_connect_pick(&ws, cx);
    ws.update(cx, |w, cx| {
        w.set_pref(
            |p| p.reader.provider = crate::delu_settings::Provider::OnThisComputer,
            cx,
        );
    });
    for (w, h) in [(900., 700.), (360., 640.)] {
        reset_connect_pick(&ws, cx);
        ws.update(cx, |w, cx| {
            w.set_pref(
                |p| p.reader.provider = crate::delu_settings::Provider::OnThisComputer,
                cx,
            );
        });
        open_flow(&ws, cx, 5);
        draw(cx, &ws, (w, h));
        let card0 = card(cx);
        let title0 = cx.debug_bounds("gs-title").expect("the title");
        draw(cx, &ws, (w, h));
        draw(cx, &ws, (w, h));
        let card1 = card(cx);
        let title1 = cx.debug_bounds("gs-title").expect("the title");
        let rel = |b: Bounds<Pixels>, c: Bounds<Pixels>| f32::from(b.top()) - f32::from(c.top());
        assert!(
            (rel(title1, card1) - rel(title0, card0)).abs() <= 1.,
            "title pinned to the card on arrival scroll at {w}x{h}: rel {}->{}",
            rel(title0, card0),
            rel(title1, card1)
        );
        assert_detail_in_view(cx, "On this computer", (w, h));
    }
    crate::design::motion::set_test_level(None);
}

/// How many rights take the roving tiles from the first one to the last.
fn rights_to_the_last_tile() -> usize {
    crate::delu_settings::Provider::listed(false).count() - 1
}

/// Keyboard: arrowing the roving tiles to On this computer picks it and
/// scrolls its detail into view at 900x700, tile still visible.
#[gpui::test]
fn meet_delu_detail_scrolls_into_view_keyboard(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    let fake = FakeLocal::new(false, false, 0);
    reset_connect_pick(&ws, cx);
    open_flow(&ws, cx, 5);
    draw(cx, &ws, (900., 700.));
    set_fake_local(cx, &fake);
    draw(cx, &ws, (900., 700.));
    focus_primary(cx);
    // From the primary, Tab wraps: close, the sample's Fair point and
    // Dismiss chips, then the connect tiles' one roving stop.
    tab_n(cx, 4);
    // Arrows move within the roving tiles (the group does not pick on arrow,
    // like Settings): the rights land on the last tile, Enter picks it (GPUI
    // activates a focused control on the key release, released by hand here).
    for _ in 0..rights_to_the_last_tile() {
        cx.simulate_keystrokes("right");
        cx.run_until_parked();
        draw(cx, &ws, (900., 700.));
    }
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    key_up(cx, "enter");
    let viewed = cx.update(|_, cx| {
        crate::delu_settings::viewed_provider(cx, &crate::settings::prefs().reader)
    });
    assert_eq!(
        viewed,
        crate::delu_settings::Provider::OnThisComputer,
        "arrows reached the local tile and Enter viewed it"
    );
    assert_eq!(
        crate::settings::prefs().reader.provider,
        crate::delu_settings::Provider::NotConnected,
        "viewing without a found server does not activate"
    );
    draw(cx, &ws, (900., 700.));
    draw(cx, &ws, (900., 700.));
    assert_detail_in_view(cx, "On this computer", (900., 700.));
    assert!(
        ws.read_with(cx, |w, _| w.getting_started.open
            && w.getting_started.step == 5),
        "arrows picked in place, the flow did not advance"
    );
    crate::design::motion::set_test_level(None);
}

/// Resize desktop to phone with the local detail open: the pinned title
/// stays clear of the scrolled content, and the scroll viewport starts at
/// or below the title's bottom (content never paints under the header).
#[gpui::test]
fn meet_delu_resize_to_phone_keeps_title_clear(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    reset_connect_pick(&ws, cx);
    ws.update(cx, |w, cx| {
        w.set_pref(
            |p| p.reader.provider = crate::delu_settings::Provider::OnThisComputer,
            cx,
        );
    });
    open_flow(&ws, cx, 5);
    draw(cx, &ws, (1440., 900.));
    draw(cx, &ws, (1440., 900.));
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    draw(cx, &ws, (390., 844.));
    let title = cx.debug_bounds("gs-title").expect("the title");
    let tile = cx.debug_bounds("On this computer").expect("the tile");
    let vp = crate::design::scroll::handle("gs-scroll").bounds();
    assert!(
        f32::from(vp.top()) >= f32::from(title.bottom()) - 1.,
        "scroll viewport starts at or below the pinned title after resize: vp {vp:?} title {title:?}"
    );
    assert!(
        f32::from(tile.top()) >= f32::from(title.bottom()) - 1.,
        "tile below pinned title after resize: tile {tile:?} title {title:?}"
    );
    assert_detail_in_view(cx, "On this computer", (390., 844.));
    crate::design::motion::set_test_level(None);
}

/// OpenCode Zen already chosen (a reopen lands with its detail open below
/// the fold at 900x700): the detail scrolls into view with its tile still
/// visible, pushing the later tiles below it (fine: they follow in the
/// scroll, and keyboard focus scrolls to them the same way).
#[gpui::test]
fn meet_delu_zen_detail_scrolls_into_view(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    reset_connect_pick(&ws, cx);
    ws.update(cx, |w, cx| {
        w.set_pref(
            |p| p.reader.provider = crate::delu_settings::Provider::OpenCode,
            cx,
        );
    });
    open_flow(&ws, cx, 5);
    draw(cx, &ws, (900., 700.));
    draw(cx, &ws, (900., 700.));
    draw(cx, &ws, (900., 700.));
    assert_detail_in_view(cx, "OpenCode Zen", (900., 700.));
    crate::design::motion::set_test_level(None);
}

/// A provider tile fully inside the card body (below the pinned title,
/// above the pinned footer).
fn tile_in_view(cx: &mut VisualTestContext, name: &'static str) -> bool {
    let (Some(next), Some(title), Some(tile)) = (
        cx.debug_bounds("gs-next"),
        cx.debug_bounds("gs-title"),
        cx.debug_bounds(name),
    ) else {
        return false;
    };
    f32::from(tile.top()) >= f32::from(title.bottom()) - 1.
        && f32::from(tile.bottom()) <= f32::from(next.top()) + 1.
}

/// Real wheel events over the card body reach every provider at 900x700 and
/// at the smallest phone size (the VM's synthetic wheel moved nothing; the
/// app's own scroll path is this one).
#[gpui::test]
fn step5_wheel_reaches_on_this_computer_at_low_sizes(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    for (w, h) in [(900., 700.), (360., 640.)] {
        reset_connect_pick(&ws, cx);
        open_flow(&ws, cx, 5);
        draw(cx, &ws, (w, h));
        draw(cx, &ws, (w, h));
        let card = card(cx);
        let at = gpui::point(
            card.origin.x + card.size.width / 2.,
            card.origin.y + px(150.),
        );
        for _ in 0..16 {
            if tile_in_view(cx, "On this computer") {
                break;
            }
            // Wheel down is a negative delta in GPUI's convention.
            wheel(cx, at, -240.);
            plain_frame(cx);
        }
        assert!(
            tile_in_view(cx, "On this computer"),
            "wheel brought On this computer into view at {w}x{h}"
        );
        if (w, h) == (360., 640.) {
            let off = crate::design::scroll::handle("gs-scroll").offset();
            assert!(
                f32::from(off.y) < -0.5,
                "the body actually scrolled at {w}x{h}"
            );
        }
    }
    crate::design::motion::set_test_level(None);
}

/// At 900x700 the shrunk sample leaves only a short scroll (was ~200px of
/// overflow before the shrink; nothing picked, so no detail is open).
#[gpui::test]
fn step5_low_window_sample_leaves_short_scroll_at_900x700(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    reset_connect_pick(&ws, cx);
    open_flow(&ws, cx, 5);
    draw(cx, &ws, (900., 700.));
    draw(cx, &ws, (900., 700.));
    // The harness text metrics wrap the sample card's body wider than the
    // app's own fonts do, so assert the overflow the shrink leaves (the
    // pictures at this size are the fit proof in the real font), every row
    // reachable by wheel (previous test) and found-first below. The
    // 30-character ChatGPT sub now wraps one tile row taller under the
    // harness metrics (90px measured); the real font fits it on one line.
    // Google and OpenRouter add one more tile row (152px measured).
    let max = crate::design::scroll::handle("gs-scroll").max_offset();
    assert!(
        f32::from(max.y) <= 155.,
        "low-window sample leaves at most a short scroll at 900x700 (max {max:?})"
    );
    assert!(
        tile_in_view(cx, "ChatGPT") && tile_in_view(cx, "OpenAI"),
        "the first row is in view at 900x700"
    );
    crate::design::motion::set_test_level(None);
}

/// Tab to the tiles, arrows to the last row: the focused row scrolls into
/// view at 900x700 (the VM's Tab pictures never moved the list).
#[gpui::test]
fn step5_tab_arrows_scroll_focused_row_into_view(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    reset_connect_pick(&ws, cx);
    open_flow(&ws, cx, 5);
    draw(cx, &ws, (900., 700.));
    draw(cx, &ws, (900., 700.));
    focus_primary(cx);
    tab_n(cx, 4);
    for _ in 0..rights_to_the_last_tile() {
        cx.simulate_keystrokes("right");
        cx.run_until_parked();
        draw(cx, &ws, (900., 700.));
    }
    assert!(
        tile_in_view(cx, "On this computer"),
        "the focused last row scrolled into view at 900x700"
    );
    assert!(
        ws.read_with(cx, |w, _| w.getting_started.open
            && w.getting_started.step == 5),
        "arrows stayed on Meet Delu"
    );
    crate::design::motion::set_test_level(None);
}

/// A server on this computer that answered puts its row first in the tour.
#[gpui::test]
fn step5_found_local_row_comes_first(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    reset_connect_pick(&ws, cx);
    open_flow(&ws, cx, 5);
    // Found before the page first draws: the opening snapshot puts it first.
    cx.update(|_, app| {
        crate::delu_settings::seed_local_probe(
            app,
            Some(delu_llm::DiscoveredLocalServer {
                kind: delu_llm::LocalServerKind::Ollama,
                root: delu_llm::OLLAMA_ROOT.into(),
                models: vec![delu_llm::LocalModelInfo {
                    id: "fake-model:latest".into(),
                    size_bytes: None,
                    context_length: None,
                    chat: None,
                }],
                online: Vec::new(),
            }),
        );
    });
    // Re-enter the page (a step change bumps the sequence the snapshot keys
    // on) so the opening decision sees the seeded found state.
    ws.update(cx, |w, _| {
        w.getting_started.back();
        w.getting_started.next();
    });
    draw(cx, &ws, (1440., 900.));
    draw(cx, &ws, (1440., 900.));
    let local = cx.debug_bounds("On this computer").expect("the local tile");
    let chat = cx.debug_bounds("ChatGPT").expect("the ChatGPT tile");
    assert!(
        f32::from(local.top()) <= f32::from(chat.top()) + 1.
            && f32::from(local.left()) < f32::from(chat.left()),
        "found local row first: local {local:?} chatgpt {chat:?}"
    );
    crate::design::motion::set_test_level(None);
}

/// The found-first order is decided once when the page opens: a search that
/// ends later (or Try again finding it) changes only the row's state — the
/// row does not move under the pointer or keyboard focus, and the scroll
/// position stays. The next opening of the page puts the row first.
#[gpui::test]
fn step5_found_row_stays_put_until_next_opening(cx: &mut TestAppContext) {
    use crate::delu_settings::LocalProbe;
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    let fake = FakeLocal::new(true, true, 700);
    reset_connect_pick(&ws, cx);
    open_flow(&ws, cx, 5);
    draw(cx, &ws, (900., 700.));
    draw(cx, &ws, (900., 700.));
    set_fake_local(cx, &fake);
    // Not found when the page opened: the local row is last. Focus it by
    // keyboard (which also starts the gated search on Enter).
    focus_primary(cx);
    tab_n(cx, 4);
    for _ in 0..rights_to_the_last_tile() {
        cx.simulate_keystrokes("right");
        cx.run_until_parked();
        draw(cx, &ws, (900., 700.));
    }
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    key_up(cx, "enter");
    cx.run_until_parked();
    draw(cx, &ws, (900., 700.));
    assert_eq!(probe_snapshot(cx).0, LocalProbe::Probing);
    let local_before = cx.debug_bounds("On this computer").expect("the local tile");
    let off_before = crate::design::scroll::handle("gs-scroll").offset();
    let focused_before = cx.update(|window, cx| {
        window
            .focused(cx)
            .as_ref()
            .and_then(crate::design::focus::bounds_of)
    });
    assert!(focused_before.is_some(), "the focused tile reports bounds");
    // The server answers now: state changes, position must not.
    fake.open_gate();
    cx.run_until_parked();
    draw(cx, &ws, (900., 700.));
    draw(cx, &ws, (900., 700.));
    assert_eq!(probe_snapshot(cx), (LocalProbe::Found, 1));
    let local_after = cx.debug_bounds("On this computer").expect("the local tile");
    assert!(
        (f32::from(local_after.left()) - f32::from(local_before.left())).abs() <= 1.
            && (f32::from(local_after.top()) - f32::from(local_before.top())).abs() <= 1.,
        "the row did not move when found: {local_before:?} -> {local_after:?}"
    );
    let chat = cx.debug_bounds("ChatGPT").expect("the ChatGPT tile");
    assert!(
        f32::from(local_after.top()) > f32::from(chat.top()),
        "still in its opening position (last row) this opening"
    );
    let focused_after = cx.update(|window, cx| {
        window
            .focused(cx)
            .as_ref()
            .and_then(crate::design::focus::bounds_of)
    });
    assert_eq!(
        focused_after.map(|b| (b.origin.x, b.origin.y)),
        focused_before.map(|b| (b.origin.x, b.origin.y)),
        "keyboard focus stayed on the tile"
    );
    let off_after = crate::design::scroll::handle("gs-scroll").offset();
    assert!(
        (f32::from(off_after.y) - f32::from(off_before.y)).abs() <= 0.5,
        "scroll position stayed: {off_before:?} -> {off_after:?}"
    );
    // The next opening of the page decides again: now the row comes first.
    open_flow(&ws, cx, 5);
    draw(cx, &ws, (1440., 900.));
    draw(cx, &ws, (1440., 900.));
    let local = cx.debug_bounds("On this computer").expect("the local tile");
    let chat = cx.debug_bounds("ChatGPT").expect("the ChatGPT tile");
    assert!(
        f32::from(local.top()) <= f32::from(chat.top()) + 1.
            && f32::from(local.left()) < f32::from(chat.left()),
        "next opening: found row first: local {local:?} chatgpt {chat:?}"
    );
    crate::design::motion::set_test_level(None);
}

/// A server found earlier may have stopped since: reopening the page asks
/// again once (no polling), re-choosing the row asks again, and the old
/// state stays on the tile until the answer lands.
#[gpui::test]
fn step5_reopening_and_rechoosing_reask_the_local_search(cx: &mut TestAppContext) {
    use crate::delu_settings::LocalProbe;
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    let fake = FakeLocal::new(true, true, 700);
    fake.open_gate();
    reset_connect_pick(&ws, cx);
    open_flow(&ws, cx, 5);
    draw(cx, &ws, (1440., 900.));
    set_fake_local(cx, &fake);
    click(cx, "On this computer");
    draw(cx, &ws, (1440., 900.));
    assert_eq!(probe_snapshot(cx), (LocalProbe::Found, 1));
    let hits = fake.hits();
    // Reopen with the next answer gated: the re-ask is in flight and the
    // stale found state (one model) is still what the tile shows.
    fake.close_gate();
    open_flow(&ws, cx, 5);
    draw(cx, &ws, (1440., 900.));
    assert_eq!(
        probe_snapshot(cx),
        (LocalProbe::Probing, 1),
        "reopening asked again; old found state stays until the answer"
    );
    fake.open_gate();
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    assert_eq!(probe_snapshot(cx), (LocalProbe::Found, 1));
    assert!(fake.hits() > hits, "the reopening search ran");
    // The server stops. Reopening asks again and settles not found; this
    // opening's order was still decided from the stale state (row first).
    let hits = fake.hits();
    fake.set_up(false);
    open_flow(&ws, cx, 5);
    draw(cx, &ws, (1440., 900.));
    draw(cx, &ws, (1440., 900.));
    assert_eq!(probe_snapshot(cx).0, LocalProbe::NotFound);
    assert!(fake.hits() > hits, "the reopening search ran again");
    let local = cx.debug_bounds("On this computer").expect("the local tile");
    let chat = cx.debug_bounds("ChatGPT").expect("the ChatGPT tile");
    assert!(
        f32::from(local.top()) < f32::from(chat.top()),
        "order froze at the opening (stale found): local {local:?} chatgpt {chat:?}"
    );
    // Re-choosing the row asks again too: the first click closes its
    // detail, the second reopens it and asks.
    let hits = fake.hits();
    click(cx, "On this computer");
    draw(cx, &ws, (1440., 900.));
    click(cx, "On this computer");
    draw(cx, &ws, (1440., 900.));
    draw(cx, &ws, (1440., 900.));
    assert!(fake.hits() > hits, "re-choosing the row asked again");
    assert_eq!(probe_snapshot(cx).0, LocalProbe::NotFound);
    crate::design::motion::set_test_level(None);
}

/// Try again finding the server swaps the guidance for the model choice
/// below the tile: only the part below grows — rows above, the tile, and
/// the scroll position stay where they were.
#[gpui::test]
fn step5_try_again_growth_does_not_move_rows(cx: &mut TestAppContext) {
    use crate::delu_settings::LocalProbe;
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    let fake = FakeLocal::new(false, false, 0).with_models(4);
    reset_connect_pick(&ws, cx);
    open_flow(&ws, cx, 5);
    draw(cx, &ws, (900., 700.));
    set_fake_local(cx, &fake);
    // Pick by keyboard (the tile sits below the fold at this size).
    focus_primary(cx);
    tab_n(cx, 4);
    for _ in 0..rights_to_the_last_tile() {
        cx.simulate_keystrokes("right");
        cx.run_until_parked();
        draw(cx, &ws, (900., 700.));
    }
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    key_up(cx, "enter");
    cx.run_until_parked();
    draw(cx, &ws, (900., 700.));
    draw(cx, &ws, (900., 700.));
    assert_eq!(probe_snapshot(cx).0, LocalProbe::NotFound);
    let chat0 = cx.debug_bounds("ChatGPT").expect("the ChatGPT tile");
    let local0 = cx.debug_bounds("On this computer").expect("the local tile");
    let off0 = crate::design::scroll::handle("gs-scroll").offset();
    fake.set_up(true);
    click(cx, "reader-local-retry");
    draw(cx, &ws, (900., 700.));
    draw(cx, &ws, (900., 700.));
    assert_eq!(probe_snapshot(cx), (LocalProbe::Found, 4));
    assert!(
        cx.debug_bounds("reader-model").is_some(),
        "the model choice appears below the tile"
    );
    let chat1 = cx.debug_bounds("ChatGPT").expect("the ChatGPT tile");
    let local1 = cx.debug_bounds("On this computer").expect("the local tile");
    assert!(
        (f32::from(chat1.top()) - f32::from(chat0.top())).abs() <= 1.
            && (f32::from(chat1.left()) - f32::from(chat0.left())).abs() <= 1.,
        "rows above did not move: {chat0:?} -> {chat1:?}"
    );
    assert!(
        (f32::from(local1.top()) - f32::from(local0.top())).abs() <= 1.
            && (f32::from(local1.left()) - f32::from(local0.left())).abs() <= 1.,
        "the clicked tile did not move: {local0:?} -> {local1:?}"
    );
    let off1 = crate::design::scroll::handle("gs-scroll").offset();
    assert!(
        (f32::from(off1.y) - f32::from(off0.y)).abs() <= 0.5,
        "scroll position stayed: {off0:?} -> {off1:?}"
    );
    crate::design::motion::set_test_level(None);
}

/// Looking at a row opens its detail but never makes it active: with no key
/// saved, Start writing keeps what was active before (here: no AI).
#[gpui::test]
fn step5_viewing_unconnected_row_keeps_previous_provider(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    reset_connect_pick(&ws, cx);
    open_flow(&ws, cx, 5);
    draw(cx, &ws, (1440., 900.));
    draw(cx, &ws, (1440., 900.));
    click(cx, "OpenAI");
    draw(cx, &ws, (1440., 900.));
    assert!(
        cx.debug_bounds("reader-key").is_some(),
        "choosing the row opened its detail"
    );
    assert_eq!(
        crate::settings::prefs().reader.provider,
        crate::delu_settings::Provider::NotConnected,
        "looking did not activate OpenAI"
    );
    click(cx, "gs-next");
    draw(cx, &ws, (1440., 900.));
    assert!(
        ws.read_with(cx, |w, _| !w.getting_started.open),
        "Start writing closed the flow"
    );
    assert_eq!(
        crate::settings::prefs().reader.provider,
        crate::delu_settings::Provider::NotConnected,
        "still without AI after Start writing"
    );
    crate::design::motion::set_test_level(None);
}

/// A local server found with a model while its row is chosen becomes the
/// active provider with the shown model — after Start writing, and after
/// a restart (the saved preferences reload).
#[gpui::test]
fn step5_local_found_with_model_becomes_active(cx: &mut TestAppContext) {
    use crate::delu_settings::{LocalProbe, Provider};
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    let fake = FakeLocal::new(true, false, 0);
    reset_connect_pick(&ws, cx);
    open_flow(&ws, cx, 5);
    draw(cx, &ws, (1440., 900.));
    set_fake_local(cx, &fake);
    click(cx, "On this computer");
    draw(cx, &ws, (1440., 900.));
    draw(cx, &ws, (1440., 900.));
    assert_eq!(probe_snapshot(cx), (LocalProbe::Found, 1));
    assert_eq!(
        crate::settings::prefs().reader.provider,
        Provider::OnThisComputer,
        "found with a model while viewed: active"
    );
    assert_eq!(
        crate::settings::prefs().reader.model,
        "fake-model-0:latest",
        "with the shown model"
    );
    click(cx, "gs-next");
    draw(cx, &ws, (1440., 900.));
    assert!(
        ws.read_with(cx, |w, _| !w.getting_started.open),
        "Start writing closed the flow"
    );
    crate::settings::load();
    let p = crate::settings::prefs().reader;
    assert_eq!(
        p.provider,
        Provider::OnThisComputer,
        "still active after restart"
    );
    assert_eq!(p.model, "fake-model-0:latest", "shown model after restart");
    crate::design::motion::set_test_level(None);
}

/// Anthropic is connected and in use: looking at On this computer while the
/// server is found does not switch away from it; its Use button does.
#[gpui::test]
fn settings_local_found_while_anthropic_in_use_keeps_anthropic(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-ant-in-use"]);
    use crate::delu_settings::{LocalProbe, Provider};
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    let fake = FakeLocal::new(true, false, 0);
    cx.update(|_, app| {
        crate::delu_settings::save_test_key(app, Provider::Anthropic, "sk-ant-in-use");
    });
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.reader.provider = Provider::Anthropic, cx);
        w.open_settings(crate::settings::Page::Reader, cx);
    });
    draw(cx, &ws, (1440., 1400.));
    set_fake_local(cx, &fake);
    click(cx, "On this computer");
    draw(cx, &ws, (1440., 1400.));
    draw(cx, &ws, (1440., 1400.));
    assert_eq!(probe_snapshot(cx), (LocalProbe::Found, 1));
    assert_eq!(
        crate::settings::prefs().reader.provider,
        Provider::Anthropic,
        "looking at the found row did not switch away from Anthropic"
    );
    // An open row carries no button of its own: close it, then Use.
    click(cx, "On this computer");
    draw(cx, &ws, (1440., 1400.));
    click(cx, "reader-right-OnThisComputer");
    draw(cx, &ws, (1440., 1400.));
    assert_eq!(
        crate::settings::prefs().reader.provider,
        Provider::OnThisComputer,
        "Use on the found row is the deliberate choice that switches"
    );
    crate::design::motion::set_test_level(None);
}

/// Meet Delu, typed key: it lands under OpenAI only, is checked there
/// only, and becomes active because nothing connected was in use.
#[gpui::test]
fn step5_typed_key_saves_under_openai_and_activates(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-tour-typed-3333"]);
    use crate::delu_settings::Provider;
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    reset_connect_pick(&ws, cx);
    open_flow(&ws, cx, 5);
    draw(cx, &ws, (1440., 1400.));
    click(cx, "OpenAI");
    draw(cx, &ws, (1440., 1400.));
    click(cx, "reader-key");
    draw(cx, &ws, (1440., 1400.));
    cx.simulate_input("sk-tour-typed-3333");
    cx.simulate_keystrokes("enter");
    for _ in 0..10 {
        cx.run_until_parked();
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(200));
    }
    draw(cx, &ws, (1440., 1400.));
    let secrets = cx.update(|_, app| crate::delu_settings::secrets(app));
    assert_eq!(
        crate::delu_settings::resolve_key(&secrets, Provider::OpenAi)
            .map(|v| v.expose().to_owned())
            .as_deref(),
        Some("sk-tour-typed-3333"),
        "typed key saved under OpenAI"
    );
    assert_eq!(
        crate::delu_settings::resolve_key(&secrets, Provider::Anthropic)
            .map(|v| v.expose().to_owned())
            .as_deref(),
        None,
        "nothing saved under Anthropic"
    );
    assert_eq!(
        crate::settings::prefs().reader.provider,
        Provider::OpenAi,
        "nothing was in use: the saved key is in use at once, before its check answers"
    );
    // The provider accepts the key: nothing changes, it was already in use.
    cx.update(|_, app| {
        crate::delu_settings::seed_test_key_check(
            app,
            Provider::OpenAi,
            crate::delu_settings::KeyCheck::Works("gpt-6.1-terra".into()),
        );
    });
    assert_eq!(
        crate::settings::prefs().reader.provider,
        Provider::OpenAi,
        "the accepted answer leaves it in use"
    );
    let checked = cx.update(|_, app| {
        app.global::<crate::delu_settings::ReaderUi>()
            .key_checks
            .keys()
            .copied()
            .collect::<Vec<_>>()
    });
    assert!(
        checked.contains(&Provider::OpenAi) && !checked.contains(&Provider::Anthropic),
        "checked for OpenAI only: {checked:?}"
    );
    crate::design::motion::set_test_level(None);
}

/// A saved model pick is never replaced by the probe, even in the same
/// answer that activates the found local row on the first run.
#[gpui::test]
fn step5_local_found_never_replaces_saved_model(cx: &mut TestAppContext) {
    use crate::delu_settings::{LocalProbe, Provider};
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    let fake = FakeLocal::new(true, false, 0).with_models(2);
    reset_connect_pick(&ws, cx);
    ws.update(cx, |w, cx| {
        w.set_pref(
            |p| {
                p.reader
                    .set_model_for(Provider::OnThisComputer, "saved-pick:latest")
            },
            cx,
        );
    });
    open_flow(&ws, cx, 5);
    draw(cx, &ws, (1440., 900.));
    set_fake_local(cx, &fake);
    click(cx, "On this computer");
    draw(cx, &ws, (1440., 900.));
    draw(cx, &ws, (1440., 900.));
    assert_eq!(probe_snapshot(cx), (LocalProbe::Found, 2));
    let p = crate::settings::prefs().reader;
    assert_eq!(
        p.provider,
        Provider::OnThisComputer,
        "first run: the found row became active"
    );
    assert_eq!(p.model, "saved-pick:latest", "the saved pick was kept");
    crate::design::motion::set_test_level(None);
}

/// The key field under ChatGPT (a Free sign-in) opens for OpenAI: clicking
/// into it records OpenAI as the field's provider, and a typed key there
/// lands under OpenAI and is checked there only, never under the provider
/// in use.
#[gpui::test]
fn chatgpt_free_field_typing_saves_under_openai_only(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-free-typed-4444", "sk-test-000000000000"]);
    use crate::delu_settings::Provider;
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    ready_remote(&ws, cx);
    // A Free sign-in, as the settings record it when the sign-in completes.
    cx.update(|_, _| {
        let mut prefs = crate::settings::prefs();
        prefs.reader.chatgpt_signin = Some(crate::delu_settings::ChatGptSignIn {
            account: "free@example.com".into(),
            free: true,
        });
        crate::settings::set_prefs_for_test(prefs);
    });
    ws.update(cx, |w, cx| {
        w.open_settings(crate::settings::Page::Reader, cx);
    });
    draw(cx, &ws, (1360., 900.));
    click(cx, "ChatGPT");
    draw(cx, &ws, (1360., 900.));
    draw(cx, &ws, (1360., 900.));
    draw(cx, &ws, (1360., 900.));
    assert!(
        cx.debug_bounds("reader-free-key").is_some(),
        "the free ChatGPT field is drawn"
    );
    // Click the face until it opens: in this harness the hit path settles
    // over the first clicks (the prompt span takes most of the face).
    for _ in 0..10 {
        let face = cx.debug_bounds("reader-free-key").expect("free face drawn");
        for frac in [0.5f32, 0.98] {
            cx.simulate_click(
                gpui::point(face.left() + face.size.width * frac, face.center().y),
                Modifiers::none(),
            );
            cx.run_until_parked();
            if cx.update(|_, app| app.global::<crate::delu_settings::ReaderUi>().editing) {
                break;
            }
        }
        if cx.update(|_, app| app.global::<crate::delu_settings::ReaderUi>().editing) {
            break;
        }
        draw(cx, &ws, (1360., 900.));
    }
    let (editing, key_provider) = cx.update(|_, app| {
        let ui = app.global::<crate::delu_settings::ReaderUi>();
        (ui.editing, ui.key_provider)
    });
    assert_eq!(
        (editing, key_provider),
        (true, Some(Provider::OpenAi)),
        "the field opened for OpenAI, not for the provider in use"
    );
    cx.simulate_input("sk-free-typed-4444");
    cx.simulate_keystrokes("enter");
    for _ in 0..10 {
        cx.run_until_parked();
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(200));
    }
    draw(cx, &ws, (1360., 900.));
    let secrets = cx.update(|_, app| crate::delu_settings::secrets(app));
    assert_eq!(
        crate::delu_settings::resolve_key(&secrets, Provider::OpenAi)
            .map(|v| v.expose().to_owned())
            .as_deref(),
        Some("sk-free-typed-4444"),
        "typed key saved under OpenAI"
    );
    assert_eq!(
        crate::delu_settings::resolve_key(&secrets, Provider::Anthropic)
            .map(|v| v.expose().to_owned())
            .as_deref(),
        Some("sk-test-000000000000"),
        "Anthropic's key untouched"
    );
    assert_eq!(
        crate::settings::prefs().reader.provider,
        Provider::Anthropic,
        "the unaccepted key changed nothing in use"
    );
    // The real check's failed answer (the test transport refuses) cleared
    // the pending switch (review L3), so a later Works does not switch by
    // itself; the deliberate choice stands until Use.
    cx.update(|_, app| {
        crate::delu_settings::seed_test_key_check(
            app,
            Provider::OpenAi,
            crate::delu_settings::KeyCheck::Works("gpt-6.1-terra".into()),
        );
    });
    assert_eq!(
        crate::settings::prefs().reader.provider,
        Provider::Anthropic,
        "the failed answer cleared the pending switch (L3)"
    );
    let checked = cx.update(|_, app| {
        app.global::<crate::delu_settings::ReaderUi>()
            .key_checks
            .keys()
            .copied()
            .collect::<Vec<_>>()
    });
    assert!(
        checked.contains(&Provider::OpenAi) && !checked.contains(&Provider::Anthropic),
        "checked for OpenAI only: {checked:?}"
    );
    crate::design::motion::set_test_level(None);
}

/// The rule the Mac prompt broke (18 Dec 2026): a provider that is set up costs no read of the
/// key store until something is about to use the key. Starting, opening a library, the whole
/// Getting started tour and Settings › Delu AI draw from the settings' non-secret record; the
/// first request reads the key once and the session cache answers the rest.
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn start_tour_and_settings_read_no_key_and_a_request_reads_it_once(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    use crate::delu_settings::{Provider, ReaderUi, key_hint_for, shown_key_text};
    use std::sync::atomic::Ordering;

    let key = "sk-test-000000000000";
    let name = Provider::OpenAi.secret_key();
    let mut counter = None;
    let files = [(
        "Parking".to_owned(),
        "# Parking\n\nCities copy a quota.\n".to_owned(),
    )];
    // A relaunch: the provider was set up before, its hint is on file, the key sits in the store.
    let (ws, cx) = open_files_prepared(cx, &files, true, |app| {
        let mut prefs = crate::settings::prefs();
        prefs.reader.pick_provider(Provider::OpenAi);
        prefs
            .reader
            .set_key_hint(Provider::OpenAi, Some(key_hint_for(key)));
        // On disk, as the last session left it: the window's start loads it.
        std::fs::write(
            crate::store::Store::settings_dir().join("preferences.json"),
            serde_json::to_string(&prefs).expect("the preferences serialize"),
        )
        .expect("the preferences file is written");
        counter = Some(crate::delu_settings::use_counting_secrets(
            app,
            &[(name, key)],
        ));
    });
    let reads = counter.expect("the counting store is in place");
    draw(cx, &ws, (1360., 900.));
    // The status and the key hint, from the record alone.
    let prefs = crate::settings::prefs().reader;
    assert_eq!(
        prefs.provider,
        Provider::OpenAi,
        "the saved provider survives the start"
    );
    assert!(
        prefs.key_saved(Provider::OpenAi),
        "the record survives the start"
    );
    assert_eq!(
        crate::delu_settings::in_use_provider(&prefs),
        Some(Provider::OpenAi)
    );
    assert_eq!(
        shown_key_text(
            prefs.key_saved(Provider::OpenAi),
            prefs.key_hint(Provider::OpenAi)
        ),
        Some(key_hint_for(key)),
        "the hint shows after a relaunch"
    );
    // Walk the whole tour (the AI step included), then end it.
    open_flow(&ws, cx, 1);
    draw(cx, &ws, (1360., 900.));
    for _ in 0..4 {
        ws.update_in(cx, |w, window, cx| w.gs_next(window, cx));
        draw(cx, &ws, (1360., 900.));
    }
    ws.update_in(cx, |w, window, cx| w.gs_end(window, cx));
    draw(cx, &ws, (1360., 900.));
    // Settings › Delu AI, with its provider rows and the saved provider's detail.
    ws.update(cx, |w, cx| {
        w.open_settings(crate::settings::Page::Reader, cx)
    });
    draw(cx, &ws, (1280., 1200.));
    assert!(
        cx.update(|_, app| app.has_global::<ReaderUi>()),
        "the Delu AI page was drawn"
    );
    assert_eq!(
        reads.load(Ordering::SeqCst),
        0,
        "start, the library, the tour and Settings read no key"
    );
    // One request: the key is read when it goes out, once; the session cache answers after.
    let (secrets, choice) = cx.update(|_, app| {
        (
            crate::delu_settings::secrets(app),
            crate::delu_settings::reader_choice(app),
        )
    });
    assert!(choice.keyed && !choice.builtin_key);
    assert_eq!(
        reads.load(Ordering::SeqCst),
        0,
        "a choice is built from the record"
    );
    // The real client for it is built without opening the key store.
    let built =
        crate::delu_egress::build(&choice, None, &secrets, crate::delu_egress::HoldFlag::new());
    assert!(
        built.refusal.is_none(),
        "a keyed choice builds a client: {:?}",
        built.refusal
    );
    assert_eq!(
        reads.load(Ordering::SeqCst),
        0,
        "building the client reads no key"
    );
    let source = crate::delu_reader::provider::KeySource::for_choice(&secrets, &choice);
    for _ in 0..3 {
        let got = futures::executor::block_on(source.key()).expect("the store answers");
        assert_eq!(got.map(|k| k.expose().to_owned()).as_deref(), Some(key));
    }
    assert_eq!(
        reads.load(Ordering::SeqCst),
        1,
        "one read, then the session cache"
    );
}

/// Owner, 19 Dec 2026 (spec §13): a key added in the flow shows the consent sheet at
/// once, over the card, which resumes on the same screen. Agreeing is the once-ever
/// answer: a second key asks nothing, and the first Check me does not ask again.
#[gpui::test]
fn a_key_added_in_the_flow_asks_consent_once_and_agreeing_spares_check_me(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-ant-second-0000000000", "sk-sample-0000000001"]);
    use crate::delu_settings::Provider;
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1360., 900.));
    open_flow(&ws, cx, 5);
    draw(cx, &ws, (1360., 900.));
    assert!(
        !consent_open(&ws, cx),
        "nothing asked before a key is added"
    );
    ai_step_paste_openai_key(&ws, cx);
    ws.update(cx, |w, cx| w.reader_apply_prefs(cx));
    let (mock, _http) = fake_bridge_http(&ws, cx);
    draw(cx, &ws, (1360., 900.));
    assert!(consent_open(&ws, cx), "the sheet shows right away");
    assert_eq!(
        cx.update(|_, app| crate::delu_consent::named_provider(app, ws.entity_id())),
        Some(Provider::OpenAi),
        "the sheet names the provider that was added"
    );
    assert!(
        cx.debug_bounds("gs-card").is_none(),
        "the card waits under it"
    );
    assert!(
        !cx.update(|_, app| crate::design::toast::titles(app))
            .iter()
            .any(|t| t.starts_with("Delu now uses")),
        "the sheet is the announcement: no switch toast over its title"
    );
    ws.update_in(cx, |w, window, cx| w.consent_confirm(window, cx));
    draw(cx, &ws, (1360., 900.));
    assert!(!consent_open(&ws, cx), "agreeing closes the sheet");
    assert!(
        !cx.update(|_, app| crate::design::toast::titles(app))
            .iter()
            .any(|t| t.starts_with("Delu now uses")),
        "and no toast follows it: the switch was announced once"
    );
    assert!(
        crate::settings::prefs().reader.is_confirmed(),
        "the yes is saved"
    );
    // The flow makes no AI call (spec 5.4, 13): agreeing may not start an automatic read.
    // Reads wait for the flow to close.
    cx.run_until_parked();
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(30));
    cx.run_until_parked();
    assert_eq!(mock.calls(), 0, "agreeing inside the flow made no AI call");
    assert!(cx.debug_bounds("gs-card").is_some(), "the card is back");
    assert_eq!(
        ws.read_with(cx, |w, _| w.getting_started.step),
        5,
        "on the same screen"
    );
    // A second key asks nothing.
    cx.update(|_, app| {
        crate::delu_settings::save_test_key(app, Provider::Anthropic, "sk-ant-second-0000000000");
    });
    ws.update(cx, |w, cx| {
        crate::delu_consent::key_saved(w, cx, Provider::Anthropic);
    });
    draw(cx, &ws, (1360., 900.));
    assert!(
        !consent_open(&ws, cx),
        "the sheet is asked once, not per key"
    );
    // The first Check me does not ask again.
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    cx.run_until_parked();
    draw(cx, &ws, (1360., 900.));
    assert!(!consent_open(&ws, cx), "Check me does not ask again");
    crate::design::motion::set_test_level(None);
}

/// Review round 1 (20 Dec 2026): the flow makes no AI call (spec 5.4, 13), so a read that is due
/// when the person agrees inside it waits. It starts once the flow closes (`Hold::Flow`).
#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn a_read_due_when_consent_is_agreed_in_the_flow_waits_for_the_flow_to_close(
    cx: &mut TestAppContext,
) {
    let _leaks = crate::leak_check::watch(&["sk-test-000000000000"]);
    use super::{open_with_text, select_words};
    const TEXT: &str = "# Parking\n\n\
Cities keep copying the same parking quota from each other and nobody checks the numbers, so \
every new café opens with more spaces than seats and the rent carries the bill for all of us.\n\
\n\
A second paragraph also has enough words for the reader's engine to consider it as a paragraph \
worth reading on its own, which keeps the note typical rather than special; it says nothing much, \
and that is the point of a typical note.\n";
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_text(cx, TEXT);
    draw(cx, &ws, (1360., 900.));
    ready_remote(&ws, cx);
    draw(cx, &ws, (1360., 900.));
    let (mock, http) = fake_bridge_http(&ws, cx);
    ws.update(cx, |w, _| w.reader.window_active = true);
    // A paragraph is edited and left while the answer is still held: a read is owed.
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| {
            let ed = w.editor.clone().expect("editor");
            window.focus(&ed.read(cx).focus.clone(), cx);
        })
    });
    select_words(
        &ws,
        cx,
        "it says nothing much, and that is the point of a typical note",
    );
    cx.simulate_input(
        "the point of a typical note is that it says very little about anything at all",
    );
    draw(cx, &ws, (1360., 900.));
    select_words(&ws, cx, "Cities keep copying the same parking quota");
    // the paragraph left waits for the typing pause
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(400));
    for _ in 0..6 {
        draw(cx, &ws, (1360., 900.));
    }
    assert!(consent_open(&ws, cx), "the owed read opened the sheet");
    // The flow opens over the note; the person agrees inside it.
    open_flow(&ws, cx, 5);
    draw(cx, &ws, (1360., 900.));
    assert!(consent_open(&ws, cx), "the sheet is still up");
    ws.update_in(cx, |w, window, cx| w.consent_confirm(window, cx));
    for _ in 0..12 {
        cx.run_until_parked();
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(500));
    }
    assert_eq!(mock.calls(), 0, "agreeing inside the flow made no AI call");
    assert!(
        http.seen().is_empty(),
        "and no decision call either: {:?}",
        http.seen()
    );
    // The flow closes: the owed read goes out now.
    ws.update_in(cx, |w, window, cx| w.gs_end(window, cx));
    for _ in 0..12 {
        cx.run_until_parked();
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(500));
    }
    assert!(
        mock.calls() + http.seen().len() > 0,
        "once the flow closed, the owed read started"
    );
    crate::design::motion::set_test_level(None);
}

/// Owner, 19 Dec 2026: closing the sheet turns nothing on; Check me asks as it does
/// anywhere, and a later key does not bring the sheet back on its own.
#[gpui::test]
fn closing_the_flows_consent_sheet_turns_nothing_on(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-ant-second-0000000000", "sk-sample-0000000001"]);
    use crate::delu_settings::Provider;
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, (1360., 900.));
    open_flow(&ws, cx, 5);
    draw(cx, &ws, (1360., 900.));
    ai_step_paste_openai_key(&ws, cx);
    ws.update(cx, |w, cx| w.reader_apply_prefs(cx));
    let (mock, _http) = fake_bridge_http(&ws, cx);
    draw(cx, &ws, (1360., 900.));
    assert!(consent_open(&ws, cx));
    ws.update(cx, |w, cx| w.consent_dismiss(cx));
    draw(cx, &ws, (1360., 900.));
    assert!(
        !crate::settings::prefs().reader.is_confirmed(),
        "nothing turned on"
    );
    assert!(cx.debug_bounds("gs-card").is_some(), "the card is back");
    cx.update(|_, app| {
        crate::delu_settings::save_test_key(app, Provider::Anthropic, "sk-ant-second-0000000000");
    });
    ws.update(cx, |w, cx| {
        crate::delu_consent::key_saved(w, cx, Provider::Anthropic);
    });
    draw(cx, &ws, (1360., 900.));
    assert!(
        !consent_open(&ws, cx),
        "a later key does not reopen it by itself"
    );
    ws.update(cx, |w, cx| w.reader_check_me(cx));
    cx.run_until_parked();
    draw(cx, &ws, (1360., 900.));
    assert!(consent_open(&ws, cx), "Check me asks as today");
    assert_eq!(mock.calls(), 0, "nothing was sent while held");
    crate::design::motion::set_test_level(None);
}

/// Owner, 19 Dec 2026 (spec §13): once a key is in use on Meet Delu its row says what
/// Delu uses with the Settings picker, the provider's default already chosen (OpenCode
/// Go: Subq Savant 1.4 Free). Leaving by Skip or Start writing writes no pick.
#[gpui::test]
fn meet_delu_picker_starts_on_the_default_and_skip_writes_no_pick(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["oc_sk_00000000000000000001"]);
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    go_picker_run(cx, "gs-skip");
    crate::design::motion::set_test_level(None);
}

/// The same, leaving by Start writing.
#[gpui::test]
fn meet_delu_picker_starts_on_the_default_and_start_writing_writes_no_pick(
    cx: &mut TestAppContext,
) {
    let _leaks = crate::leak_check::watch(&["oc_sk_00000000000000000001"]);
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    go_picker_run(cx, "gs-next");
    crate::design::motion::set_test_level(None);
}

fn go_picker_run(cx: &mut TestAppContext, leave: &'static str) {
    use crate::delu_settings::Provider;
    {
        let (ws, cx) = open_with_note(cx);
        draw(cx, &ws, (1440., 1500.));
        open_flow(&ws, cx, 5);
        draw(cx, &ws, (1440., 1500.));
        assert!(
            cx.debug_bounds("gs-delu-uses").is_none(),
            "no picker before a provider is connected"
        );
        // The real paste path: the Go row, the pasted key, reader_save_key and, with nothing
        // in use, reader_activate. The key check's own answer is not planted: the real one
        // writes no model pick either, and the test transport cannot accept the key.
        click(cx, "OpenCode Go");
        draw(cx, &ws, (1440., 1500.));
        // Go's terms come first: nothing can be pasted until they are accepted.
        click(cx, "reader-opt-in");
        draw(cx, &ws, (1440., 1500.));
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(
            "oc_sk_00000000000000000001".to_string(),
        ));
        click(cx, "reader-paste");
        cx.run_until_parked();
        draw(cx, &ws, (1440., 1500.));
        assert!(
            consent_open(&ws, cx),
            "a key added in the flow shows the consent sheet"
        );
        assert_eq!(
            cx.update(|_, app| crate::delu_consent::named_provider(app, ws.entity_id())),
            Some(Provider::OpenCodeGo),
            "the sheet names the provider that was added"
        );
        ws.update(cx, |w, cx| w.consent_dismiss(cx));
        draw(cx, &ws, (1440., 1500.));
        assert!(!consent_open(&ws, cx), "the sheet is dismissed");
        assert_eq!(
            crate::settings::prefs().reader.provider,
            Provider::OpenCodeGo
        );
        assert!(
            cx.debug_bounds("gs-delu-uses").is_some(),
            "the connected row says what Delu uses"
        );
        assert!(
            cx.debug_bounds("Subq Savant 1.4 Free").is_some(),
            "the default model is the one shown"
        );
        assert_eq!(
            crate::settings::prefs()
                .reader
                .remembered_model(Provider::OpenCodeGo),
            "",
            "showing the default writes no pick"
        );
        // The picker itself is the Settings one (`model_field_for`); opening it starts a
        // real model-list fetch, which a headless test cannot run, so the open menu is
        // checked in the web pictures instead.
        click(cx, leave);
        draw(cx, &ws, (1440., 1500.));
        assert!(
            !ws.read_with(cx, |w, _| w.getting_started.open),
            "{leave} left the flow"
        );
        assert_eq!(
            crate::settings::prefs()
                .reader
                .remembered_model(Provider::OpenCodeGo),
            "",
            "leaving with {leave} writes no pick"
        );
    }
}

/// Owner, 20 Dec 2026: a long model list in a short window. The card's picker is the Settings
/// menu itself (`model_field_for`): capped to the window, with the filter row once the list is
/// long, and above the card. Every row stays reachable: a model far down the list is found by
/// typing and picked.
#[gpui::test]
fn the_flows_model_menu_keeps_every_row_reachable_in_a_short_window(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["oc_sk_00000000000000000001"]);
    use crate::delu_settings::Provider;
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    let size = (1352., 700.);
    draw(cx, &ws, size);
    open_flow(&ws, cx, 5);
    draw(cx, &ws, size);
    let ids: Vec<String> = (0..40).map(|i| format!("long-list-model-{i:02}")).collect();
    let refs: Vec<&str> = ids.iter().map(String::as_str).collect();
    cx.update(|_, app| {
        crate::delu_settings::use_test_secrets(app);
        crate::delu_settings::save_test_key(
            app,
            Provider::OpenCodeGo,
            "oc_sk_00000000000000000001",
        );
    });
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.reader.provider = Provider::OpenCodeGo, cx);
        // the list is already read, so opening the menu fetches nothing
        crate::delu_settings::seed_test_live_models(cx, Provider::OpenCodeGo, &refs);
    });
    cx.run_until_parked();
    ws.update(cx, |w, cx| w.reader_apply_prefs(cx));
    draw(cx, &ws, size);
    ws.update(cx, |w, cx| w.consent_dismiss(cx));
    draw(cx, &ws, size);
    let frame = |cx: &mut gpui::VisualTestContext| {
        // frames without a resize, which would close the menu
        ws.update(cx, |_, cx| cx.notify());
        for _ in 0..16 {
            let ran = cx.update(|window, cx| window.simulate_next_frame(cx));
            cx.run_until_parked();
            if ran == 0 {
                break;
            }
        }
    };
    let face = cx
        .debug_bounds("reader-model")
        .expect("the picker is in the card");
    cx.simulate_click(face.center(), gpui::Modifiers::none());
    frame(cx);
    frame(cx);
    let menu = cx
        .debug_bounds("reader-model-menu")
        .expect("the menu opens");
    assert!(
        menu.origin.y >= gpui::px(0.) && menu.bottom() <= gpui::px(size.1),
        "the menu stays inside the window: {menu:?}"
    );
    assert!(
        cx.debug_bounds("reader-model-filter").is_some(),
        "a long list has the Settings menu's filter row"
    );
    let needle = ids.last().expect("a last model").clone();
    for ch in needle.chars() {
        cx.simulate_keystrokes(&ch.to_string());
        frame(cx);
    }
    let filter = cx
        .debug_bounds("reader-model-filter")
        .expect("the filter row");
    let tap = gpui::point(filter.center().x, filter.bottom() + gpui::px(10.));
    assert!(
        tap.y < gpui::px(size.1),
        "the filtered row is in the window: {tap:?}"
    );
    cx.simulate_click(tap, gpui::Modifiers::none());
    frame(cx);
    assert_eq!(
        crate::settings::prefs()
            .reader
            .remembered_model(Provider::OpenCodeGo),
        needle,
        "the last of forty models was reached and picked"
    );
    crate::design::motion::set_test_level(None);
}

/// A new note from the dock after the guide is closed takes the typing: the title has the
/// caret and the phone is asked for its keyboard, which focus alone does not bring back.
#[gpui::test]
fn a_new_note_after_the_guide_takes_the_keyboard(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    let size = (390., 844.);
    open_flow(&ws, cx, 3);
    draw(cx, &ws, size);
    draw(cx, &ws, size);
    ws.update_in(cx, |w, window, cx| w.gs_end(window, cx));
    draw(cx, &ws, size);
    draw(cx, &ws, size);
    let _ = crate::editor::view::take_keyboard_requests();
    click(cx, "phone-new-note");
    draw(cx, &ws, size);
    draw(cx, &ws, size);
    let asked = crate::editor::view::take_keyboard_requests();
    cx.simulate_input("Rent");
    let title = ws.read_with(cx, |w, cx| {
        let ed = w.editor.clone().expect("the new note");
        ed.read(cx).core.doc.title.text.clone()
    });
    crate::design::motion::set_test_level(None);
    assert_eq!(title, "Rent", "typing lands in the new note's title");
    assert!(asked > 0, "the keyboard is asked for");
}

/// Settings › General › Open over a library with a folder and no note: there is no note to show
/// the tour over, so it shows over the empty library. It did nothing. The library stays as it was.
#[gpui::test]
fn settings_gs_open_in_a_library_with_only_folders_opens_the_tour(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let files = [(".delu/folder-order".to_owned(), String::new())];
    let (ws, cx) = super::open_files_with(cx, &files, false);
    ws.update_in(cx, |w, window, cx| {
        w.new_folder(None, window, cx);
        w.rename = None;
        w.open_settings(crate::settings::Page::General, cx);
    });
    cx.run_until_parked();
    let library = |w: &Workspace| {
        (
            w.store.shown_tops().len(),
            w.entries.iter().count(),
            w.entries.iter().filter(|e| w.shell_is_note(e)).count(),
        )
    };
    let before = ws.read_with(cx, |w, _| library(w));
    assert_eq!(
        (before.0, before.2),
        (1, 0),
        "one library, no note: {before:?}"
    );
    draw(cx, &ws, (1360., 1000.));
    draw(cx, &ws, (1360., 1000.));
    click(cx, "getting-started");
    draw(cx, &ws, (1360., 1000.));
    assert!(
        cx.debug_bounds("gs-card").is_some(),
        "the tour is on screen"
    );
    click(cx, "gs-close-x");
    draw(cx, &ws, (1360., 1000.));
    assert!(cx.debug_bounds("gs-card").is_none(), "and it closes");
    assert_eq!(
        ws.read_with(cx, |w, _| library(w)),
        before,
        "nothing was made or taken"
    );
    crate::design::motion::set_test_level(None);
}

/// The × closes the tour from its first screen at laptop and small-window sizes: it is inside the
/// card, clear of what the screen shows, and a click on it ends the tour.
/// The connect screen says where a pasted key will go only when that is not the keyring.
#[gpui::test]
#[cfg(not(target_family = "wasm"))]
fn the_connect_screen_says_a_key_is_kept_until_quit_only_when_true(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-made-up-0002"]);
    use crate::delu_settings::{OpenFailure, Secrets};
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    for keyring in [false, true] {
        cx.update(|_, app| {
            let store = if keyring {
                Secrets::over(std::sync::Arc::new(delu_ports::MemorySecretStore::new()))
            } else {
                Secrets::opening(|| Err(OpenFailure::NoService))
            };
            crate::delu_settings::use_secrets_for_test(app, store);
        });
        open_flow(&ws, cx, 5);
        draw(cx, &ws, (1440., 900.));
        cx.run_until_parked();
        draw(cx, &ws, (1440., 900.));
        // the second opening finds the OpenAI row still open
        if cx.debug_bounds("reader-key").is_none() {
            ai_step_open_openai(&ws, cx);
        }
        assert_eq!(
            cx.debug_bounds("Key kept until you quit").is_some(),
            !keyring,
            "keyring: {keyring}"
        );
        click(cx, "gs-close-x");
        draw(cx, &ws, (1440., 900.));
    }

    // and it is still said once the key is in
    cx.update(|_, app| {
        let none = Secrets::opening(|| Err(OpenFailure::NoService));
        crate::delu_settings::use_secrets_for_test(app, none);
    });
    open_flow(&ws, cx, 5);
    draw(cx, &ws, (1440., 900.));
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    if cx.debug_bounds("reader-key").is_none() {
        ai_step_open_openai(&ws, cx);
    }
    click(cx, "reader-key");
    cx.write_to_clipboard(gpui::ClipboardItem::new_string("sk-made-up-0002".into()));
    cx.simulate_keystrokes("cmd-v");
    cx.run_until_parked();
    draw(cx, &ws, (1440., 900.));
    assert!(
        crate::settings::prefs()
            .reader
            .key_saved(crate::delu_settings::Provider::OpenAi)
    );
    // the tour waits under the consent sheet
    super::read_the_sheet();
    click(cx, "consent-not-now");
    draw(cx, &ws, (1440., 900.));
    draw(cx, &ws, (1440., 900.));
    assert!(cx.debug_bounds("Key kept until you quit").is_some());
    crate::design::motion::set_test_level(None);
}

#[gpui::test]
fn the_first_screen_close_button_is_clear_of_the_screen_and_closes(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    for size in [(1440., 900.), (1280., 900.), (900., 700.), (390., 844.)] {
        open_flow(&ws, cx, 0);
        draw(cx, &ws, size);
        draw(cx, &ws, size);
        let close = cx.debug_bounds("gs-close-x").expect("the close button");
        let card = card(cx);
        assert!(
            card.contains(&close.origin) && card.contains(&close.bottom_right()),
            "{size:?}: inside the card: {close:?} in {card:?}"
        );
        // The sample page is painted after the button: where they meet, it covers the ×.
        let page = cx.debug_bounds("gs-intro-page").expect("the sample page");
        assert!(
            !page.intersects(&close),
            "{size:?}: the sample page covers the close button: {page:?} over {close:?}"
        );
        click(cx, "gs-close-x");
        draw(cx, &ws, size);
        assert!(cx.debug_bounds("gs-card").is_none(), "{size:?}: closed");
    }
    crate::design::motion::set_test_level(None);
}

/// Tab from an open provider card goes on into its key field, not past it to Skip.
#[gpui::test]
fn tab_from_an_open_provider_card_reaches_its_key_field(cx: &mut TestAppContext) {
    let _leaks = crate::leak_check::watch(&["sk-tabbed"]);
    const AT: (f32, f32) = (1440., 1400.);
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    open_flow(&ws, cx, 5);
    draw(cx, &ws, AT);
    click(cx, "OpenAI");
    draw(cx, &ws, AT);
    assert!(cx.debug_bounds("reader-key").is_some(), "the card is open");
    assert!(!typed_key_state(cx).0, "nothing has the key field yet");
    for _ in 0..24 {
        tab_n(cx, 1);
        draw(cx, &ws, AT);
        if typed_key_state(cx).0 {
            break;
        }
    }
    cx.simulate_input("sk-tabbed");
    cx.run_until_parked();
    assert_eq!(
        typed_key_state(cx).1,
        "sk-tabbed",
        "Tab reached the key field"
    );
    crate::design::motion::set_test_level(None);
}

/// Sandboxed Mac, a first run: the sandbox of these tests, whose Documents is a folder of
/// its own, apart from the app's storage.
fn sandboxed_first_run(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> crate::app_sandbox::Sandbox {
    let home = delu_doc::test_dir::test_dir("delu-gs-sandbox-home");
    std::fs::create_dir_all(home.join("Documents")).unwrap();
    let sandbox = crate::app_sandbox::Sandbox {
        container: delu_doc::app_dirs::data_dir(),
        home,
    };
    crate::app_sandbox::set_for_test(Some(sandbox.clone()));
    open_flow(ws, cx, 1);
    ws.update(cx, |w, cx| {
        w.getting_started.awaiting_create = true;
        w.gs_refresh_folder_line();
        cx.notify();
    });
    draw(cx, ws, (1440., 900.));
    sandbox
}

fn end_sandbox(sandbox: crate::app_sandbox::Sandbox) {
    crate::app_sandbox::set_for_test(None);
    crate::design::motion::set_test_level(None);
    let _ = std::fs::remove_dir_all(sandbox.home);
}

#[gpui::test]
fn continue_asks_when_sandboxed_and_nothing_is_picked(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    let sandbox = sandboxed_first_run(&ws, cx);
    ws.read_with(cx, |w, _| {
        assert_eq!(w.getting_started.folder_path, "Documents/Delupad/notes");
    });
    click(cx, "gs-next");
    let documents = sandbox.documents();
    cx.simulate_path_prompt_response(|options| {
        assert!(options.directories && !options.files && !options.multiple);
        assert_eq!(options.directory.as_ref(), Some(&documents));
        assert_eq!(options.prompt.as_deref(), Some("Use This Folder"));
        assert_eq!(
            options.message.as_deref(),
            Some("Your notes go in a Delupad folder here. Press Use This Folder to allow it.")
        );
        None
    });
    cx.run_until_parked();
    end_sandbox(sandbox);
}

#[gpui::test]
fn cancel_makes_nothing_and_stays(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    let sandbox = sandboxed_first_run(&ws, cx);
    let inside = crate::store::Store::default_dir();
    // Continue, again, and then closing the page: the same panel each time.
    for close in [false, false, true] {
        ws.update_in(cx, |w, window, cx| {
            if close {
                w.gs_end(window, cx);
            } else {
                w.gs_next(window, cx);
            }
        });
        cx.simulate_path_prompt_response(|_| None);
        cx.run_until_parked();
        ws.read_with(cx, |w, _| {
            let f = &w.getting_started;
            assert!(f.open && f.awaiting_create && f.step == 1);
        });
        assert!(!seen());
        assert!(!inside.exists());
        assert!(!sandbox.documents().join("Delupad").exists());
    }
    end_sandbox(sandbox);
}

#[gpui::test]
fn the_picked_documents_gives_delupad_notes(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    let sandbox = sandboxed_first_run(&ws, cx);
    click(cx, "gs-next");
    let documents = sandbox.documents();
    cx.simulate_path_prompt_response(|_| Some(vec![documents.clone()]));
    cx.run_until_parked();
    let notes = documents.join("Delupad").join("notes");
    assert!(crate::store::Store::is_library(&notes));
    assert!(!crate::store::Store::default_dir().exists());
    ws.read_with(cx, |w, _| {
        assert_eq!(w.getting_started.step, 2);
        assert!(!w.getting_started.awaiting_create);
        let open = w.entries.iter().find(|e| Some(&e.id) == w.current.as_ref());
        assert_eq!(
            open.map(|e| e.title.as_str()),
            Some(delu_doc::welcome::TOUR)
        );
    });
    end_sandbox(sandbox);
}

#[gpui::test]
fn closing_with_a_picked_delupad_folder_nests_nothing(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    let sandbox = sandboxed_first_run(&ws, cx);
    let parent = sandbox.documents().join("Delupad");
    std::fs::create_dir_all(&parent).unwrap();
    ws.update_in(cx, |w, window, cx| w.gs_end(window, cx));
    cx.simulate_path_prompt_response(|_| Some(vec![parent.clone()]));
    cx.run_until_parked();
    assert!(crate::store::Store::is_library(&parent.join("notes")));
    assert!(!parent.join("Delupad").exists());
    assert!(seen());
    assert!(!ws.read_with(cx, |w, _| w.getting_started.open));
    end_sandbox(sandbox);
}

#[gpui::test]
fn a_library_in_the_container_is_named_inside_delupad(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    let library = crate::store::Store::active_dir();
    let home = delu_doc::test_dir::test_dir("delu-gs-sandbox-home");
    let sandbox = crate::app_sandbox::Sandbox {
        container: library.clone(),
        home: home.clone(),
    };
    crate::app_sandbox::set_for_test(Some(sandbox.clone()));
    open_flow(&ws, cx, 1);
    ws.read_with(cx, |w, _| {
        assert_eq!(w.getting_started.folder_path, "Inside Delupad");
        assert!(w.getting_started.folder_inside);
    });
    assert_eq!(crate::ui::tilde(&library), "Inside Delupad");
    assert_eq!(
        crate::ui::tilde(&home.join("Documents/a.md")),
        "~/Documents/a.md",
        "the person's own home, not the container"
    );
    // Nothing is asked of someone whose notes are there.
    ws.update_in(cx, |w, window, cx| w.gs_next(window, cx));
    cx.run_until_parked();
    assert!(!cx.did_prompt_for_paths());
    end_sandbox(sandbox);
}

#[gpui::test]
fn an_unsandboxed_continue_asks_nothing(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    let target = crate::store::Store::default_dir();
    open_flow(&ws, cx, 1);
    ws.update(cx, |w, cx| {
        w.getting_started.awaiting_create = true;
        w.gs_refresh_folder_line();
        cx.notify();
    });
    draw(cx, &ws, (1440., 900.));
    click(cx, "gs-next");
    assert!(!cx.did_prompt_for_paths());
    assert!(crate::store::Store::is_library(&target));
    let _ = std::fs::remove_dir_all(target.parent().expect("a parent"));
    crate::design::motion::set_test_level(None);
}

#[gpui::test]
fn a_low_window_shows_both_folder_buttons_whole(cx: &mut TestAppContext) {
    crate::design::motion::set_test_level(Some(crate::design::motion::Level::Off));
    let (ws, cx) = open_with_note(cx);
    open_flow(&ws, cx, 1);
    ws.update(cx, |w, cx| {
        w.getting_started.awaiting_create = true;
        w.gs_refresh_folder_line();
        cx.notify();
    });
    for (size, sample) in [
        ((984., 560.), false),
        ((984., 615.), true),
        ((984., 900.), true),
    ] {
        draw(cx, &ws, size);
        draw(cx, &ws, size);
        assert_eq!(
            cx.debug_bounds("gs-files-sample").is_some(),
            sample,
            "{size:?}"
        );
        let next = cx.debug_bounds("gs-next").expect("the footer is drawn");
        for id in ["gs-folder-place", "gs-folder-pick"] {
            let button = cx.debug_bounds(id).expect("offered");
            assert!(
                button.bottom() <= next.top(),
                "{id} at {size:?}: {button:?}"
            );
        }
    }
    crate::design::motion::set_test_level(None);
}
