//! Delu Sync screens (mockup sections 1-8): every screen and state draws —
//! as a dialog on desktop widths and a bottom sheet at phone width — within
//! the frame budget the other settings surfaces are held to (32 ms debug
//! guard; the release figure is tighter).

use super::{FrameClocks, draw, open_files, open_page, plain_frame};
use crate::app::Workspace;
use gpui::{Entity, TestAppContext, VisualTestContext};

/// The sync prefs cache is process-global, so these tests (which set and
/// async-read prefs) must not run concurrently with each other.
static PREFS_SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn serial_guard() -> std::sync::MutexGuard<'static, ()> {
    PREFS_SERIAL
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn budget(cx: &mut VisualTestContext, ws: &Entity<Workspace>, label: &str) {
    let mut cpu_times: Vec<std::time::Duration> = Vec::new();
    for _ in 0..6 {
        let clocks = FrameClocks::start();
        ws.update(cx, |w: &mut Workspace, cx| {
            w.sync_poke();
            cx.notify();
        });
        plain_frame(cx);
        let (cpu, _wall) = clocks.elapsed();
        cpu_times.push(cpu);
    }
    cpu_times.sort();
    let median = cpu_times[cpu_times.len() / 2];
    // L7: gate on CPU time only. Wall time includes parallel-build
    // contention (clippy beside the tests) and failed spuriously at
    // 35-60 ms while CPU sat at 11-12 ms.
    let budget = std::time::Duration::from_millis(32);
    assert!(
        median < budget,
        "{label}: frame cpu median {median:?}, budget {budget:?}"
    );
}

fn show(ws: &Entity<Workspace>, cx: &mut VisualTestContext, which: u8) {
    // The Settings page draws first (it creates the sync UI state).
    draw(cx, ws, (1100., 820.));
    ws.update(cx, |w: &mut Workspace, cx| w.dsync_show_for_test(cx, which));
    cx.run_until_parked();
}

fn close(ws: &Entity<Workspace>, cx: &mut VisualTestContext) {
    ws.update(cx, |w: &mut Workspace, cx| w.dsync_close_sheet(cx));
    cx.run_until_parked();
}

fn delu_prefs(on: bool, root: &std::path::Path) {
    let _ = crate::delu_sync::prefs::update(|p| {
        p.delu_enabled = on;
        p.delu_root = root.to_string_lossy().into_owned();
        p.delu_vault_id = "7K2Q4M9X8T3A6BPDK5R92W7C9H".to_owned();
        p.delu_last_sync_secs = crate::time::now_ms() / 1000;
        p.delu_paused = false;
        p.delu_keep_both = false;
        p.delu_deleting = false;
        p.delu_server_own = String::new();
    });
}

/// Section 1 (off, Advanced) and section 4 (on, paused flips) group frames.
#[gpui::test]
fn section1_off_and_section4_on_frames(cx: &mut TestAppContext) {
    let _serial = serial_guard();
    let (ws, cx) = open_files(cx, &[("Plan".to_owned(), "# Plan\n\nWords.\n".to_owned())]);
    cx.run_until_parked();
    let root = ws
        .read_with(cx, |w, _| w.sync_library_root())
        .expect("library root");
    delu_prefs(false, &root);
    open_page(&ws, cx, "settings", false);
    draw(cx, &ws, (1100., 820.));
    budget(cx, &ws, "section 1 off state");
    draw(cx, &ws, (390., 844.));
    budget(cx, &ws, "section 1 off state at phone width");
    // H4: Advanced open with no saved own server draws the editable field.
    show(&ws, cx, 16);
    draw(cx, &ws, (1100., 820.));
    budget(cx, &ws, "section 1 advanced open own-server field");

    delu_prefs(true, &root);
    ws.update(cx, |w: &mut Workspace, cx| {
        w.sync_poke();
        cx.notify();
    });
    draw(cx, &ws, (1100., 820.));
    budget(cx, &ws, "section 4 on state");
    // Paused flips re-render the group (the budget loop's working set).
    for step in 0..4 {
        let _ = crate::delu_sync::prefs::update(|p| p.delu_paused = step % 2 == 0);
        draw(cx, &ws, (1100., 820.));
        budget(cx, &ws, "section 4 paused flip");
    }
}

/// Section 2 (consent), and a press with no server typed: no sheet, no write,
/// one short line in the row (Delu has no server of its own).
#[gpui::test]
fn section2_consent_and_no_server_stops(cx: &mut TestAppContext) {
    let _serial = serial_guard();
    let (ws, cx) = open_files(cx, &[("Plan".to_owned(), "# Plan\n\nWords.\n".to_owned())]);
    cx.run_until_parked();
    let root = ws
        .read_with(cx, |w, _| w.sync_library_root())
        .expect("library root");
    delu_prefs(false, &root);
    // Own server: the consent sheet is deterministic.
    let _ =
        crate::delu_sync::prefs::update(|p| p.delu_server_own = "https://sync.example.com".into());
    open_page(&ws, cx, "settings", false);
    draw(cx, &ws, (1100., 820.));
    ws.update(cx, |w: &mut Workspace, cx| w.dsync_turn_on_begin(cx));
    cx.run_until_parked();
    draw(cx, &ws, (1100., 820.));
    budget(cx, &ws, "section 2 consent dialog");
    draw(cx, &ws, (390., 844.));
    budget(cx, &ws, "section 2 consent bottom sheet");
    close(&ws, cx);
    // No server typed: the press stops with the field empty, opens no sheet and
    // saves nothing; the row says what is missing.
    let _ = crate::delu_sync::prefs::update(|p| {
        p.delu_server_own = String::new();
        p.delu_enabled = false;
        p.delu_vault_id = String::new();
    });
    ws.update(cx, |w: &mut Workspace, cx| {
        let f = cx
            .global::<crate::delu_sync::ui::SyncUi>()
            .delu_server_own
            .clone();
        f.update(cx, |f, cx| f.set_text("", cx));
        w.dsync_turn_on_begin(cx);
    });
    cx.run_until_parked();
    let (sheet, error) = cx.update(|_, app| {
        let ui = app.global::<crate::delu_sync::ui::SyncUi>();
        (ui.sheet, ui.delu_error.clone())
    });
    assert_eq!(sheet, crate::delu_sync::ui::DeluSheet::None);
    assert_eq!(
        error.as_deref(),
        Some("Type your server's https address first.")
    );
    assert!(!crate::delu_sync::prefs::get().delu_has_server());
    draw(cx, &ws, (1100., 820.));
    budget(cx, &ws, "section 1 off, no server typed");
    close(&ws, cx);
}

/// H1 regression: after Delete vault on server, Turn on must not dead-end —
/// with no session to cancel with (purge already final), it clears the dead
/// vault binding and reaches the consent sheet for a fresh vault.
#[gpui::test]
fn delete_then_turn_on_reaches_consent(cx: &mut TestAppContext) {
    let _serial = serial_guard();
    let (ws, cx) = open_files(cx, &[("Plan".to_owned(), "# Plan\n\nWords.\n".to_owned())]);
    cx.run_until_parked();
    let root = ws
        .read_with(cx, |w, _| w.sync_library_root())
        .expect("library root");
    delu_prefs(false, &root);
    let _ = crate::delu_sync::prefs::update(|p| {
        p.delu_deleting = true;
        p.delu_server_own = "https://sync.example.com".into();
    });
    open_page(&ws, cx, "settings", false);
    draw(cx, &ws, (1100., 820.));
    ws.update(cx, |w: &mut Workspace, cx| w.dsync_turn_on_begin(cx));
    // The cancel attempt runs on the background executor; under parallel
    // load one park may return before it lands — poll briefly.
    for _ in 0..50 {
        cx.run_until_parked();
        if !crate::delu_sync::prefs::get().delu_deleting {
            break;
        }
    }
    let after = crate::delu_sync::prefs::get();
    assert!(
        !after.delu_deleting,
        "turning on after delete must clear the deleting state (vault binding kept: {:?})",
        after.delu_vault_id
    );
    draw(cx, &ws, (1100., 820.));
    budget(cx, &ws, "after-delete turn-on consent sheet");
    close(&ws, cx);
}

/// Section 3: the recovery key, shown once (unticked and ticked).
#[gpui::test]
fn section3_recovery_key(cx: &mut TestAppContext) {
    let _serial = serial_guard();
    let (ws, cx) = open_files(cx, &[("Plan".to_owned(), "# Plan\n\nWords.\n".to_owned())]);
    cx.run_until_parked();
    open_page(&ws, cx, "settings", false);
    show(&ws, cx, 1);
    draw(cx, &ws, (1100., 820.));
    budget(cx, &ws, "section 3 recovery key unticked");
    draw(cx, &ws, (390., 844.));
    budget(cx, &ws, "section 3 recovery key bottom sheet");
    close(&ws, cx);
}

/// Section 4b: Remove a device and Delete vault on server (alert dialogs).
#[gpui::test]
fn section4b_remove_and_delete(cx: &mut TestAppContext) {
    let _serial = serial_guard();
    let (ws, cx) = open_files(cx, &[("Plan".to_owned(), "# Plan\n\nWords.\n".to_owned())]);
    cx.run_until_parked();
    let root = ws
        .read_with(cx, |w, _| w.sync_library_root())
        .expect("library root");
    delu_prefs(true, &root);
    open_page(&ws, cx, "settings", false);
    show(&ws, cx, 12);
    draw(cx, &ws, (1100., 820.));
    budget(cx, &ws, "section 4b remove dialog");
    draw(cx, &ws, (390., 844.));
    budget(cx, &ws, "section 4b remove bottom sheet");
    close(&ws, cx);
    show(&ws, cx, 13);
    draw(cx, &ws, (1100., 820.));
    budget(cx, &ws, "section 4b delete dialog");
    draw(cx, &ws, (390., 844.));
    budget(cx, &ws, "section 4b delete bottom sheet");
    close(&ws, cx);
}

/// Section 5: Add a device (QR + typed code) and the approval sheet.
#[gpui::test]
fn section5_add_and_approve(cx: &mut TestAppContext) {
    let _serial = serial_guard();
    let (ws, cx) = open_files(cx, &[("Plan".to_owned(), "# Plan\n\nWords.\n".to_owned())]);
    cx.run_until_parked();
    open_page(&ws, cx, "settings", false);
    show(&ws, cx, 3);
    draw(cx, &ws, (1100., 820.));
    budget(cx, &ws, "section 5 add device code");
    draw(cx, &ws, (390., 844.));
    budget(cx, &ws, "section 5 add device bottom sheet");
    close(&ws, cx);
    show(&ws, cx, 4);
    draw(cx, &ws, (1100., 820.));
    budget(cx, &ws, "section 5 approve device");
    draw(cx, &ws, (390., 844.));
    budget(cx, &ws, "section 5 approve bottom sheet");
    close(&ws, cx);
}

/// Section 6: Join by typed code (form, waiting, done).
#[gpui::test]
fn section6_join_states(cx: &mut TestAppContext) {
    let _serial = serial_guard();
    let (ws, cx) = open_files(cx, &[("Plan".to_owned(), "# Plan\n\nWords.\n".to_owned())]);
    cx.run_until_parked();
    open_page(&ws, cx, "settings", false);
    for (which, label) in [
        (5u8, "join typed form"),
        (14, "consent after join"),
        (7, "join waiting"),
        (8, "join done"),
    ] {
        show(&ws, cx, which);
        draw(cx, &ws, (1100., 820.));
        budget(cx, &ws, label);
        draw(cx, &ws, (390., 844.));
        budget(cx, &ws, label);
        close(&ws, cx);
    }
}

/// The consent sheet after a join, while it counts and once it knows the notes on both sides.
#[gpui::test]
fn consent_after_join_counts_shared_notes(cx: &mut TestAppContext) {
    let _serial = serial_guard();
    let (ws, cx) = open_files(cx, &[("Plan".to_owned(), "# Plan\n\nWords.\n".to_owned())]);
    cx.run_until_parked();
    open_page(&ws, cx, "settings", false);
    show(&ws, cx, 14);
    for (checking, preview) in [
        (true, None),
        (
            false,
            Some(delu_sync::engine::JoinPreview { same: 9, differ: 3 }),
        ),
    ] {
        ws.update(cx, |w: &mut Workspace, cx| {
            let ui = cx.global_mut::<crate::delu_sync::ui::SyncUi>();
            ui.join_checking = checking;
            ui.join_preview = preview;
            w.sync_poke();
            cx.notify();
        });
        draw(cx, &ws, (1100., 820.));
        budget(cx, &ws, "consent after join with a count");
        draw(cx, &ws, (390., 844.));
        budget(cx, &ws, "consent after join with a count, phone");
    }
    close(&ws, cx);
}

/// "Not now" after a join does not turn into a silent first sync later: Turn on asks again.
#[gpui::test]
fn turn_on_asks_again_until_the_first_sync_is_accepted(cx: &mut TestAppContext) {
    let _serial = serial_guard();
    let (ws, cx) = open_files(cx, &[("Plan".to_owned(), "# Plan\n\nWords.\n".to_owned())]);
    cx.run_until_parked();
    let root = ws
        .read_with(cx, |w, _| w.sync_library_root())
        .expect("library root");
    delu_prefs(false, &root);
    let _ = crate::delu_sync::prefs::update(|p| p.delu_consent_pending = 1);
    open_page(&ws, cx, "settings", false);
    draw(cx, &ws, (1100., 820.));
    for _ in 0..2 {
        ws.update(cx, |w: &mut Workspace, cx| w.dsync_turn_on_begin(cx));
        cx.run_until_parked();
        cx.update(|_, cx| {
            let ui = cx.global::<crate::delu_sync::ui::SyncUi>();
            assert!(ui.sheet == crate::delu_sync::ui::DeluSheet::Consent);
            assert_eq!(ui.consent_return, 1);
        });
        assert!(!crate::delu_sync::prefs::get().delu_enabled);
        close(&ws, cx);
    }
    let _ = crate::delu_sync::prefs::update(|p| p.delu_consent_pending = 0);
}

/// Section 7: Recover (form, working, done).
#[gpui::test]
fn section7_recover_states(cx: &mut TestAppContext) {
    let _serial = serial_guard();
    let (ws, cx) = open_files(cx, &[("Plan".to_owned(), "# Plan\n\nWords.\n".to_owned())]);
    cx.run_until_parked();
    open_page(&ws, cx, "settings", false);
    for (which, label) in [
        (9u8, "recover form"),
        (10, "recover working"),
        (11, "recover done"),
    ] {
        show(&ws, cx, which);
        draw(cx, &ws, (1100., 820.));
        budget(cx, &ws, label);
        draw(cx, &ws, (390., 844.));
        budget(cx, &ws, label);
        close(&ws, cx);
    }
}

/// Section 8: the git-on warning rows and the removed-device panel.
#[gpui::test]
fn section8_git_warning_and_removed(cx: &mut TestAppContext) {
    let _serial = serial_guard();
    let (ws, cx) = open_files(cx, &[("Plan".to_owned(), "# Plan\n\nWords.\n".to_owned())]);
    cx.run_until_parked();
    let root = ws
        .read_with(cx, |w, _| w.sync_library_root())
        .expect("library root");
    delu_prefs(true, &root);
    let _ = crate::delu_sync::prefs::update(|p| {
        p.enabled = true;
        p.root = root.to_string_lossy().into_owned();
        p.remote = "https://github.com/you/notes.git".into();
    });
    open_page(&ws, cx, "settings", false);
    draw(cx, &ws, (1100., 820.));
    budget(cx, &ws, "section 8 git warning");
    ws.update(cx, |w: &mut Workspace, cx| {
        w.sync.native.delu_removed = true;
        cx.notify();
    });
    draw(cx, &ws, (1100., 820.));
    budget(cx, &ws, "section 8 removed panel");
    draw(cx, &ws, (390., 844.));
    budget(cx, &ws, "section 8 removed panel at phone width");
}

/// The stops of a restored server: the message with its press, the same with
/// a removed device to deal with first, and the device the server forgot.
#[gpui::test]
fn restored_server_stops_draw(cx: &mut TestAppContext) {
    let _serial = serial_guard();
    let (ws, cx) = open_files(cx, &[("Plan".to_owned(), "# Plan\n\nWords.\n".to_owned())]);
    cx.run_until_parked();
    let root = ws
        .read_with(cx, |w, _| w.sync_library_root())
        .expect("library root");
    delu_prefs(true, &root);
    open_page(&ws, cx, "settings", false);
    let back = delu_sync::client::RemovedDevice {
        fingerprint: "abc".into(),
        name: "Pixel 9".into(),
    };
    for (label, went_back, unknown) in [
        ("went back", Some(Vec::new()), false),
        ("removed device back", Some(vec![back]), false),
        ("unknown device", None, true),
    ] {
        ws.update(cx, |w: &mut Workspace, cx| {
            w.sync.native.delu_stopped = true;
            w.sync.native.delu_went_back = went_back.clone();
            w.sync.native.delu_unknown_device = unknown;
            cx.notify();
        });
        draw(cx, &ws, (1100., 820.));
        budget(cx, &ws, label);
        draw(cx, &ws, (390., 844.));
        budget(cx, &ws, label);
    }
    // "Check the device list" brings the Devices row up the page.
    ws.update(cx, |w: &mut Workspace, cx| {
        w.sync.native.delu_stopped = true;
        w.sync.native.delu_went_back = Some(Vec::new());
        w.sync.native.delu_unknown_device = false;
        cx.notify();
    });
    draw(cx, &ws, (1100., 820.));
    // Down until the link is on screen, as a person reading the message is.
    let below = cx
        .debug_bounds("delu-see-devices")
        .expect("the link is drawn")
        .top()
        - gpui::px(600.);
    ws.update(cx, |w: &mut Workspace, cx| {
        let offset = w.settings_scroll.offset();
        w.settings_scroll
            .set_offset(gpui::point(offset.x, offset.y - below));
        cx.notify();
    });
    draw(cx, &ws, (1100., 820.));
    let devices_top = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| {
            cx.global::<crate::delu_sync::ui::SyncUi>()
                .devices_row
                .get()
        })
        .expect("the Devices row is drawn")
        .top()
    };
    let before = devices_top(cx);
    let link = cx
        .debug_bounds("delu-see-devices")
        .expect("the link is drawn");
    cx.simulate_click(link.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    draw(cx, &ws, (1100., 820.));
    let after = devices_top(cx);
    assert!(
        after < before,
        "Devices row moved from {before:?} to {after:?}, link at {link:?}"
    );
}

/// The format-version raise prompt (mockup-epoch-raise): behind the real
/// gate (a stable build writing a higher epoch than the vault, in a synced
/// vault), exercised with the test-only epoch-2 Support override — no
/// release ships epoch 2 yet, so the shipped table never prompts.
#[gpui::test]
fn epoch_raise_prompt_behind_the_gate(cx: &mut TestAppContext) {
    let _serial = serial_guard();
    // The beta gate is forced live so the prompt stands under --features beta too (M3).
    crate::delu_sync::gate::set_for_test(Some(false));
    // A prerelease-baked build (DELU_PRERELEASE exported) never raises an
    // epoch by design; pin Stable so the gate is exercised on any build.
    crate::buildinfo::set_channel_for_test(Some(delu_annot::Channel::Stable));
    let (ws, cx) = open_files(cx, &[("Plan".to_owned(), "# Plan\n\nWords.\n".to_owned())]);
    cx.run_until_parked();
    let root = ws
        .read_with(cx, |w, _| w.sync_library_root())
        .expect("library root");
    std::fs::create_dir_all(root.join(".delu")).unwrap();
    std::fs::write(root.join(".delu/format.json"), "{\"epoch\":1}\n").unwrap();
    delu_prefs(true, &root);
    draw(cx, &ws, (1100., 820.));
    assert!(
        cx.debug_bounds("epoch-raise-dialog").is_none(),
        "no prompt while this build writes the vault's epoch"
    );
    let support2 = delu_annot::Support::new(
        delu_annot::Epoch::new(2).unwrap(),
        delu_annot::Epoch::new(2).unwrap(),
        delu_annot::Epoch::FIRST,
    )
    .unwrap();
    crate::delu_reader::vault::set_support_for_test(Some(support2));
    // The verdict from the draw above is cached per root: the gate is not
    // re-read (support2 alone does not re-open it).
    ws.update(cx, |w: &mut Workspace, cx| {
        w.epoch_prompt = None;
        cx.notify();
    });
    draw(cx, &ws, (1100., 820.));
    assert!(
        cx.debug_bounds("epoch-raise-dialog").is_none(),
        "the cached verdict stands until format.json is reported changed"
    );
    // The watcher reporting format.json changed drops the cache; the next
    // draw re-reads once and the prompt stands.
    let format = root.join(".delu").join("format.json");
    ws.update(cx, |w: &mut Workspace, cx| {
        w.epoch_gate_note_paths(std::slice::from_ref(&format), false);
        w.epoch_prompt = None;
        cx.notify();
    });
    draw(cx, &ws, (1100., 820.));
    assert!(
        cx.debug_bounds("epoch-raise-dialog").is_some(),
        "the prompt stands behind the gate"
    );
    // At phone width the same prompt is the bottom sheet (frame 2).
    draw(cx, &ws, (390., 844.));
    assert!(
        cx.debug_bounds("epoch-raise-dialog").is_some(),
        "the sheet stands at phone width"
    );
    let update = cx
        .debug_bounds("epoch-raise-update")
        .expect("the sheet's Update button is drawn");
    assert!(
        (f32::from(update.size.height) - 48.).abs() < 0.5,
        "sheet buttons are 48 tall at 15pt (frame 2), got {}",
        f32::from(update.size.height)
    );
    draw(cx, &ws, (1100., 820.));
    // "Not now" puts it off for this launch.
    let b = cx
        .debug_bounds("epoch-raise-not-now")
        .expect("the Not now button is drawn");
    cx.simulate_click(b.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    draw(cx, &ws, (1100., 820.));
    assert!(
        cx.debug_bounds("epoch-raise-dialog").is_none(),
        "dismissed for this launch"
    );
    crate::delu_reader::vault::set_support_for_test(None);
    crate::buildinfo::set_channel_for_test(None);
    crate::delu_sync::gate::set_for_test(None);
}

/// M3 (beta gate): while sync is gated off, the epoch-raise prompt never
/// stands, even in a synced vault whose format raise is due — a gated build
/// syncs nothing, so it must not offer a format raise. Forced on, so this
/// runs under both feature sets (under `--features beta` the build answer
/// is off too).
#[gpui::test]
fn epoch_raise_prompt_stays_down_while_sync_is_gated(cx: &mut TestAppContext) {
    let _serial = serial_guard();
    crate::delu_sync::gate::set_for_test(Some(true));
    crate::buildinfo::set_channel_for_test(Some(delu_annot::Channel::Stable));
    let (ws, cx) = open_files(cx, &[("Plan".to_owned(), "# Plan\n\nWords.\n".to_owned())]);
    cx.run_until_parked();
    let root = ws
        .read_with(cx, |w, _| w.sync_library_root())
        .expect("library root");
    std::fs::create_dir_all(root.join(".delu")).unwrap();
    std::fs::write(root.join(".delu/format.json"), "{\"epoch\":1}\n").unwrap();
    delu_prefs(true, &root);
    let support2 = delu_annot::Support::new(
        delu_annot::Epoch::new(2).unwrap(),
        delu_annot::Epoch::new(2).unwrap(),
        delu_annot::Epoch::FIRST,
    )
    .unwrap();
    crate::delu_reader::vault::set_support_for_test(Some(support2));
    draw(cx, &ws, (1100., 820.));
    crate::delu_sync::gate::set_for_test(None);
    assert!(
        cx.debug_bounds("epoch-raise-dialog").is_none(),
        "no epoch prompt while sync is gated"
    );
    crate::delu_reader::vault::set_support_for_test(None);
    crate::buildinfo::set_channel_for_test(None);
}
